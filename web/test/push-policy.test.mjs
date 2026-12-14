import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import vm from 'node:vm';
const require=createRequire(import.meta.url),ts=require('typescript');
const code=()=>ts.transpileModule(readFileSync(new URL('../lib/push-policy.ts',import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
test('push subscriptions accept only vendor endpoints and bounded keys',()=>{
 const ctx={exports:{},URL};vm.runInNewContext(code(),ctx);
 const value={endpoint:'https://fcm.googleapis.com/wp/test',keys:{p256dh:'a'.repeat(87),auth:'b'.repeat(22)}};
 assert.ok(ctx.exports.notificationSubscription(value));
 for(const endpoint of ['http://fcm.googleapis.com/test','https://127.0.0.1/test','https://fcm.googleapis.com.evil.test/test','https://user@fcm.googleapis.com/test','https://fcm.googleapis.com:444/test'])assert.equal(ctx.exports.notificationSubscription({...value,endpoint}),null);
 assert.equal(ctx.exports.notificationSubscription({...value,keys:{p256dh:'bad',auth:'bad'}}),null);
});
test('push notification request formats redacted event payload without chat content',()=>{
 const ctx={exports:{},URL};vm.runInNewContext(code(),ctx);
 assert.equal(typeof ctx.exports.parsePushNotificationRequest,'function');
 const generic=ctx.exports.parsePushNotificationRequest({event_id:'test-1',kind:'agent_event'});
 assert.equal(generic.tag,'test-1');
 assert.equal(generic.title,'Noyce');
 assert.equal(generic.body,'An agent needs your attention or finished its turn. Open Noyce for details.');
 const rich=ctx.exports.parsePushNotificationRequest({
  event_id:'approval:s1:123',
  kind:'agent_event',
  event:'approval_waiting',
  agent:'Claude Code',
  session_title:'Fix auth\nsecret chat content'
 });
 assert.equal(rich.title,'Noyce');
 assert.ok(rich.body.includes('Claude Code'));
 assert.ok(rich.body.includes('Needs approval'));
 assert.ok(!rich.body.includes('secret chat content'));
 assert.ok(!rich.body.includes('\n'));
 assert.equal(ctx.exports.parsePushNotificationRequest({event_id:'bad',kind:'agent_event',event:'unknown_event'}),null);
 assert.equal(ctx.exports.parsePushNotificationRequest({event_id:'bad id!',kind:'agent_event'}),null);
});
test('push notification request supports budget events and safe conversation deep-link',()=>{
 const ctx={exports:{},URL};vm.runInNewContext(code(),ctx);
 const budget=ctx.exports.parsePushNotificationRequest({
  event_id:'budget:plan1:80',
  kind:'agent_event',
  event:'budget_warning',
  agent:'Noyce',
  conversation_id:'sess-42'
 });
 assert.ok(budget);
 assert.ok(budget.body.includes('Budget warning'));
 assert.equal(budget.data.url,'/console#/chat/sess-42');
 const exceeded=ctx.exports.parsePushNotificationRequest({
  event_id:'budget:plan1:100',
  kind:'agent_event',
  event:'budget_exceeded'
 });
 assert.ok(exceeded);
 assert.ok(exceeded.body.includes('Budget limit reached'));
 assert.equal(exceeded.data.url,'/console');
 assert.equal(ctx.exports.parsePushNotificationRequest({
  event_id:'bad-conv',
  kind:'agent_event',
  event:'approval_waiting',
  conversation_id:'../etc/passwd'
 }),null);
});

test('background job push names completion and failure without sending task output',()=>{
 const ctx={exports:{},URL};vm.runInNewContext(code(),ctx);
 for(const [event,label] of [['background_task_finished','Background task finished'],['background_task_failed','Background task failed']]){
   const parsed=ctx.exports.parsePushNotificationRequest({event_id:'job:123',kind:'agent_event',event,agent:'Codex',session_title:'private task output'});
   assert.ok(parsed);
   assert.equal(parsed.body,`[Codex] ${label}`);
   assert.equal(parsed.body.includes('private'),false);
 }
});

test('push notification formats per-host and profile prefix cleanly and rejects invalid host/profile metadata',()=>{
 const ctx={exports:{},URL};vm.runInNewContext(code(),ctx);
 const vmPush=ctx.exports.parsePushNotificationRequest({
  event_id:'apr:vm:1',
  kind:'agent_event',
  event:'approval_waiting',
  agent:'Claude Code',
  host_name:'Oracle VM',
  profile_name:'Work',
  conversation_id:'conv-1'
 });
 assert.ok(vmPush);
 assert.equal(vmPush.body,'[Oracle VM · Work] Claude Code: Needs approval');

 const hostOnly=ctx.exports.parsePushNotificationRequest({
  event_id:'apr:vm:2',
  kind:'agent_event',
  event:'turn_finished',
  agent:'Codex',
  host_name:'Laptop'
 });
 assert.ok(hostOnly);
 assert.equal(hostOnly.body,'[Laptop] Codex: Turn finished');

 assert.equal(ctx.exports.parsePushNotificationRequest({
  event_id:'apr:bad:1',
  kind:'agent_event',
  event:'approval_waiting',
  host_name:{bad:true}
 }),null);
 assert.equal(ctx.exports.parsePushNotificationRequest({
  event_id:'apr:bad:2',
  kind:'agent_event',
  event:'approval_waiting',
  profile_name:123
 }),null);
});
