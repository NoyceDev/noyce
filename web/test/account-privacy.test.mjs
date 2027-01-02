// Settings > Account on the website and phone: export everything the account holds, and delete it.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import vm from 'node:vm';
const require=createRequire(import.meta.url), ts=require('typescript');
const compile=(path)=>ts.transpileModule(readFileSync(new URL(path,import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
const USER={id:'user-1',email:'Me@Example.com',created_at:'2026-01-01T00:00:00Z',last_sign_in_at:'2026-12-01T00:00:00Z',identities:[{provider:'github'}]};

function fakeSupabase(tables,log){
  return {
    auth:{
      getUser:async()=>({data:{user:USER},error:null}),
      getSession:async()=>({data:{session:{access_token:'session-token',user:USER}}}),
      signOut:async(options)=>{log.push(['signOut',options]);return {error:null};},
    },
    from(table){
      const q={filters:[],select(columns){q.columns=columns;return q;},eq(k,v){q.filters.push([k,v]);return q;},order(){return q;},
        range(from,to){log.push(['read',table,q.columns,JSON.stringify(q.filters),from]);const t=tables[table];
          return Promise.resolve(t&&t.error?{data:null,error:t.error}:{data:(t||[]).slice(from,to+1),error:null});}};
      return q;
    },
  };
}

function loadPrivacy({tables={},fetch,stores=[]}={}){
  const log=[];
  const modules={
    '../../lib/supabase':{supabase:fakeSupabase(tables,log)},
    '../../lib/notifications':{disableDeviceNotifications:async(options)=>{log.push(['push',options]);return true;}},
    '../../lib/remote-device':{forgetAllDevices:async()=>{log.push(['forgetAllDevices']);}},
    './outbox':{clearOutbox:async()=>{log.push(['clearOutbox']);}},
    './offline-history':{clearAllOfflineHistory:async()=>{log.push(['clearAllOfflineHistory']);}},
  };
  const context={exports:{},require:(name)=>modules[name],fetch,AbortSignal,JSON,localStorage:stores[0],sessionStorage:stores[1],console};
  vm.runInNewContext(compile('../app-ui/data/account-privacy.ts'),context);
  return {api:context.exports,log};
}

function storage(entries){const map=new Map(Object.entries(entries));return {get length(){return map.size;},key:i=>[...map.keys()][i]??null,removeItem:k=>map.delete(k),map};}

test('export reads every account table for this user only, page by page',async()=>{
  const usage=Array.from({length:1500},(_,i)=>({dedup_key:`k${i}`}));
  const {api,log}=loadPrivacy({tables:{
    spawnt_desktops:[{id:'d1',live_snapshot:{generated_at:'x'}}],
    spawnt_device_requests:[{id:'r1',desktop_id:'d1'}],
    gnomcode_session_meta:{error:{code:'PGRST205'}},
    gnomcode_usage_record:usage,
    gnomcode_push_subscription:[{endpoint:'https://push.example/a',updated_at:'t'}],
    gnomcode_push_delivery:[],
  }});
  const out=JSON.parse(await api.exportAccountData(new Date('2026-12-04T00:00:00Z')));
  assert.equal(out.exported_at,'2026-12-04T00:00:00.000Z');
  assert.deepEqual(out.account,{id:'user-1',email:'Me@Example.com',created_at:'2026-01-01T00:00:00Z',last_sign_in_at:'2026-12-01T00:00:00Z',sign_in_methods:['github']});
  assert.equal(out.desktops[0].live_snapshot.generated_at,'x');
  assert.equal(out.paired_devices.length,1);
  assert.deepEqual(out.usage_history_backup.sessions,[]);
  assert.equal(out.usage_history_backup.usage_records.length,1500);
  assert.deepEqual(out.notifications.push_addresses,[{endpoint:'https://push.example/a',updated_at:'t'}]);
  const reads=log.filter(e=>e[0]==='read');
  assert.deepEqual([...new Set(reads.map(e=>e[1]))].sort(),['gnomcode_push_delivery','gnomcode_push_subscription','gnomcode_session_meta','gnomcode_usage_record','noyce_credential_hosts','noyce_credential_items','noyce_jake_closed','noyce_jake_devices','noyce_jake_holder','noyce_jake_inbox','noyce_jake_items','noyce_jake_keys','noyce_lost','spawnt_desktops','spawnt_device_requests']);
  // Jake's part is there, and empty for an account that never had him.
  assert.deepEqual(out.jake,{devices:[],state:[],sealed_keys:[],sealed_items:[],waiting_messages:[],sealed_closing_lists:[]});
  assert.deepEqual(out.lost_devices,[]);
  assert.ok(reads.every(e=>e[3]===JSON.stringify([['user_id','user-1']])));
  assert.deepEqual(reads.filter(e=>e[1]==='gnomcode_usage_record').map(e=>e[4]),[0,1000]);
  assert.equal(reads.find(e=>e[1]==='gnomcode_push_subscription')[2],'endpoint,updated_at');
});

test('export fails clearly when a table cannot be read',async()=>{
  const {api}=loadPrivacy({tables:{spawnt_desktops:{error:{code:'500'}}}});
  await assert.rejects(api.exportAccountData(),/could not read spawnt_desktops/);
});

test('after the server deletes the account this device is cleared and signed out',async()=>{
  const calls=[];
  const local=storage({'noyce-theme':'dark','noyce-native-push-token':'t','other-site':'keep'}),session=storage({'noyce-pwa-lock-session-v1':'1'});
  const {api,log}=loadPrivacy({stores:[local,session],fetch:async(url,init)=>{calls.push({url,auth:init.headers.Authorization,body:JSON.parse(init.body)});return {ok:true,json:async()=>({ok:true})};}});
  assert.equal((await api.deleteAccount('me@example.com')).ok,true);
  assert.deepEqual(calls,[{url:'/api/account/delete',auth:'Bearer session-token',body:{email:'me@example.com'}}]);
  assert.deepEqual(log.map(e=>e[0]),['push','signOut','forgetAllDevices','clearOutbox','clearAllOfflineHistory']);
  assert.equal(log[0][1].localOnly,true);
  assert.equal(log[1][1].scope,'local');
  assert.deepEqual([...local.map.keys()],['other-site']);
  assert.equal(session.map.size,0);
});

test('a server without deletion set up leaves everything in place and offers email',async()=>{
  const local=storage({'noyce-theme':'dark'});
  const {api,log}=loadPrivacy({stores:[local,storage({})],fetch:async()=>({ok:false,json:async()=>({error:'Deleting from the app is not set up on this server yet. Nothing was deleted.',fallback:'email'})})});
  const result=await api.deleteAccount('me@example.com');
  assert.equal(result.ok,false);assert.equal(result.fallback,true);assert.match(result.error,/Nothing was deleted/);
  assert.deepEqual(log,[]);assert.equal(local.map.size,1);
});

// The route: verifies the caller, then deletes only that user's data.
function loadRoute({account,rpcError=null,env={},tableErrors={}}){
  const log=[];
  const admin={
    from(table){return {delete(){return {eq:async(k,v)=>{log.push(['delete',table,k,v]);return {error:tableErrors[table]||null};}};}};},
    auth:{admin:{deleteUser:async(id)=>{log.push(['deleteUser',id]);return {error:null};}}},
  };
  const client={rpc:async(name)=>{log.push(['rpc',name]);return {error:rpcError};}};
  const modules={
    '@supabase/supabase-js':{createClient:(url,key)=>{log.push(['admin',key]);return admin;}},
    '../../../../lib/push-account':{pushAccount:async()=>account&&{client,user:account}},
    '../../../../lib/supabase':{supabaseUrl:'https://project.example'},
    // The check itself is tested in api-routes.test.mjs; these calls carry no Origin.
    '../../../../lib/same-origin':{crossOrigin:()=>null},
  };
  const context={exports:{},require:(name)=>modules[name],process:{env},Response,JSON};
  vm.runInNewContext(compile('../app/api/account/delete/route.ts'),context);
  const call=async(body)=>{const r=await context.exports.POST({json:async()=>body});return {status:r.status,body:await r.json()};};
  return {call,log};
}

test('the delete route needs a signed-in caller who types their own email',async()=>{
  assert.equal((await loadRoute({account:null}).call({email:'me@example.com'})).status,401);
  const wrong=loadRoute({account:USER});
  assert.equal((await wrong.call({email:'someone@example.com'})).status,400);
  assert.deepEqual(wrong.log,[]);
});

test('the delete route uses delete_my_account with the caller token first',async()=>{
  const {call,log}=loadRoute({account:USER,env:{SUPABASE_SERVICE_ROLE_KEY:'service-key'}});
  assert.deepEqual(await call({email:' me@example.com '}),{status:200,body:{ok:true}});
  assert.deepEqual(log,[['rpc','delete_my_account']]);
});

test('without the function or a service key the route says to email instead',async()=>{
  const {call,log}=loadRoute({account:USER,rpcError:{code:'PGRST202'}});
  const r=await call({email:'me@example.com'});
  assert.equal(r.status,503);assert.equal(r.body.fallback,'email');
  assert.deepEqual(log,[['rpc','delete_my_account']]);
});

test('with a service key the route deletes only the caller rows, then the sign-in',async()=>{
  const {call,log}=loadRoute({account:USER,rpcError:{code:'PGRST202'},env:{SUPABASE_SERVICE_ROLE_KEY:'service-key'},tableErrors:{gnomcode_session_meta:{code:'42P01'}}});
  assert.equal((await call({email:'me@example.com'})).status,200);
  const deletes=log.filter(e=>e[0]==='delete');
  assert.deepEqual(deletes.map(e=>e[1]),['noyce_lost','noyce_jake_inbox','noyce_jake_items','noyce_jake_keys','noyce_jake_devices','noyce_jake_closed','noyce_jake_holder','noyce_credential_items','noyce_credential_hosts','gnomcode_push_delivery','gnomcode_push_subscription','gnomcode_usage_record','gnomcode_session_meta','spawnt_device_requests','spawnt_desktops']);
  assert.ok(deletes.every(e=>e[2]==='user_id' && e[3]==='user-1'));
  assert.deepEqual(log.at(-1),['deleteUser','user-1']);
});

test('the delete function only ever acts on the caller and is closed to anonymous use',()=>{
  const sql=readFileSync(new URL('../../supabase/migrations/20261204120100_delete_my_account.sql',import.meta.url),'utf8');
  assert.match(sql,/security definer/);
  assert.match(sql,/set search_path = ''/);
  assert.match(sql,/me uuid := \(select auth\.uid\(\)\)/);
  assert.doesNotMatch(sql,/delete_my_account\([^)]/);
  for(const table of ['gnomcode_push_delivery','gnomcode_push_subscription','gnomcode_usage_record','gnomcode_session_meta','spawnt_device_requests','spawnt_desktops'])assert.match(sql,new RegExp(`delete from public\\.${table} where user_id = me;`));
  assert.match(sql,/delete from auth\.users where id = me;/);
  assert.match(sql,/revoke all on function public\.delete_my_account\(\) from public, anon;/);
  assert.match(sql,/grant execute on function public\.delete_my_account\(\) to authenticated;/);
});

test('sign-in sync tables are owner-only, ciphertext-shaped, revoke on host removal and leave with the account',()=>{
  const sql=readFileSync(new URL('../../supabase/migrations/20261218120000_credential_sync.sql',import.meta.url),'utf8');
  for(const table of ['noyce_credential_hosts','noyce_credential_items']){
    assert.match(sql,new RegExp(`alter table public\\.${table} enable row level security;`));
    assert.match(sql,new RegExp(`for all to authenticated\\s+using \\(\\(select auth\\.uid\\(\\)\\) = user_id\\) with check \\(\\(select auth\\.uid\\(\\)\\) = user_id\\);`));
  }
  assert.match(sql,/revoke all on public\.noyce_credential_hosts, public\.noyce_credential_items from anon, authenticated;/);
  // Keys and ids are hex, envelopes are bounded {salt, ciphertext} maps, versions start at 1.
  assert.match(sql,/public_key text not null check \(public_key ~ '\^\[a-f0-9\]\{64\}\$'\)/);
  assert.match(sql,/version bigint not null check \(version >= 1\)/);
  assert.match(sql,/check \(public\.noyce_credential_envelopes_valid\(envelopes\)\)/);
  assert.match(sql,/jsonb_object_keys\(envelopes\)\) <= 16/);
  assert.match(sql,/primary key \(user_id,item\)/);
  // A desktop removed from the account takes its key with it, and a removed key its envelopes.
  assert.match(sql,/references public\.spawnt_desktops\(user_id,id\) on delete cascade/);
  assert.match(sql,/set envelopes = envelopes - old\.id/);
  assert.match(sql,/after delete on public\.noyce_credential_hosts/);
  // A write that races a removal cannot give the removed host an envelope, and only listed hosts publish.
  assert.match(sql,/before insert or update on public\.noyce_credential_items/);
  assert.match(sql,/where h\.user_id = new\.user_id and h\.id = e\.key/);
  assert.match(sql,/where h\.user_id = new\.user_id and h\.id = new\.source_id/);
  // Delete my account clears both, before the desktops they hang from.
  const body=sql.slice(sql.indexOf('create or replace function public.delete_my_account()'));
  assert.match(body,/security definer/);
  assert.ok(body.indexOf('delete from public.noyce_credential_items where user_id = me;')<body.indexOf('delete from public.spawnt_desktops where user_id = me;'));
  assert.match(body,/delete from public\.noyce_credential_hosts where user_id = me;/);
  assert.match(body,/revoke all on function public\.delete_my_account\(\) from public, anon;/);
});

test('what is stored of Jake is owner-only, written through functions and leaves with the account',()=>{
  const read=(name)=>readFileSync(new URL(`../../supabase/migrations/${name}`,import.meta.url),'utf8');
  const sql=read('20261225180000_jake_in_the_account.sql');
  const tables=[...sql.matchAll(/create table if not exists public\.(\w+)/g)].map(m=>m[1]);
  assert.deepEqual([...tables].sort(),['noyce_jake_devices','noyce_jake_holder','noyce_jake_inbox','noyce_jake_items','noyce_jake_keys']);
  const body=(text)=>text.slice(text.indexOf('create or replace function public.delete_my_account()'));
  for(const table of tables){
    assert.match(sql,new RegExp(`alter table public\\.${table} enable row level security;`));
    assert.match(body(sql),new RegExp(`delete from public\\.${table} where user_id = me;`));
  }
  // Devices are the only table a signed-in device writes to directly, and never their keys.
  assert.deepEqual(sql.match(/grant (insert|update|delete|all)[^;]*;/g),['grant insert (user_id,id,kind,name,public_key), update (name,state), delete on public.noyce_jake_devices to authenticated;']);
  // Deleting the account still clears everything it cleared before.
  const cleared=(text)=>body(text).match(/delete from (public|auth)\.\w+ where \w+ = me;/g);
  for(const line of cleared(read('20261218120000_credential_sync.sql')))assert.ok(cleared(sql).includes(line),line);
  // Files stay on the device they were sent from.
  assert.doesNotMatch(sql,/storage\.(buckets|objects)/);
  assert.match(body(sql),/revoke all on function public\.delete_my_account\(\) from public, anon;/);
});

test('letting a device in gives a signed-in device no table of Jake to write, and deleting the account clears the one it adds',()=>{
  const sql=readFileSync(new URL('../../supabase/migrations/20261225210000_jake_devices.sql',import.meta.url),'utf8');
  // One table: the closing list of each key that ended. It is read by its owner and written by nobody directly.
  assert.deepEqual([...sql.matchAll(/create table if not exists public\.(\w+)/g)].map(m=>m[1]),['noyce_jake_closed']);
  assert.match(sql,/alter table public\.noyce_jake_closed enable row level security;/);
  assert.match(sql,/revoke all on public\.noyce_jake_closed from anon, authenticated;\s*grant select on public\.noyce_jake_closed to authenticated;/);
  assert.match(sql.slice(sql.indexOf('create or replace function public.delete_my_account()')),/delete from public\.noyce_jake_closed where user_id = me;/);
  // Nothing of Jake's is written directly any more: the rights the step before gave on devices go, and none comes.
  assert.match(sql,/revoke insert, update, delete on public\.noyce_jake_devices from authenticated;/);
  assert.equal(sql.match(/grant (insert|update|delete|all)[^;]*;/g),null);
  // Every write is a function that acts on the caller's own rows.
  const functions=[...sql.matchAll(/create or replace function public\.(\w+)\(/g)].map(m=>m[1]);
  assert.deepEqual(functions,['noyce_jake_proven','noyce_jake_list','noyce_jake_first','noyce_jake_put_roster','noyce_jake_seal','noyce_jake_remove','noyce_jake_start_over','noyce_jake_take','noyce_jake_release','noyce_jake_put','noyce_jake_send','delete_my_account']);
  assert.equal(sql.match(/security definer/g).length,functions.length);
  assert.equal(sql.match(/set search_path = ''/g)?.length,functions.length);
  // Nobody who is not signed in calls one, the check of the proof is called by the others only, and so are
  // the functions of the step before that asked for no proof.
  const granted=sql.match(/grant execute on function ([^;]*) to authenticated;/g).join(' ');
  for(const name of functions.filter(it=>it!=='noyce_jake_proven')){
    assert.match(sql,new RegExp(`revoke all on function[^;]*public\\.${name}\\([^;]*from public, anon;`));
    assert.match(granted,new RegExp(`public\\.${name}\\(`),name);
  }
  assert.match(sql,/revoke all on function public\.noyce_jake_take\(text,bigint\)[^;]*public\.noyce_jake_put_keys\(text,bigint,boolean,jsonb\),\s*public\.noyce_jake_proven\(bytea\) from public, anon, authenticated;/);
  assert.doesNotMatch(granted,/noyce_jake_proven|noyce_jake_put_keys|noyce_jake_take\(text|noyce_jake_release\(bigint|noyce_jake_put\(bigint|noyce_jake_send\(text,text,bigint/);
  // The proof goes into nothing that is said back.
  assert.doesNotMatch(sql,/raise exception[^;]*p_proof/);
  assert.doesNotMatch(sql,/storage\.(buckets|objects)/);
});

test('that a device was lost is read by its owner, written by one function and leaves with the account',()=>{
  const read=(name)=>readFileSync(new URL(`../../supabase/migrations/${name}`,import.meta.url),'utf8');
  const sql=read('20261226020000_lost_device.sql');
  assert.deepEqual([...sql.matchAll(/create table if not exists public\.(\w+)/g)].map(m=>m[1]),['noyce_lost']);
  assert.match(sql,/alter table public\.noyce_lost enable row level security;/);
  assert.match(sql,/revoke all on public\.noyce_lost from anon, authenticated;\s*grant select on public\.noyce_lost to authenticated;/);
  assert.equal(sql.match(/grant (insert|update|delete|all)[^;]*;/g),null);
  // Every function acts for a sign-in that still exists (`supabase/tests/lost_device.test.mjs` proves it).
  const functions=sql.split('create or replace function public.').slice(1).map(it=>it.split('$$;')[0]);
  assert.equal(functions.length,8);
  // One only puts names together, reads nothing and can be called by nobody from outside.
  assert.deepEqual(functions.filter(it=>!it.includes('security definer')).map(it=>it.split('(')[0]),['noyce_lost_names']);
  assert.match(sql,/revoke all on function public\.noyce_lost_names\(text\[\],text\) from public, anon, authenticated;/);
  for(const it of functions.filter(it=>it.includes('security definer')&&!it.startsWith('noyce_session_live(')))assert.match(it,/public\.noyce_(signed_in|session_live)\(\)/,it.slice(0,30));
  const body=(text)=>text.slice(text.indexOf('create or replace function public.delete_my_account()'));
  const cleared=(text)=>body(text).match(/delete from (public|auth)\.\w+ where \w+ = me;/g);
  for(const line of [...cleared(read('20261225210000_jake_devices.sql')),'delete from public.noyce_lost where user_id = me;'])assert.ok(cleared(sql).includes(line),line);
});
