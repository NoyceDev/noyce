// Signing out on the website or phone removes this device's push address first, and never waits on it for long.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import vm from 'node:vm';
const require=createRequire(import.meta.url), ts=require('typescript');
const compile=(path)=>ts.transpileModule(readFileSync(new URL(path,import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
const notificationsJs=compile('../lib/notifications.ts');
const SESSION={access_token:'session-token',user:{id:'user-1'}};

function storage(initial={}){const map=new Map(Object.entries(initial));return {getItem:k=>map.has(k)?map.get(k):null,setItem:(k,v)=>map.set(k,String(v)),removeItem:k=>map.delete(k),map};}

function loadNotifications({fetch,navigator={},Capacitor,localStorage=storage(),session=SESSION}){
 const supabase={auth:{getSession:async()=>({data:{session}})}};
 const context={exports:{},require:()=>({supabase}),window:{},navigator,fetch,localStorage,Capacitor,AbortSignal,console,setTimeout,clearTimeout,JSON};
 vm.runInNewContext(notificationsJs,context);return context.exports;
}

test('sign-out removes this browser push address from the account, then unsubscribes',async()=>{
 const calls=[];let unsubscribed=false;
 const subscription={endpoint:'https://push.example/abc',toJSON(){return {endpoint:this.endpoint};},unsubscribe:async()=>{unsubscribed=true;return true;}};
 const navigator={serviceWorker:{getRegistration:async()=>({pushManager:{getSubscription:async()=>subscription}})}};
 const api=loadNotifications({navigator,fetch:async(url,init)=>{calls.push({url,method:init.method,auth:init.headers.Authorization,body:JSON.parse(init.body)});return {ok:true};}});
 assert.equal(await api.removeDevicePushBeforeSignOut(),true);
 assert.deepEqual(calls,[{url:'/api/push/subscription',method:'DELETE',auth:'Bearer session-token',body:{endpoint:'https://push.example/abc'}}]);
 assert.equal(unsubscribed,true);
});

test('sign-out removes the Android app token and unregisters from Firebase',async()=>{
 const calls=[];let unregistered=false;const token='dQw4w9WgXcQ:APA91bH'+'a'.repeat(60);
 const local=storage({'noyce-native-push':'granted','noyce-native-push-token':token});
 const Capacitor={isNativePlatform:()=>true,Plugins:{PushNotifications:{unregister:async()=>{unregistered=true;},register:async()=>{},addListener:async()=>{},requestPermissions:async()=>({receive:'granted'})}}};
 const api=loadNotifications({Capacitor,localStorage:local,fetch:async(url,init)=>{calls.push({method:init.method,body:JSON.parse(init.body)});return {ok:true};}});
 assert.equal(await api.removeDevicePushBeforeSignOut(),true);
 assert.deepEqual(calls,[{method:'DELETE',body:{fcm_token:token}}]);
 assert.equal(unregistered,true);
 assert.equal(local.map.has('noyce-native-push-token'),false);
 assert.equal(api.getNotificationPermission(),'default');
});

test('a hanging push removal gives up quickly instead of holding up sign-out',async()=>{
 const subscription={endpoint:'https://push.example/abc',unsubscribe:async()=>true};
 const navigator={serviceWorker:{getRegistration:async()=>({pushManager:{getSubscription:async()=>subscription}})}};
 const api=loadNotifications({navigator,fetch:()=>new Promise(()=>{})});
 const started=Date.now();
 assert.equal(await api.removeDevicePushBeforeSignOut(50),false);
 assert.ok(Date.now()-started<1000);
});

test('a refused push removal keeps the subscription so the switch can try again',async()=>{
 let unsubscribed=false;
 const subscription={endpoint:'https://push.example/abc',unsubscribe:async()=>{unsubscribed=true;return true;}};
 const navigator={serviceWorker:{getRegistration:async()=>({pushManager:{getSubscription:async()=>subscription}})}};
 const api=loadNotifications({navigator,fetch:async()=>({ok:false})});
 assert.equal(await api.disableDeviceNotifications(),false);
 assert.equal(unsubscribed,false);
 assert.equal(await api.disableDeviceNotifications({localOnly:true}),true);
 assert.equal(unsubscribed,true);
});

test('AccountSource signs out after removing the push address, even when removal fails, and clears drafts',async()=>{
 const steps=[];
 const supabase={auth:{getSession:async()=>({data:{session:SESSION}}),signOut:async(how)=>{steps.push(`signOut ${how?.scope}`);return {error:null};}}};
 const modules={
  '../../lib/supabase':{supabase},
  '../../lib/notifications':{removeDevicePushBeforeSignOut:async()=>{steps.push('removePush');return false;}},
  '../../lib/remote-device':{forgetDevice:async()=>{steps.push('forgetDevice');throw new Error('storage blocked');},forgetJake:async()=>{steps.push('forgetJake');throw new Error('storage blocked');}},
  '../../lib/widget-bridge':{publishWidgetSnapshot(){},clearWidgets(){},hasWidgets:()=>false},
  './remote':{RemoteLink:class{desktopId='';start(){}onChange(){}reconnect(){steps.push('reconnect');}}},
  './outbox':{Outbox:class{async reload(){}},clearOutbox:async()=>{steps.push('clearOutbox');}},
  // Jake's key, as this device keeps it in memory to ask him sealed over Remote.
  './jake-sealed':{JakeSealed:class{forget(){steps.push('forgetSealed');}ask(){return null;}}},
  '../ui/drafts':{drafts:{clearAll(){steps.push('clearDrafts');}}},
 };
 const context={exports:{},require:(name)=>modules[name]||{},console,setTimeout,clearTimeout};
 vm.runInNewContext(compile('../app-ui/data/account.ts'),context);
 const source=new context.exports.AccountSource();
 await source.account.signOut();
  assert.deepEqual(steps,['removePush','forgetDevice','forgetSealed','forgetJake','clearOutbox','clearDrafts','signOut local','reconnect']);
});
