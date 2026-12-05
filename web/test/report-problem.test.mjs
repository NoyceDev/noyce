// Report a problem in the app: what the form checks, what it sends, and what it says afterwards.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import vm from 'node:vm';
const require=createRequire(import.meta.url),ts=require('typescript');
const compile=(path)=>ts.transpileModule(readFileSync(new URL(path,import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
const context={exports:{},DOMException,encodeURIComponent,Error,TypeError,Number,String};
vm.runInNewContext(compile('../app-ui/ui/report-problem.ts'),context);
const r=context.exports;
const diag={logs:'LOG TEXT',device_details:'DEVICE TEXT',version:'2.0.0',log_files:1};
const draft=(o={})=>({...r.emptyDraft(),description:'It crashed',...o});

test('a new draft is a bug report with both opt-ins off',()=>{
  const d=r.emptyDraft();
  assert.deepEqual({...d},{kind:'bug',description:'',email:'',includeLogs:false,includeDevice:false});
  assert.deepEqual(Array.from(r.REPORT_KINDS,(k)=>k[1]),['Bug','Problem','Feedback']);
});

test('a description is required and capped at 10,000 characters',()=>{
  assert.match(r.draftProblems(draft({description:'  '})).description,/Describe what happened/);
  assert.equal(r.draftProblems(draft()).description,undefined);
  assert.match(r.draftProblems(draft({description:'x'.repeat(10001)})).description,/limit is 10,000/);
  assert.equal(r.draftProblems(draft({description:'x'.repeat(10000)})).description,undefined);
});

test('the reply email is optional but must look like an address when given',()=>{
  assert.equal(r.draftProblems(draft({email:''})).email,undefined);
  assert.equal(r.draftProblems(draft({email:'me@example.org'})).email,undefined);
  assert.match(r.draftProblems(draft({email:'me@'})).email,/does not look right/);
  assert.equal(r.isEmail('a b@c.de'),false);
});

test('with no box ticked only the description and kind are sent',()=>{
  const body=r.buildRequest(draft(),diag);
  assert.deepEqual({...body},{kind:'bug',description:'It crashed'});
  assert.equal('logs' in body,false);
  assert.equal('device_details' in body,false);
});

test('ticked boxes send exactly the previewed text, each on its own',()=>{
  const logs=r.buildRequest(draft({includeLogs:true,email:' me@example.org '}),diag);
  assert.deepEqual({...logs},{kind:'bug',description:'It crashed',email:'me@example.org',logs:'LOG TEXT'});
  const device=r.buildRequest(draft({includeDevice:true,kind:'feedback'}),diag);
  assert.deepEqual({...device},{kind:'feedback',description:'It crashed',device_details:'DEVICE TEXT'});
  const both=r.buildRequest(draft({includeLogs:true,includeDevice:true}),diag);
  assert.equal(both.logs,'LOG TEXT');assert.equal(both.device_details,'DEVICE TEXT');
});

test('a ticked box without loaded text blocks sending instead of sending nothing silently',()=>{
  assert.equal(r.missingDiagnostics(draft({includeLogs:true}),null),true);
  assert.equal(r.missingDiagnostics(draft({includeDevice:true}),diag),false);
  assert.equal(r.missingDiagnostics(draft(),null),false);
  assert.deepEqual({...r.buildRequest(draft({includeLogs:true}),null)},{kind:'bug',description:'It crashed'});
});

test('the diagnostics request carries the reply email only when it is valid',()=>{
  assert.equal(r.diagnosticsPath(''),'support/diagnostics');
  assert.equal(r.diagnosticsPath('nope'),'support/diagnostics');
  assert.equal(r.diagnosticsPath('me+x@example.org'),'support/diagnostics?reply_email=me%2Bx%40example.org');
});

test('failures say what happened and how to recover, and that the text is kept',()=>{
  const offline=r.failureMessage(new Error("Couldn't reach noyce.dev. Check your connection and send again; your text is kept."));
  assert.equal(offline,"Couldn't reach noyce.dev. Check your connection and send again; your text is kept.");
  assert.match(r.failureMessage(new TypeError('Failed to fetch')),/did not answer\. Restart Noyce and send again; your text is kept\.$/);
  assert.match(r.failureMessage(new DOMException('t','TimeoutError')),/Check your connection and send again; your text is kept\.$/);
  assert.match(r.failureMessage(new Error('Noyce on this computer hit an error (500).')),/Send again in a moment; your text is kept\.$/);
  assert.match(r.diagnosticsFailureMessage(new Error('disk busy.'),'logs'),/Couldn't read the logs on this computer \(disk busy\)\. Try again, or untick it/);
});

test('success says it was sent and where replies go, without overclaiming',()=>{
  assert.match(r.successMessage('me@example.org',true).detail,/Replies go to me@example\.org, and we sent you a copy there\./);
  assert.match(r.successMessage('me@example.org',false).detail,/confirmation copy .* did not go out/);
  assert.match(r.successMessage('  ',false).detail,/can't reply.*support@noyce\.dev/);
  assert.equal(r.successMessage('','').title,'Report sent');
});

test('the draft is kept until it is cleared',()=>{
  assert.equal(r.loadSavedDraft(),null);
  r.saveDraft(draft({description:'keep me'}));
  assert.equal(r.loadSavedDraft().description,'keep me');
  r.saveDraft(null);
  assert.equal(r.loadSavedDraft(),null);
});

test('no UI text in the report screen uses an em dash or promises something later',()=>{
  for(const file of ['../app-ui/screens/ReportProblem.tsx','../app-ui/ui/report-problem.ts']){
    const source=readFileSync(new URL(file,import.meta.url),'utf8');
    assert.equal(/—/.test(source),false,file);
    assert.equal(/coming soon/i.test(source),false,file);
  }
});
