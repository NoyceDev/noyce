// POST /api/report: validation, the Resend calls it makes, and what it answers when it cannot send.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import vm from 'node:vm';
const require=createRequire(import.meta.url),ts=require('typescript');
const code=ts.transpileModule(readFileSync(new URL('../lib/report.ts',import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
const context={exports:{},Response,Buffer,TextEncoder,JSON,Date,Math,Map,Error};
vm.runInNewContext(code,context);
const api=context.exports;

const post=(body,ip='1.1.1.1')=>new Request('https://noyce.dev/api/report',{method:'POST',headers:{'x-forwarded-for':ip,'content-type':'application/json'},body:typeof body==='string'?body:JSON.stringify(body)});
function mock(results=[]){
  const calls=[];
  const fetch=async(url,init)=>{calls.push({url,init,body:JSON.parse(init.body)});const r=results[calls.length-1]??{ok:true};return new Response(JSON.stringify({id:`id-${calls.length}`}),{status:r.ok?200:500});};
  return {calls,fetch};
}
const env={RESEND_API_KEY:'re_test_key_123456'};
const valid={kind:'bug',description:'Crash when I open settings\nsecond line',app_version:'2.0.0'};
const run=(body,{e=env,m=mock(),ip}={})=>api.handleReport(post(body,ip),{env:e,fetch:m.fetch}).then(async(r)=>({status:r.status,body:await r.json(),headers:r.headers,calls:m.calls}));
test.beforeEach(()=>api.resetRateLimit());

test('a missing RESEND_API_KEY answers 503 and sends nothing',async()=>{
  const m=mock();
  const r=await run(valid,{e:{},m});
  assert.equal(r.status,503);
  assert.equal(r.body.code,'not_configured');
  assert.match(r.body.error,/not set up/);
  assert.equal(m.calls.length,0);
});

test('validation errors are 400 with a message that says what to fix',async()=>{
  for(const [body,code,ip] of [
    [{...valid,kind:'nope'},'kind'],
    [{...valid,description:'   '},'description'],
    [{...valid,description:'x'.repeat(10001)},'description_too_long'],
    [{...valid,email:'not an email'},'email'],
    [{...valid,logs:5},'logs'],
    ['{not json','body'],
    [[1],'body'],
  ].map((c,i)=>[...c,`4.4.4.${i}`])){
    const m=mock();
    const r=await run(body,{m,ip});
    assert.equal(r.status,400,JSON.stringify(body).slice(0,60));
    assert.equal(r.body.code,code);
    assert.match(r.body.error,/\.$/);
    assert.equal(m.calls.length,0);
  }
});

test('attachments over 512 KB are refused with 413',async()=>{
  const r=await run({...valid,logs:'a'.repeat(512*1024+1)});
  assert.equal(r.status,413);
  assert.equal(r.body.code,'logs_too_large');
  const ok=await run({...valid,logs:'a'.repeat(512*1024)},{ip:'2.2.2.2'});
  assert.equal(ok.status,200);
});

test('a report with no email sends one email and no reply_to or confirmation',async()=>{
  const r=await run(valid);
  assert.equal(r.status,200);
  assert.deepEqual({ok:r.body.ok,confirmation_sent:r.body.confirmation_sent},{ok:true,confirmation_sent:false});
  assert.equal(r.calls.length,1);
  const {url,init,body}=r.calls[0];
  assert.equal(url,'https://api.resend.com/emails');
  assert.equal(init.headers.Authorization,'Bearer re_test_key_123456');
  assert.equal(body.from,'Noyce reports <reports@noyce.dev>');
  assert.deepEqual(body.to,['support@noyce.dev']);
  assert.equal(body.subject,'[Bug] Crash when I open settings');
  assert.equal('reply_to' in body,false);
  assert.equal('attachments' in body,false);
  assert.match(body.text,/Noyce version: 2\.0\.0/);
  assert.match(body.text,/nothing beyond this message/);
});

test('REPORT_INBOX overrides the default recipient',async()=>{
  const r=await run(valid,{e:{...env,REPORT_INBOX:'team@example.org'}});
  assert.deepEqual(r.calls[0].body.to,['team@example.org']);
});

test('a reporter email sets reply_to and also sends the confirmation',async()=>{
  const r=await run({...valid,kind:'feedback',email:' me@example.org '});
  assert.equal(r.status,200);
  assert.equal(r.body.confirmation_sent,true);
  assert.equal(r.calls.length,2);
  assert.equal(r.calls[0].body.reply_to,'me@example.org');
  assert.equal(r.calls[0].body.subject,'[Feedback] Crash when I open settings');
  const c=r.calls[1].body;
  assert.deepEqual(c.to,['me@example.org']);
  assert.equal(c.subject,'We got your Noyce report');
  assert.equal(c.reply_to,'support@noyce.dev');
  assert.match(c.text,/Crash when I open settings\nsecond line/);
  assert.match(c.text,/No logs or device details were included/);
  assert.equal('attachments' in c,false);
});

test('logs and device details become separate .txt attachments, only when given',async()=>{
  const r=await run({...valid,logs:'log line',device_details:'os: linux'});
  const att=r.calls[0].body.attachments;
  assert.deepEqual(att.map((a)=>a.filename),['noyce-logs.txt','noyce-device-details.txt']);
  assert.equal(Buffer.from(att[0].content,'base64').toString(),'log line');
  assert.equal(Buffer.from(att[1].content,'base64').toString(),'os: linux');
  assert.match(r.calls[0].body.text,/Attached: logs, device details/);
  const only=await run({...valid,device_details:'os: linux'},{ip:'3.3.3.3'});
  assert.deepEqual(only.calls[0].body.attachments.map((a)=>a.filename),['noyce-device-details.txt']);
});

test('a subject cannot carry line breaks or control characters',()=>{
  const report=api.parseReport({...valid,description:'\n\n  Line one\u0007\r\nBcc: x@y.z'});
  assert.equal(api.subjectFor(report),'[Bug] Line one');
  const long=api.parseReport({...valid,description:'y'.repeat(300)});
  assert.ok(api.subjectFor(long).length<=110);
});

test('when Resend refuses the report it answers 502 and never claims success',async()=>{
  const r=await run({...valid,email:'me@example.org'},{m:mock([{ok:false}])});
  assert.equal(r.status,502);
  assert.equal(r.body.code,'delivery_failed');
  assert.equal(r.body.ok,undefined);
  assert.equal(r.calls.length,1);
});

test('a failed confirmation does not fail the report but is reported honestly',async()=>{
  const r=await run({...valid,email:'me@example.org'},{m:mock([{ok:true},{ok:false}])});
  assert.equal(r.status,200);
  assert.equal(r.body.ok,true);
  assert.equal(r.body.confirmation_sent,false);
});

test('a network error talking to Resend is a 502',async()=>{
  const r=await api.handleReport(post(valid),{env,fetch:async()=>{throw new Error('offline');}});
  assert.equal(r.status,502);
});

test('each IP gets 5 reports per 10 minutes, then 429 with Retry-After',async()=>{
  let now=1_000_000;
  const deps={env,fetch:mock().fetch,now:()=>now};
  for(let i=0;i<5;i++)assert.equal((await api.handleReport(post(valid,'9.9.9.9'),deps)).status,200);
  const blocked=await api.handleReport(post(valid,'9.9.9.9'),deps);
  assert.equal(blocked.status,429);
  assert.ok(Number(blocked.headers.get('retry-after'))>0);
  assert.equal((await blocked.json()).code,'rate_limited');
  assert.equal((await api.handleReport(post(valid,'8.8.8.8'),deps)).status,200);
  now+=10*60*1000+1;
  assert.equal((await api.handleReport(post(valid,'9.9.9.9'),deps)).status,200);
});
