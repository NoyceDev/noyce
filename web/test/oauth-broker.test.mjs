// The noyce.dev sign-in service (/api/oauth/*): signed state, PKCE check, provider requests,
// error mapping, the callback redirect and page, config and request limits. fetch is always mocked.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import {createHash} from 'node:crypto';
import vm from 'node:vm';
const require=createRequire(import.meta.url),ts=require('typescript');

// Loads lib/oauth-broker/*.ts the way the report test loads lib/report.ts, with relative imports.
const cache={};
function load(name){
  if(cache[name])return cache[name].exports;
  const code=ts.transpileModule(readFileSync(new URL(`../lib/oauth-broker/${name}.ts`,import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
  const module={exports:{}};cache[name]=module;
  const req=(spec)=>spec.startsWith('./')?load(spec.slice(2)):require(spec);
  vm.runInNewContext(code,{module,exports:module.exports,require:req,Response,Request,URL,URLSearchParams,Buffer,TextEncoder,JSON,Date,Math,Map,Set,Error,Number,Object,Array,String,AbortSignal,Promise,console});
  return module.exports;
}
const broker=load('broker'),state=load('state'),providers=load('providers');

const KEY='k'.repeat(40);
const SECRETS={GITHUB:'gh-secret-XYZ',GITLAB:'gl-secret-XYZ',LINEAR:'lin-secret-XYZ',JIRA:'jira-secret-XYZ',BITBUCKET:'bb-secret-XYZ'};
const env={NOYCE_OAUTH_STATE_KEY:KEY};
for(const [p,s] of Object.entries(SECRETS)){env[`NOYCE_OAUTH_${p}_CLIENT_ID`]=`${p.toLowerCase()}-client`;env[`NOYCE_OAUTH_${p}_CLIENT_SECRET`]=s;}
const ALL=['github','gitlab','linear','jira','bitbucket'];
const VERIFIER='v'.repeat(20)+'-._~'+'A1'.repeat(10);
const CHALLENGE=createHash('sha256').update(VERIFIER).digest('base64url');
const NOW=1_800_000_000_000;

let ipCounter=0;
const nextIp=()=>`10.0.${Math.floor(ipCounter/250)}.${(ipCounter++)%250}`;
const post=(path,body,{ip=nextIp(),type='application/json'}={})=>new Request(`https://noyce.dev${path}`,{method:'POST',headers:{'content-type':type,'x-forwarded-for':ip},body:typeof body==='string'?body:JSON.stringify(body)});
const get=(path,ip=nextIp())=>new Request(`https://noyce.dev${path}`,{headers:{'x-forwarded-for':ip}});

function mock(answers=[]){
  const calls=[];
  const fetch=async(url,init={})=>{
    calls.push({url:String(url),init});
    const a=answers[calls.length-1]??{status:200,body:{access_token:'at-1',token_type:'bearer'}};
    if(a.throw)throw a.throw;
    return new Response(a.status===204?null:typeof a.body==='string'?a.body:JSON.stringify(a.body??{}),{status:a.status??200});
  };
  return {calls,fetch};
}
function deps({e=env,m=mock(),now=NOW}={}){const lines=[];return {env:e,fetch:m.fetch,now:()=>now,log:(l)=>lines.push(l),lines,m};}
const read=async(r)=>({status:r.status,headers:r.headers,text:await r.text()});
const asJson=async(r)=>{const x=await read(r);return {...x,body:JSON.parse(x.text)};};

async function begin(p,d=deps(),extra={}){
  return asJson(await broker.handleBegin(post(`/api/oauth/${p}/begin`,{challenge:CHALLENGE,port:47581,...extra}),p,d));
}
const sign=(p,{port=47581,challenge=CHALLENGE,now=NOW}={})=>state.signState(KEY,{p,challenge,port},now).state;

test.beforeEach(()=>broker.resetRateLimit());

// ---------------------------------------------------------------- state

test('state round-trips and carries v, p, challenge, port, nonce and a 10 minute exp',()=>{
  const {state:s,exp}=state.signState(KEY,{p:'github',challenge:CHALLENGE,port:47581},NOW);
  assert.equal(exp,NOW/1000+600);
  const r=state.verifyState(KEY,s,'github',NOW);
  assert.equal(r.ok,true);
  assert.deepEqual({...r.state,nonce:undefined},{v:1,p:'github',challenge:CHALLENGE,port:47581,nonce:undefined,exp});
  assert.match(r.state.nonce,/^[A-Za-z0-9_-]{22}$/);
  assert.notEqual(sign('github'),sign('github'),'nonce makes each state unique');
});

test('a tampered payload or signature, a wrong key or a wrong provider is refused',()=>{
  const s=sign('github');
  const [body,sig]=s.split('.');
  const forged=Buffer.from(JSON.stringify({...JSON.parse(Buffer.from(body,'base64url')),port:8080})).toString('base64url');
  assert.equal(state.verifyState(KEY,`${forged}.${sig}`,'github',NOW).reason,'signature');
  assert.equal(state.verifyState(KEY,`${body}.${sig[0]==='A'?'B':'A'}${sig.slice(1)}`,'github',NOW).reason,'signature');
  assert.equal(state.verifyState('x'.repeat(40),s,'github',NOW).reason,'signature');
  assert.equal(state.verifyState(KEY,s,'gitlab',NOW).reason,'provider');
  for(const bad of [undefined,'',body,`${body}.${sig}.x`,'a b.c','x'.repeat(2000)])assert.equal(state.verifyState(KEY,bad,'github',NOW).reason,'malformed',String(bad).slice(0,20));
});

test('state expires after 10 minutes',()=>{
  const s=sign('linear');
  assert.equal(state.verifyState(KEY,s,'linear',NOW+599_000).ok,true);
  assert.equal(state.verifyState(KEY,s,'linear',NOW+600_000).reason,'expired');
});

test('ports must be whole numbers from 1024 to 65535',()=>{
  for(const p of [1024,47581,65535])assert.equal(state.isValidPort(p),true);
  for(const p of [0,80,1023,65536,47581.5,'47581',null,-1,NaN])assert.equal(state.isValidPort(p),false,String(p));
});

test('the state key must be at least 32 characters',()=>{
  assert.equal(state.stateKey({NOYCE_OAUTH_STATE_KEY:'short'}),null);
  assert.equal(state.stateKey({}),null);
  assert.equal(state.stateKey({NOYCE_OAUTH_STATE_KEY:KEY}),KEY);
});

test('the PKCE verifier must hash to the challenge',()=>{
  assert.equal(state.verifierMatches(VERIFIER,CHALLENGE),true);
  assert.equal(state.verifierMatches(VERIFIER+'x',CHALLENGE),false);
  assert.equal(state.verifierMatches('short',createHash('sha256').update('short').digest('base64url')),false,'RFC 7636 needs 43+ characters');
  assert.equal(state.verifierMatches(undefined,CHALLENGE),false);
});

// ---------------------------------------------------------------- begin

test('begin builds each provider authorize URL with the noyce.dev callback',async()=>{
  const expected={
    github:{origin:'https://github.com/login/oauth/authorize',pkce:true,scope:null,extra:{}},
    gitlab:{origin:'https://gitlab.com/oauth/authorize',pkce:true,scope:'api read_user',extra:{}},
    linear:{origin:'https://linear.app/oauth/authorize',pkce:true,scope:'read,write,issues:create,comments:create',extra:{actor:'user',prompt:'consent'}},
    jira:{origin:'https://auth.atlassian.com/authorize',pkce:false,scope:'read:jira-work write:jira-work read:jira-user offline_access',extra:{audience:'api.atlassian.com',prompt:'consent'}},
    bitbucket:{origin:'https://bitbucket.org/site/oauth2/authorize',pkce:false,scope:null,extra:{}},
  };
  for(const p of ALL){
    const r=await begin(p);
    assert.equal(r.status,200,p);
    assert.equal(r.body.v,1);
    assert.equal(r.body.expires_at,NOW/1000+600);
    const url=new URL(r.body.authorize_url);
    const want=expected[p];
    assert.equal(`${url.origin}${url.pathname}`,want.origin,p);
    const q=Object.fromEntries(url.searchParams);
    assert.equal(q.client_id,`${p}-client`);
    assert.equal(q.redirect_uri,`https://noyce.dev/api/oauth/${p}/callback`);
    assert.equal(q.response_type,'code');
    assert.equal(q.state,r.body.state);
    assert.equal(q.scope??null,want.scope,p);
    for(const [k,v] of Object.entries(want.extra))assert.equal(q[k],v,`${p} ${k}`);
    if(want.pkce){assert.equal(q.code_challenge,CHALLENGE);assert.equal(q.code_challenge_method,'S256');}
    else{assert.equal(q.code_challenge,undefined,p);}
    assert.ok(!r.text.includes(SECRETS[p.toUpperCase()]),'secret never in the answer');
    assert.equal(state.verifyState(KEY,r.body.state,p,NOW).state.port,47581);
  }
});

test('begin honours custom scopes and NOYCE_OAUTH_PUBLIC_ORIGIN',async()=>{
  const r=await begin('gitlab',deps({e:{...env,NOYCE_OAUTH_PUBLIC_ORIGIN:'https://preview.noyce.dev/'}}),{scopes:['read_api']});
  const q=new URL(r.body.authorize_url).searchParams;
  assert.equal(q.get('scope'),'read_api');
  assert.equal(q.get('redirect_uri'),'https://preview.noyce.dev/api/oauth/gitlab/callback');
  const bad=await begin('gitlab',deps(),{scopes:['api&x=1']});
  assert.equal(bad.status,400);
});

test('begin refuses a bad port or challenge, an unknown provider and missing config',async()=>{
  for(const port of [80,70000,'47581',1.5]){
    const r=await begin('github',deps(),{port});
    assert.equal(r.status,400,String(port));
    assert.equal(r.body.error,'invalid_request');
    assert.match(r.body.error_description,/1024 to 65535/);
  }
  assert.equal((await begin('github',deps(),{challenge:'abc'})).body.error,'invalid_request');
  const unknown=await begin('gitea');
  assert.deepEqual([unknown.status,unknown.body.error],[404,'unknown_provider']);
  const noKey=await begin('github',deps({e:{...env,NOYCE_OAUTH_STATE_KEY:''}}));
  assert.deepEqual([noKey.status,noKey.body.error,noKey.body.v],[503,'not_configured',1]);
  const noSecret=await begin('jira',deps({e:{...env,NOYCE_OAUTH_JIRA_CLIENT_SECRET:''}}));
  assert.equal(noSecret.status,503);
  const gitlabPublic=await begin('gitlab',deps({e:{...env,NOYCE_OAUTH_GITLAB_CLIENT_SECRET:''}}));
  assert.equal(gitlabPublic.status,200,'GitLab works as a public PKCE app');
});

// ---------------------------------------------------------------- body limits

test('only application/json bodies up to 8 KiB are accepted, and no CORS headers are sent',async()=>{
  const d=deps();
  const wrongType=await asJson(await broker.handleBegin(post('/api/oauth/github/begin',{challenge:CHALLENGE,port:47581},{type:'text/plain'}),'github',d));
  assert.deepEqual([wrongType.status,wrongType.body.error],[415,'unsupported_media_type']);
  const big=await asJson(await broker.handleToken(post('/api/oauth/github/token',{code:'c',state:'s',verifier:'x'.repeat(9000)}),'github',d));
  assert.deepEqual([big.status,big.body.error],[413,'body_too_large']);
  const notJson=await asJson(await broker.handleToken(post('/api/oauth/github/token','{nope'),'github',d));
  assert.deepEqual([notJson.status,notJson.body.error],[400,'invalid_request']);
  const arr=await asJson(await broker.handleToken(post('/api/oauth/github/token','[1]'),'github',d));
  assert.equal(arr.status,400);
  const ok=await begin('github');
  for(const r of [wrongType,big,ok])for(const h of r.headers.keys())assert.ok(!h.startsWith('access-control-'),h);
  assert.equal(ok.headers.get('cache-control'),'no-store');
  assert.equal(d.m.calls.length,0);
});

test('the per-IP rate limit answers 429 with Retry-After',async()=>{
  const d=deps();
  let last;
  for(let i=0;i<=broker.RATE_LIMIT;i++)last=await broker.handleBegin(post('/api/oauth/github/begin',{challenge:CHALLENGE,port:47581},{ip:'9.9.9.9'}),'github',d);
  const r=await asJson(last);
  assert.equal(r.status,429);
  assert.equal(r.body.error,'rate_limited');
  assert.ok(Number(r.headers.get('retry-after'))>0);
});

// ---------------------------------------------------------------- callback

test('callback redirects only to 127.0.0.1 on the signed port with code and state',async()=>{
  const s=sign('linear',{port:47582});
  const d=deps();
  const r=await broker.handleCallback(get(`/api/oauth/linear/callback?code=abc%20123&state=${s}`),'linear',d);
  assert.equal(r.status,302);
  const to=new URL(r.headers.get('location'));
  assert.equal(`${to.origin}${to.pathname}`,'http://127.0.0.1:47582/oauth/linear/finish');
  assert.equal(to.searchParams.get('code'),'abc 123');
  assert.equal(to.searchParams.get('state'),s);
  assert.equal(r.headers.get('cache-control'),'no-store');
  assert.equal(d.m.calls.length,0);
  assert.deepEqual(d.lines,['oauth linear callback 302']);
});

test('callback passes on a provider error and its description',async()=>{
  const s=sign('github');
  const r=await broker.handleCallback(get(`/api/oauth/github/callback?error=access_denied&error_description=The+user+said+no&state=${s}`),'github',deps());
  assert.equal(r.status,302);
  const to=new URL(r.headers.get('location'));
  assert.equal(to.host,'127.0.0.1:47581');
  assert.equal(to.searchParams.get('error'),'access_denied');
  assert.equal(to.searchParams.get('error_description'),'The user said no');
  assert.equal(to.searchParams.get('code'),null);
});

test('callback shows a page and never redirects when the state is bad, expired or for another provider',async()=>{
  const cases=[
    ['github','?code=c&state=forged.sig',/not valid/],
    ['github',`?code=c&state=${sign('gitlab')}`,/not valid/],
    ['github','?code=c',/not valid/],
    ['github',`?code=c&state=${sign('github',{now:NOW-601_000})}`,/longer than 10 minutes/],
    ['github',`?state=${sign('github')}`,/did not send a sign-in code/],
    ['gitea','?code=c',/not for a provider/],
  ];
  for(const [p,qs,msg] of cases){
    const r=await read(await broker.handleCallback(get(`/api/oauth/${p}/callback${qs}`),p,deps()));
    assert.ok(r.status>=400,qs);
    assert.equal(r.headers.get('location'),null,qs);
    assert.match(r.headers.get('content-type'),/text\/html/);
    assert.match(r.text,msg,qs);
    assert.ok(!r.text.includes('<script'),'no script on the page');
  }
});

test('the error page escapes HTML',async()=>{
  const r=await read(broker.errorPage('<b>x</b>','a "quote" & <tag>'));
  assert.ok(!r.text.includes('<b>x</b>'));
  assert.match(r.text,/&#60;tag&#62;/);
});

// ---------------------------------------------------------------- token

async function token(p,{m=mock(),e=env,body}={}){
  const d=deps({e,m});
  const r=await asJson(await broker.handleToken(post(`/api/oauth/${p}/token`,body??{code:'the-code',state:sign(p),verifier:VERIFIER}),p,d));
  return {...r,calls:m.calls,lines:d.lines};
}
const form=(init)=>Object.fromEntries(new URLSearchParams(init.body));

test('GitHub token exchange: form body with secret and code_verifier, Accept JSON',async()=>{
  const r=await token('github',{m:mock([{body:{access_token:'ghu_1',refresh_token:'ghr_1',expires_in:28800,refresh_token_expires_in:15811200,scope:'',token_type:'bearer'}}])});
  assert.equal(r.status,200);
  assert.deepEqual(r.body,{v:1,access_token:'ghu_1',refresh_token:'ghr_1',expires_in:28800,refresh_expires_in:15811200,token_type:'bearer'});
  const {url,init}=r.calls[0];
  assert.equal(url,'https://github.com/login/oauth/access_token');
  assert.equal(init.method,'POST');
  assert.equal(init.headers.Accept,'application/json');
  assert.equal(init.headers['Content-Type'],'application/x-www-form-urlencoded');
  assert.ok(init.signal,'upstream calls carry a timeout signal');
  assert.deepEqual(form(init),{grant_type:'authorization_code',code:'the-code',redirect_uri:'https://noyce.dev/api/oauth/github/callback',code_verifier:VERIFIER,client_id:'github-client',client_secret:SECRETS.GITHUB});
});

test('GitLab token exchange sends the secret only when one is set',async()=>{
  const withSecret=await token('gitlab',{m:mock([{body:{access_token:'glpat',refresh_token:'glr',expires_in:7200,scope:'api read_user',token_type:'Bearer',created_at:1}}])});
  assert.deepEqual(withSecret.body,{v:1,access_token:'glpat',refresh_token:'glr',expires_in:7200,scope:'api read_user',token_type:'bearer'});
  assert.equal(withSecret.calls[0].url,'https://gitlab.com/oauth/token');
  assert.equal(form(withSecret.calls[0].init).client_secret,SECRETS.GITLAB);
  assert.equal(form(withSecret.calls[0].init).code_verifier,VERIFIER);
  const without=await token('gitlab',{e:{...env,NOYCE_OAUTH_GITLAB_CLIENT_SECRET:''}});
  assert.equal(without.status,200);
  assert.equal('client_secret' in form(without.calls[0].init),false);
});

test('Linear token exchange: form body with PKCE',async()=>{
  const r=await token('linear');
  assert.equal(r.calls[0].url,'https://api.linear.app/oauth/token');
  const f=form(r.calls[0].init);
  assert.equal(f.code_verifier,VERIFIER);
  assert.equal(f.grant_type,'authorization_code');
  assert.equal(f.client_id,'linear-client');
});

test('Jira token exchange: JSON body, no verifier, then accessible_resources with the new token',async()=>{
  const m=mock([
    {body:{access_token:'jat',refresh_token:'jrt',expires_in:3600,scope:'read:jira-work offline_access',token_type:'Bearer'}},
    {body:[{id:'cloud-1',url:'https://acme.atlassian.net',name:'acme',scopes:['read:jira-work'],avatarUrl:'https://a/b.png',extra:'dropped'}]},
  ]);
  const r=await token('jira',{m});
  assert.equal(r.status,200);
  assert.deepEqual(r.body.accessible_resources,[{id:'cloud-1',url:'https://acme.atlassian.net',name:'acme',scopes:['read:jira-work'],avatarUrl:'https://a/b.png'}]);
  const [tok,res]=r.calls;
  assert.equal(tok.url,'https://auth.atlassian.com/oauth/token');
  assert.equal(tok.init.headers['Content-Type'],'application/json');
  assert.deepEqual(JSON.parse(tok.init.body),{grant_type:'authorization_code',code:'the-code',redirect_uri:'https://noyce.dev/api/oauth/jira/callback',client_id:'jira-client',client_secret:SECRETS.JIRA});
  assert.equal(res.url,'https://api.atlassian.com/oauth/token/accessible-resources');
  assert.equal(res.init.headers.Authorization,'Bearer jat');
  const failed=await token('jira',{m:mock([{body:{access_token:'jat'}},{status:500,body:{}}])});
  assert.equal(failed.status,200,'the token still comes back when the site lookup fails');
  assert.equal('accessible_resources' in failed.body,false);
});

test('Bitbucket token exchange: basic auth and a form body without the secret in it',async()=>{
  const r=await token('bitbucket',{m:mock([{body:{access_token:'bat',refresh_token:'brt',expires_in:7200,scopes:'repository pullrequest',token_type:'bearer',state:'x'}}])});
  assert.deepEqual(r.body,{v:1,access_token:'bat',refresh_token:'brt',expires_in:7200,scope:'repository pullrequest',token_type:'bearer'});
  const {url,init}=r.calls[0];
  assert.equal(url,'https://bitbucket.org/site/oauth2/access_token');
  assert.equal(init.headers.Authorization,`Basic ${Buffer.from(`bitbucket-client:${SECRETS.BITBUCKET}`).toString('base64')}`);
  assert.deepEqual(form(init),{grant_type:'authorization_code',code:'the-code',redirect_uri:'https://noyce.dev/api/oauth/bitbucket/callback'});
});

test('token checks the state, the provider and the verifier before calling the provider',async()=>{
  const cases=[
    [{code:'c',state:sign('github'),verifier:VERIFIER+'x'},'invalid_verifier'],
    [{code:'c',state:sign('gitlab'),verifier:VERIFIER},'invalid_state'],
    [{code:'c',state:sign('github',{now:NOW-601_000}),verifier:VERIFIER},'state_expired'],
    [{code:'c',state:'nope',verifier:VERIFIER},'invalid_state'],
    [{state:sign('github'),verifier:VERIFIER},'invalid_request'],
  ];
  for(const [body,code] of cases){
    const r=await token('github',{body});
    assert.equal(r.status,400,code);
    assert.equal(r.body.error,code);
    assert.equal(r.body.v,1);
    assert.equal(r.calls.length,0,code);
  }
});

test('provider errors map to the broker shape; invalid_grant is 400',async()=>{
  const cases=[
    [{status:200,body:{error:'bad_verification_code',error_description:'The code passed is incorrect or expired.'}},400,'invalid_grant'],
    [{status:400,body:{error:'invalid_grant',error_description:'expired'}},400,'invalid_grant'],
    [{status:401,body:{error:'invalid_client'}},502,'invalid_client'],
    [{status:200,body:{error:'incorrect_client_credentials'}},502,'invalid_client'],
    [{status:400,body:{error:'invalid_scope'}},400,'invalid_scope'],
    [{status:429,body:{}},503,'upstream_rate_limited'],
    [{status:500,body:'<html>oops</html>'},502,'upstream_error'],
    [{status:200,body:{token_type:'bearer'}},502,'upstream_error'],
    [{throw:Object.assign(new Error('t'),{name:'TimeoutError'})},504,'upstream_timeout'],
    [{throw:new TypeError('fetch failed')},502,'upstream_unreachable'],
  ];
  for(const [answer,status,code] of cases){
    const r=await token('github',{m:mock([answer])});
    assert.equal(r.status,status,code);
    assert.equal(r.body.error,code);
    assert.equal(typeof r.body.error_description,'string');
    assert.ok(!r.text.includes(SECRETS.GITHUB));
  }
  const grant=await token('gitlab',{m:mock([{status:400,body:{error:'invalid_grant'}}])});
  assert.match(grant.body.error_description,/invalid_grant/);
});

test('nothing sensitive is logged and secrets never reach a response',async()=>{
  for(const p of ALL){
    const r=await token(p,{m:mock([{body:{access_token:'SECRET-AT',refresh_token:'SECRET-RT'}},{body:[]}])});
    assert.equal(r.status,200);
    const logged=r.lines.join('\n');
    for(const s of ['the-code',VERIFIER,'SECRET-AT','SECRET-RT',SECRETS[p.toUpperCase()],KEY])assert.ok(!logged.includes(s),`${p} log leaks`);
    assert.ok(!r.text.includes(SECRETS[p.toUpperCase()]));
    assert.deepEqual(r.lines,[`oauth ${p} token 200`]);
  }
});

// ---------------------------------------------------------------- refresh and revoke

async function call(fn,p,path,body,m=mock(),e=env){
  const d=deps({e,m});
  const r=await asJson(await broker[fn](post(`/api/oauth/${p}/${path}`,body),p,d));
  return {...r,calls:m.calls};
}

test('refresh sends grant_type=refresh_token in each provider style',async()=>{
  const gh=await call('handleRefresh','github','refresh',{refresh_token:'ghr_old'},mock([{body:{access_token:'new',refresh_token:'ghr_new',expires_in:28800}}]));
  assert.deepEqual(gh.body,{v:1,access_token:'new',refresh_token:'ghr_new',expires_in:28800,token_type:'bearer'});
  assert.deepEqual(form(gh.calls[0].init),{grant_type:'refresh_token',refresh_token:'ghr_old',client_id:'github-client',client_secret:SECRETS.GITHUB});
  const bb=await call('handleRefresh','bitbucket','refresh',{refresh_token:'r'});
  assert.match(bb.calls[0].init.headers.Authorization,/^Basic /);
  assert.deepEqual(form(bb.calls[0].init),{grant_type:'refresh_token',refresh_token:'r'});
  const jira=await call('handleRefresh','jira','refresh',{refresh_token:'r'});
  assert.deepEqual(JSON.parse(jira.calls[0].init.body),{grant_type:'refresh_token',refresh_token:'r',client_id:'jira-client',client_secret:SECRETS.JIRA});
  const gl=await call('handleRefresh','gitlab','refresh',{refresh_token:'r'});
  assert.equal(form(gl.calls[0].init).redirect_uri,'https://noyce.dev/api/oauth/gitlab/callback');
  const dead=await call('handleRefresh','linear','refresh',{refresh_token:'r'},mock([{status:400,body:{error:'invalid_grant'}}]));
  assert.deepEqual([dead.status,dead.body.error],[400,'invalid_grant']);
  const missing=await call('handleRefresh','linear','refresh',{});
  assert.deepEqual([missing.status,missing.body.error],[400,'invalid_request']);
});

test('GitHub revoke is DELETE with basic auth and JSON {access_token}',async()=>{
  const r=await call('handleRevoke','github','revoke',{token:'ghu_x'},mock([{status:204,body:''}]));
  assert.deepEqual([r.status,r.body],[200,{v:1,revoked:true}]);
  const {url,init}=r.calls[0];
  assert.equal(url,'https://api.github.com/applications/github-client/token');
  assert.equal(init.method,'DELETE');
  assert.equal(init.headers.Authorization,`Basic ${Buffer.from(`github-client:${SECRETS.GITHUB}`).toString('base64')}`);
  assert.deepEqual(JSON.parse(init.body),{access_token:'ghu_x'});
  assert.ok(!r.text.includes(SECRETS.GITHUB));
});

test('GitLab and Linear revoke post the token; Jira and Bitbucket have no revoke endpoint',async()=>{
  const gl=await call('handleRevoke','gitlab','revoke',{token:'t'});
  assert.equal(gl.calls[0].url,'https://gitlab.com/oauth/revoke');
  assert.deepEqual(form(gl.calls[0].init),{token:'t',client_id:'gitlab-client',client_secret:SECRETS.GITLAB});
  const lin=await call('handleRevoke','linear','revoke',{token:'t'});
  assert.equal(lin.calls[0].url,'https://api.linear.app/oauth/revoke');
  for(const p of ['jira','bitbucket']){
    const r=await call('handleRevoke',p,'revoke',{token:'t'});
    assert.deepEqual([r.status,r.body.error],[501,'revoke_not_supported']);
    assert.equal(r.calls.length,0);
  }
});

// ---------------------------------------------------------------- config

test('config reports which providers are set up and never echoes values',async()=>{
  const all=await asJson(broker.handleConfig({env}));
  assert.deepEqual(all.body,{v:1,providers:{github:true,gitlab:true,linear:true,jira:true,bitbucket:true}});
  for(const v of [...Object.values(SECRETS),KEY,'github-client'])assert.ok(!all.text.includes(v));
  const partial=await asJson(broker.handleConfig({env:{
    NOYCE_OAUTH_STATE_KEY:KEY,
    NOYCE_OAUTH_GITHUB_CLIENT_ID:'id',
    NOYCE_OAUTH_GITLAB_CLIENT_ID:'id',
    NOYCE_OAUTH_LINEAR_CLIENT_ID:'id',
    NOYCE_OAUTH_JIRA_CLIENT_ID:'id',
    NOYCE_OAUTH_BITBUCKET_CLIENT_SECRET:'s',
  }}));
  assert.deepEqual(partial.body.providers,{github:false,gitlab:true,linear:true,jira:false,bitbucket:false});
  const noKey=await asJson(broker.handleConfig({env:{...env,NOYCE_OAUTH_STATE_KEY:''}}));
  assert.ok(Object.values(noKey.body.providers).every((v)=>v===false));
});

test('provider table matches the documented endpoints',()=>{
  assert.deepEqual(Object.keys(providers.PROVIDERS),ALL);
  assert.equal(providers.PROVIDERS.github.revokeUrl,'https://api.github.com/applications/{client_id}/token');
  assert.equal(providers.PROVIDERS.gitlab.revokeUrl,'https://gitlab.com/oauth/revoke');
  assert.equal(providers.PROVIDERS.linear.revokeUrl,'https://api.linear.app/oauth/revoke');
  assert.deepEqual(ALL.filter((p)=>providers.PROVIDERS[p].pkce),['github','gitlab','linear']);
  assert.deepEqual(ALL.filter((p)=>providers.PROVIDERS[p].secretRequired),['github','jira','bitbucket']);
});
