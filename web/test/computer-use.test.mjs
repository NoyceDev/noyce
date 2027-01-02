// Computer use: the words for a permission, and one row per app.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import vm from 'node:vm';
const require=createRequire(import.meta.url), ts=require('typescript');
const code=ts.transpileModule(readFileSync(new URL('../app-ui/ui/computer-use.ts',import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
const module={exports:{}};
vm.runInNewContext(code,{module,exports:module.exports,Date,Map});
const {grantText,grantsByApp,appNameHint,unavailableText}=module.exports;
const grant=(over)=>({app:'notepad.exe',grantee:'agents',level:'view',scope:{kind:'always'},granted_at:'2027-01-01T10:00:00Z',...over});

test('a permission says what, who and how long',()=>{
  assert.equal(grantText(grant({})),'Look · Agents · Always');
  assert.equal(grantText(grant({level:'click',grantee:'jake',scope:{kind:'once'}})),'Look and click · Jake · Once');
  const until=new Date(2027,0,1,14,32).toISOString();
  // The person's own clock format, whatever this machine's is.
  const clock=new Date(until).toLocaleTimeString([],{hour:'numeric',minute:'2-digit'});
  assert.equal(grantText(grant({level:'full',scope:{kind:'minutes',expires_at:until}})),`Look, click and type · Agents · Until ${clock}`);
});

test('the app name example follows the computer',()=>{
  assert.equal(appNameHint('windows'),'outlook.exe');
  assert.equal(appNameHint('macos'),'com.apple.mail');
  assert.equal(appNameHint('linux'),'thunderbird');
  assert.equal(appNameHint(undefined),'outlook.exe, com.apple.mail or thunderbird');
});

test('an unavailable computer says why when it can',()=>{
  assert.equal(unavailableText('no display was found'),'Not available here: no display was found');
  assert.equal(unavailableText(null),'Not available on this computer.');
  assert.equal(unavailableText(undefined),'Not available on this computer.');
});

test('an app with two permissions has one row',()=>{
  const rows=grantsByApp([grant({}),grant({app:'calc.exe'}),grant({grantee:'jake'})]);
  assert.equal(rows.map(([app,list])=>`${app} ${list.length}`).join(),'notepad.exe 2,calc.exe 1');
});
