import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtemp, mkdir, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { createServer } from 'node:net';
import { request } from 'node:http';

function httpCall(url, method, headers, body) {
  return new Promise((resolve,reject)=>{
    const req=request(url,{method,headers},response=>{
      let text=''; response.on('data',chunk=>{text+=chunk;});
      response.on('end',()=>resolve({status:response.statusCode,text})); response.on('error',reject);
    });
    req.setTimeout(10000,()=>req.destroy(Error('Local API timeout'))); req.on('error',reject); req.end(body);
  });
}

const binary = path.resolve(process.env.NOYCE_BINARY || 'target/release/noyce.exe');
const home = await mkdtemp(path.join(tmpdir(), 'noyce-ide-check-'));
// No update check and no price list download: this run asks the website for nothing.
const env = {...process.env, NOYCE_AUTO_UPDATE:'0', NOYCE_HOME:home, HOME:home, USERPROFILE:home, CLAUDE_CONFIG_DIR:path.join(home,'claude'), CODEX_HOME:path.join(home,'codex'), GEMINI_HOME:path.join(home,'gemini')};
await mkdir(env.CLAUDE_CONFIG_DIR); await mkdir(env.CODEX_HOME); await mkdir(env.GEMINI_HOME);
if (process.env.NOYCE_TEST_NPM_SHIM === '1') {
  const prefix=path.join(home,'npm'); const pkg=path.join(prefix,'node_modules','@openai','codex');
  await mkdir(pkg,{recursive:true});
  await writeFile(path.join(prefix,'codex.cmd'),'@echo off\r\n');
  await writeFile(path.join(pkg,'package.json'),JSON.stringify({bin:{codex:'cli.js'}}));
  await writeFile(path.join(pkg,'cli.js'),'let input=""; if(process.stdin.isTTY) process.stdin.setRawMode(true); process.stdin.on("data", data => { input+=data.toString(); if(/[\\r\\n]/.test(input)) { console.log("RECEIVED " + input.trim()); input=""; } }); console.log("NOYCE_NPM_READY");');
  const pathKey=Object.keys(env).find(key=>key.toLowerCase()==='path') || 'PATH';
  env[pathKey]=prefix+path.delimiter+env[pathKey];
}
const reservation=createServer();
await new Promise(resolve=>reservation.listen(0,'127.0.0.1',resolve));
const port=reservation.address().port;
await new Promise(resolve=>reservation.close(resolve));
const daemon = spawn(binary, ['daemon','--port',String(port)], {env, windowsHide:true, stdio:['ignore','pipe','pipe']});
let daemonLog='';
daemon.stdout.on('data',data=>{daemonLog+=data;}); daemon.stderr.on('data',data=>{daemonLog+=data;});
let hosted;
let socket;
try {
  let info;
  for (let attempt=0; attempt<100; attempt++) {
    try { info=JSON.parse(await readFile(path.join(home,'daemon.json'),'utf8')); break; } catch { await new Promise(resolve=>setTimeout(resolve,100)); }
  }
  assert.ok(info?.port, `daemon publishes its actual loopback port: ${daemonLog}`);
  const base=`http://127.0.0.1:${info.port}`;
  const headers={Authorization:`Bearer ${info.token}`, 'Content-Type':'application/json'};
  let healthy=false;
  for(let attempt=0;attempt<100 && !healthy;attempt++) {
    try { healthy=(await httpCall(base+'/health','GET',headers)).status===200; } catch {}
    if(!healthy) await new Promise(resolve=>setTimeout(resolve,50));
  }
  assert.ok(healthy,'daemon accepts authenticated requests before launching a session');
  async function api(route, body) {
    const response=await httpCall(base+route,body?'POST':'GET',headers,body?JSON.stringify(body):undefined);
    assert.equal(response.status,200,route); return JSON.parse(response.text);
  }
  const agent=process.env.NOYCE_TEST_NPM_SHIM === '1' ? 'codex' : 'terminal';
  hosted=await api('/api/v1/sessions/launch',{agent,repo_path:home});
  assert.equal(hosted.agent,agent);
  socket=new WebSocket(`${base.replace('http:','ws:')}/api/v1/sessions/${hosted.session_id}/pty?token=${encodeURIComponent(info.token)}`);
  socket.binaryType='arraybuffer';
  let output=''; socket.onmessage=event=>{output+=new TextDecoder().decode(event.data);};
  await new Promise((resolve,reject)=>{socket.onopen=resolve; socket.onerror=reject; setTimeout(()=>reject(Error('PTY proxy timeout')),10000).unref();});
  if(agent==='codex') for(let attempt=0;attempt<100 && !output.includes('NOYCE_NPM_READY');attempt++) await new Promise(resolve=>setTimeout(resolve,100));
  const shellCommand=agent==='codex' ? 'NOYCE_IDE_SMOKE' : process.platform==='win32' ? 'Write-Output ("NOYCE_" + "IDE_SMOKE")' : 'printf NOYCE_\'IDE_SMOKE\\n\'';
  await api(`/api/v1/sessions/${hosted.session_id}/prompt`,{text:shellCommand});
  const expected=agent==='codex' ? 'RECEIVED NOYCE_IDE_SMOKE' : 'NOYCE_IDE_SMOKE';
  for(let attempt=0; attempt<100 && !output.includes(expected); attempt++) await new Promise(resolve=>setTimeout(resolve,100));
  assert.ok(output.includes(expected), `child executes the submitted prompt and streams binary output: ${output}`);
  const installed=await api('/api/v1/agents/installed');
  assert.equal(installed.agents.find(agent=>agent.id==='terminal').installed,true);
  socket.close();
  daemon.kill();
  await new Promise(resolve=>setTimeout(resolve,300));
  const health=await httpCall(`http://127.0.0.1:${hosted.port}/health`,'GET',{Authorization:`Bearer ${hosted.token}`});
  assert.equal(health.status,200,'PTY owner survives daemon shutdown');
  if(agent==='codex') assert.match(output,/NOYCE_NPM_READY/, 'npm entry point launches through Node');
  console.log(`PASS: fresh binary launches ${agent}, submits input, streams output and preserves the PTY after daemon shutdown`);
} finally {
  socket?.close(); daemon.kill();
  if(hosted) await httpCall(`http://127.0.0.1:${hosted.port}/stop`,'POST',{Authorization:`Bearer ${hosted.token}`}).catch(()=>{});
}
