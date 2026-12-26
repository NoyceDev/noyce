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
test('what a push says without the key names the agent and never the chat',()=>{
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
 assert.equal(rich.body,'Claude Code needs your approval.');
 assert.equal(ctx.exports.parsePushNotificationRequest({event_id:'bad',kind:'agent_event',event:'unknown_event'}),null);
 assert.equal(ctx.exports.parsePushNotificationRequest({event_id:'bad id!',kind:'agent_event'}),null);
});
test('the link says which computer sent it, after what an older console reads',()=>{
 const ctx={exports:{},URL};vm.runInNewContext(code(),ctx);
 const url=more=>ctx.exports.parsePushNotificationRequest({event_id:'e',kind:'agent_event',event:'turn_finished',...more})?.data.url;
 const desk='b'.repeat(32);
 assert.equal(url({conversation_id:'codex:1',desktop_id:desk}),`/console#/chat/codex%3A1/${desk}`);
 assert.equal(url({desktop_id:desk}),`/console#/home//${desk}`);
 assert.equal(url({conversation_id:'jake',desktop_id:desk}),'/console#/jake');
 for(const odd of ['../x',7,'b'.repeat(33),undefined])assert.equal(url({conversation_id:'c',desktop_id:odd}),'/console#/chat/c');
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
 assert.equal(budget.body,'A budget is nearly used up.');
 assert.equal(budget.data.url,'/console#/chat/sess-42');
 const exceeded=ctx.exports.parsePushNotificationRequest({
  event_id:'budget:plan1:100',
  kind:'agent_event',
  event:'budget_exceeded'
 });
 assert.ok(exceeded);
 assert.equal(exceeded.body,'A budget is used up.');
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
 for(const [event,label] of [['background_task_finished','A background job is done.'],['background_task_failed','A background job failed.']]){
   const parsed=ctx.exports.parsePushNotificationRequest({event_id:'job:123',kind:'agent_event',event,agent:'Codex',session_title:'private task output'});
   assert.ok(parsed);
   assert.equal(parsed.body,label);
 }
});

test('Jake is the sender of his messages, and a limit is told in words',()=>{
 const ctx={exports:{},URL};vm.runInNewContext(code(),ctx);
 const ask=(more)=>ctx.exports.parsePushNotificationRequest({event_id:'e:1',kind:'agent_event',...more});
 const jake=ask({event:'jake',conversation_id:'jake'});
 assert.deepEqual([jake.title,jake.body,jake.data.url],['Jake','New message','/console#/jake']);
 assert.equal(ask({event:'limit_reset',agent:'Antigravity'}).body,'Antigravity\u2019s limit has reset.');
 assert.equal(ask({event:'turn_finished',agent:{bad:true}}),null);
});
test('sealed words are passed on as they are, and only when they fit',()=>{
 const ctx={exports:{},URL};vm.runInNewContext(code(),ctx);
 const ask=(sealed)=>ctx.exports.parsePushNotificationRequest({event_id:'e:1',kind:'agent_event',event:'jake',sealed});
 const kid='0a'.repeat(16),box='A'.repeat(60)+'==';
 assert.equal(ask({[kid]:box}).sealed[kid],box);
 for(const bad of ['x',null,{short:box},{[kid]:'not base64!'},{[kid]:'A'.repeat(3000)},{[kid]:7}])assert.equal(ask(bad),null);
 assert.equal(ask(Object.fromEntries(Array.from({length:9},(_,i)=>[String(i).repeat(32),box]))),null);
});

test('a chat has one notification, and a reminder is never replaced',()=>{
 const ctx={exports:{},URL};vm.runInNewContext(code(),ctx);const policy=ctx.exports;
 const tag=(event_id,conversation_id,event)=>policy.parsePushNotificationRequest({event_id,kind:'agent_event',conversation_id,event}).tag;
 assert.equal(tag('turn-1','codex:a','turn_finished'),tag('approval-2','codex:a','approval_waiting'));
 assert.equal(tag('turn-1','codex:a'),tag('turn-2','codex:a'),'also from an older computer');
 assert.notEqual(tag('turn-1','codex:a'),tag('turn-1','codex:b'));
 assert.equal(tag('jake-1','jake','jake'),tag('jake-2','jake','jake'));
 assert.notEqual(tag('reminder-1','jake','jake'),tag('jake-2','jake','jake'));
 assert.notEqual(tag('reminder-1','jake','jake'),tag('reminder-2','jake','jake'));
 assert.notEqual(tag('limit-1','','limit_low'),tag('limit-2','','limit_low'));
});
