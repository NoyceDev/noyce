// POST /api/waitlist: validation, the Resend calls it makes, and that it never reveals who is on the list.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import vm from 'node:vm';
const require=createRequire(import.meta.url),ts=require('typescript');
const load=(file,extra={})=>{
  const code=ts.transpileModule(readFileSync(new URL(`../lib/${file}`,import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
  const context={exports:{},Response,Buffer,TextEncoder,JSON,Date,Math,Map,Error,...extra};
  vm.runInNewContext(code,context);
  return context.exports;
};
const report=load('report.ts');
const api=load('waitlist.ts',{require:(p)=>{assert.equal(p,'./report');return report;}});

const post=(body,ip='1.1.1.1')=>new Request('https://noyce.dev/api/waitlist',{method:'POST',headers:{'x-forwarded-for':ip,'content-type':'application/json'},body:typeof body==='string'?body:JSON.stringify(body)});
function mock(statuses=[]){
  const calls=[];
  const fetch=async(url,init)=>{calls.push({url,body:JSON.parse(init.body)});return new Response('{}',{status:statuses[calls.length-1]??200});};
  return {calls,fetch};
}
const env={RESEND_API_KEY:'re_test_key_123456',JAKE_WAITLIST_SEGMENT_ID:'seg_1'};
const run=(body,{e=env,m=mock(),ip}={})=>api.handleWaitlist(post(body,ip),{env:e,fetch:m.fetch}).then(async(r)=>({status:r.status,body:await r.json(),calls:m.calls}));
test.beforeEach(()=>api.resetRateLimit());

test('no key answers 503 and calls nothing',async()=>{
  const r=await run({email:'a@b.co'},{e:{}});
  assert.equal(r.status,503);
  assert.equal(r.calls.length,0);
});

test('a new address becomes a contact in the segment and gets one confirmation',async()=>{
  const r=await run({email:'  Ada@Example.com '});
  assert.equal(r.status,200);
  assert.deepEqual(r.body,{ok:true});
  assert.equal(r.calls[0].url,'https://api.resend.com/contacts');
  assert.deepEqual(r.calls[0].body,{email:'ada@example.com',unsubscribed:false,segments:[{id:'seg_1'}]});
  assert.equal(r.calls[1].url,'https://api.resend.com/emails');
  assert.deepEqual(r.calls[1].body.to,['ada@example.com']);
  assert.match(r.calls[1].body.text,/unsubscribe/);
  assert.equal(r.calls.length,2);
});

test('an address already on the list gets the same answer and no second email',async()=>{
  const r=await run({email:'ada@example.com'},{m:mock([409])});
  assert.equal(r.status,200);
  assert.deepEqual(r.body,{ok:true});
  assert.equal(r.calls.length,1);
});

test('bad input is a 400 and calls nothing',async()=>{
  for(const body of [{email:'nope'},{email:5},'{bad',[1],'x'.repeat(3000)]){
    const r=await run(body);
    assert.equal(r.status,400,JSON.stringify(body).slice(0,40));
    assert.equal(r.calls.length,0);
  }
});

test('the hidden field catches bots without adding them',async()=>{
  const r=await run({email:'bot@spam.co',website:'http://x'});
  assert.equal(r.status,200);
  assert.equal(r.calls.length,0);
});

test('a Resend failure is a 502 and sends no confirmation',async()=>{
  const r=await run({email:'ada@example.com'},{m:mock([500])});
  assert.equal(r.status,502);
  assert.equal(r.calls.length,1);
});

test('six sign-ups from one address in ten minutes: the sixth is 429',async()=>{
  for(let i=0;i<5;i++) assert.equal((await run({email:`a${i}@b.co`},{ip:'9.9.9.9'})).status,200);
  const r=await run({email:'a6@b.co'},{ip:'9.9.9.9'});
  assert.equal(r.status,429);
});
