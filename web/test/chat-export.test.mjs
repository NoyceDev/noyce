// Export chat (manual handoff): the request, the reply, the file name and the words shown after.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import vm from 'node:vm';
const require=createRequire(import.meta.url), ts=require('typescript');
const source=ts.transpileModule(readFileSync(new URL('../app-ui/ui/chat-export.ts',import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
const module={exports:{}};
vm.runInNewContext(source,{module,exports:module.exports,Number,Error,Date});
const {exportRequest,parseExport,exportFileName,exportToast,exportError,exportLabel}=module.exports;

const REPLY={type:'chat_export',session_id:'c1',markdown:'# Fix flaky cart test\n',file_name:'fix-flaky-cart-test-2026-12-04.md',title:'Fix flaky cart test',messages:214,tool_steps:80,omitted:0,truncated:false,brief_only:false};

test('asks the desktop for the whole chat, or only the brief',()=>{
  assert.deepEqual({...exportRequest('c1','copy')},{type:'export_chat',session_id:'c1',brief:false});
  assert.deepEqual({...exportRequest('c1','save')},{type:'export_chat',session_id:'c1',brief:false});
  assert.deepEqual({...exportRequest('c1','brief')},{type:'export_chat',session_id:'c1',brief:true});
});

test('reads the reply and refuses one without a file',()=>{
  const data=parseExport(REPLY);
  assert.equal(data.messages,214);
  assert.equal(data.toolSteps,80);
  assert.equal(data.fileName,'fix-flaky-cart-test-2026-12-04.md');
  assert.throws(()=>parseExport({type:'chat_export'}),/empty export/);
  const named=parseExport({markdown:'x',messages:-3},'My chat!');
  assert.equal(named.messages,0);
  assert.match(named.fileName,/^my-chat-\d{4}-\d{2}-\d{2}\.md$/);
});

test('file names are safe slugs with the date',()=>{
  const day=new Date('2026-12-04T10:00:00Z');
  assert.equal(exportFileName('Build the checkout flow',day),'build-the-checkout-flow-2026-12-04.md');
  assert.equal(exportFileName('  ../\\:*?  ',day),'noyce-chat-2026-12-04.md');
  assert.ok(exportFileName('a'.repeat(200),day).length<=60+14);
});

test('the toast says how much was exported, and when the start was left out',()=>{
  const data=parseExport(REPLY);
  assert.equal(exportToast('copy',data),'Copied the whole chat: 214 messages and 80 tool steps.');
  assert.equal(exportToast('save',data),'Saved fix-flaky-cart-test-2026-12-04.md to your downloads: 214 messages and 80 tool steps.');
  assert.equal(exportToast('save',data,'shared'),'Shared fix-flaky-cart-test-2026-12-04.md.');
  assert.match(exportToast('brief',data),/^Copied the handoff brief\./);
  assert.equal(exportToast('copy',{...data,messages:1,toolSteps:0}),'Copied the whole chat: 1 message.');
  assert.equal(exportToast('copy',{...data,messages:0,toolSteps:0}),'Copied the chat. It has no messages yet.');
  assert.match(exportToast('copy',{...data,truncated:true}),/too long to export whole/);
  for(const text of [exportToast('copy',data),exportToast('brief',data),exportLabel('copy',null),exportLabel('save','save')]) assert.ok(!text.includes('—'),text);
});

test('errors explain what happened and what to do',()=>{
  assert.match(exportError(new Error('Unsupported remote command')),/Update Noyce on your computer/);
  assert.match(exportError(new Error('Your desktop answered unexpectedly. Update Noyce.')),/Update Noyce/);
  assert.match(exportError(new Error('Request timed out')),/try again/);
  assert.match(exportError(null),/try again/);
  assert.equal(exportError(new Error('Could not read this chat. Try again')),'Could not read this chat. Try again.');
});

test('the busy item says Exporting',()=>{
  assert.equal(exportLabel('copy','copy'),'Exporting...');
  assert.equal(exportLabel('copy','save'),'Copy as Markdown');
  assert.equal(exportLabel('brief',null),'Copy handoff brief only');
});
