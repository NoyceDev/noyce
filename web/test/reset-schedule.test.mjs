import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import vm from 'node:vm';
const require=createRequire(import.meta.url),ts=require('typescript');
const policyContext={exports:{},URL};
vm.runInNewContext(ts.transpileModule(readFileSync(new URL('../lib/push-policy.ts',import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS}}).outputText,policyContext);
function route(account){
 const ctx={exports:{},Response,Date,require:(id)=>id.includes('push-account')?{pushAccount:async()=>account}:policyContext.exports};
 const code=ts.transpileModule(readFileSync(new URL('../app/api/push/schedule/route.ts',import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
 vm.runInNewContext(code,ctx);return ctx.exports.POST;
}
const desktop='a'.repeat(32);
const request=body=>new Request('https://example.test/api/push/schedule',{method:'POST',body:JSON.stringify(body)});
test('reset scheduling requires sign-in and rejects invalid or oversized dates',async()=>{
 assert.equal((await route(null)(request({}))).status,401);
 const post=route({client:{rpc:()=>{throw Error('invalid input reached storage');}},user:{id:'owner'}});
 for(const body of [null,{}, {desktop_id:desktop,schedules:[null]}, {desktop_id:desktop,schedules:[{event_id:'reset',kind:'agent_event',event:'limit_reset',due_at:'yesterday'}]}]){
  assert.equal((await post(request(body))).status,400);
 }
});
test('reset scheduling replaces only this desktop and stores generic expected wording',async()=>{
 let args;
 const post=route({client:{rpc:async(name,value)=>{args={name,value};return {error:null};}},user:{id:'owner'}});
 const result=await post(request({desktop_id:desktop,schedules:[{event_id:'quota-reset:codex:1',kind:'agent_event',event:'limit_reset',agent:'Codex',desktop_id:desktop,due_at:new Date(Date.now()+60000).toISOString()}]}));
 assert.equal(result.status,200);
 assert.equal(args.name,'replace_reset_schedules');
 assert.equal(args.value.desktop,desktop);
 assert.equal(args.value.items[0].user_id,'owner');
 assert.match(args.value.items[0].payload.body,/expected to reset/);
 assert.equal(Object.keys(args.value.items[0].payload.sealed).length,0);
 assert.equal((await post(request({desktop_id:desktop,schedules:[]}))).status,200);
 assert.equal(args.value.items.length,0);
});
test('scheduler authenticates cron and shares delivery before deleting each desktop queue row',async()=>{
 const removed=[],sent=[];
 const rows=[{user_id:'owner',desktop_id:desktop,event_id:'reset',due_at:new Date(Date.now()-1000).toISOString(),payload:{body:'expected'}}];
 const query={select:()=>query,lte:()=>query,limit:async()=>({data:rows,error:null}),delete:()=>query,eq:(key,value)=>{removed.push([key,value]);return query;}};
 const ctx={exports:{},Response,Date,process:{env:{CRON_SECRET:'secret',SUPABASE_SERVICE_ROLE_KEY:'server-only'}},require:id=>{
  if(id.includes('supabase-js'))return {createClient:()=>({from:()=>query})};
  if(id.includes('deliver-push'))return {deliverPush:async(account,payload)=>{sent.push([account.user.id,payload]);return Response.json({ok:true});}};
  return {supabaseUrl:'https://example.test'};
 }};
 vm.runInNewContext(ts.transpileModule(readFileSync(new URL('../app/api/push/due/route.ts',import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText,ctx);
 assert.equal((await ctx.exports.GET(new Request('https://example.test'))).status,401);
 assert.equal((await ctx.exports.GET(new Request('https://example.test',{headers:{authorization:'Bearer secret'}}))).status,200);
 assert.equal(sent.length,1);
 assert.deepEqual(removed,[['user_id','owner'],['event_id','reset'],['desktop_id',desktop]]);
});
