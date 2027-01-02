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
const {grantText,grantsByApp,appNameHint,unavailableText,ASK_LESS}=module.exports;
const page=readFileSync(new URL('../app-ui/screens/ComputerUseSettings.tsx',import.meta.url),'utf8');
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

test('the two settings that ask less say what is given up, and the button names the action',()=>{
  const [every,steps]=ASK_LESS;
  assert.equal(ASK_LESS.length,2);
  assert.deepEqual([every.key,every.set,every.title,every.action],['allow_all','desktop_allow_all_set','Use every app without asking','Use every app without asking']);
  assert.match(every.gives,/any app/);
  assert.match(every.gives,/terminals, where an agent can run any command/);
  assert.match(every.stays,/Password managers, banking apps and apps you marked look-only stay look-only/);
  assert.match(every.stays,/Jake is not covered/);
  assert.deepEqual([steps.key,steps.set,steps.title,steps.action],['skip_step_questions','desktop_step_questions_set','Do not ask before steps that cannot be undone','Stop asking']);
  assert.match(steps.gives,/send, delete and pay without a question/);
  assert.match(steps.gives,/Nothing can take these steps back/);
  for(const it of ASK_LESS){
    assert.ok(it.ask.endsWith('?'),it.ask);
    // Plain words, and never a picture character.
    assert.doesNotMatch(`${it.title}${it.desc}${it.ask}${it.gives}${it.stays}${it.action}`,/[^\x20-\x7e]/);
  }
});

test('asking less is turned on through the warning only, and off at once',()=>{
  // On opens the warning; only its button sends "on".
  assert.match(page,/onChange=\{\(next\) => \(next \? setAsking\(it\) : turnOff\(\)\)\}/);
  assert.equal(page.match(/on: true \}, 'turn it on'/g)?.length,1);
  assert.match(page,/<Confirm title=\{asking\.ask\} body=\{asking\.gives\} action=\{asking\.action\} /);
  assert.match(page,/onConfirm=\{\(\) => send\(\{ type: asking\.set, on: true \}/);
  assert.match(page,/const turnOff = \(\) => send\(\{ type: it\.set, on: false \}/);
  // A phone shows words and Turn off, never a switch that could ask for "on".
  assert.match(page,/\{phone \? <>\s*<span className="status">\{isOn \? 'On' : 'Off'\}<\/span>\s*\{isOn && <button[^>]*onClick=\{\(\) => \{ void turnOff\(\); \}\}>Turn off<\/button>\}/);
  assert.match(page,/\{phone && !isOn && <span className="desc-line">Turn it on in Noyce on the computer\.<\/span>\}/);
  assert.match(page,/access\.allow_all && <p className="set-card-note desktop-all-note" role="note">/);
  assert.match(page,/While the agent is thinking between steps, press Ctrl\+Alt\+Esc \(Control\+Option\+Esc on a Mac\) or Stop\./);
});

test('what the computer says about its own limits is shown in its words',()=>{
  // A permission the system still wants does not turn the switch off: turning it on asks for it.
  assert.match(page,/\{access\.available && access\.permission_needed && <span className="desc-line status warn">\{access\.permission_needed\}<\/span>\}/);
  // When the keyboard and mouse are not held back there (a Mac with a password field in use).
  assert.match(page,/\$\{access\.hold_limit \? ` \$\{access\.hold_limit\}` : ''\}/);
});
