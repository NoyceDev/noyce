// Select to agent: what the agent is told about selected text and picture areas, how a drag on
// the screen becomes pixels of the picture, and that every kind of file Noyce shows takes part.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import vm from 'node:vm';
const require=createRequire(import.meta.url), ts=require('typescript');
const read=(p)=>readFileSync(new URL(p,import.meta.url),'utf8');
const load=(path,requires={})=>{
  const code=ts.transpileModule(read(path),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
  const module={exports:{}};
  vm.runInNewContext(code,{module,exports:module.exports,require:(name)=>requires[name],Math,Date});
  return module.exports;
};
const {fileQuote,areaQuote,areaName,areaIn,cellRange,columnName,moveArea,cropSize,shownName,SELECTS,frameQuote,clock}=load('../app-ui/ui/send-to-agent.ts',{'./side-chat':load('../app-ui/ui/side-chat.ts')});
const plain=(value)=>JSON.parse(JSON.stringify(value));

test('code goes in a fence with its path and lines, spaces kept',()=>{
  assert.equal(fileQuote({path:'src/a.rs',text:'    let x = 1;\n\n\n    x\n',from:3,to:6,language:'rust'}),
    '`src/a.rs`, lines 3 to 6:\n\n```rust\n    let x = 1;\n\n\n    x\n```\n\n');
  assert.equal(fileQuote({path:'a.txt',text:'one',from:7,to:7,language:''}),'`a.txt`, line 7:\n\n```\none\n```\n\n');
  assert.equal(fileQuote({path:'a.txt',text:'one',language:''}),'`a.txt`:\n\n```\none\n```\n\n');
});

test('a fence is longer than any fence inside it, and a path with a backtick stays readable',()=>{
  assert.equal(fileQuote({path:'a.md',text:'```js\nx\n```',language:'markdown'}),'`a.md`:\n\n````markdown\n```js\nx\n```\n````\n\n');
  assert.ok(fileQuote({path:'odd`name.txt',text:'x',language:''}).startsWith('``odd`name.txt``:'));
});

test('reading text (Markdown, PDF, a page) is quoted as words, with its lines or page',()=>{
  assert.equal(fileQuote({path:'README.md',text:'Hello\nthere',from:2,to:4}),'`README.md`, lines 2 to 4:\n\n> Hello\n> there\n\n');
  assert.equal(fileQuote({path:'spec.pdf',text:'Totals',page:2}),'`spec.pdf`, page 2:\n\n> Totals\n\n');
  assert.equal(fileQuote({path:'spec.pdf',text:'Totals',page:2,toPage:3}),'`spec.pdf`, pages 2 to 3:\n\n> Totals\n\n');
});

test('text from a slide or a sheet says which, and which cells',()=>{
  assert.equal(fileQuote({path:'talk.pptx',text:'Fresh bread',place:'slide 3'}),'`talk.pptx`, slide 3:\n\n> Fresh bread\n\n');
  assert.deepEqual([1,26,27,703].map(columnName),['A','Z','AA','AAA']);
  assert.equal(cellRange([[2,7]]),'cell B7');
  assert.equal(cellRange([[3,2],[1,4],[2,3]]),'cells A2 to C4');
});

test('a frame of a video and an area of it say their time',()=>{
  assert.deepEqual([0,1250,61033,3723000].map(clock),['0:00.00','0:01.25','1:01.033','1:02:03.00']);
  assert.equal(frameQuote('clip.mp4',1250,'clip-frame-1250.jpg'),'The frame at 0:01.25 of `clip.mp4`, attached as `clip-frame-1250.jpg`:\n\n');
  assert.equal(areaQuote({path:'clip.mp4',place:'the frame at 0:01.25',area:{x:1,y:2,w:3,h:4},natural:{w:10,h:20},file:'a.png'}),'Part of the frame at 0:01.25 of `clip.mp4` (from 1, 2 to 4, 6 of 10 x 20 pixels), attached as `a.png`:\n\n');
});

test('the old side of a diff and unsaved edits are said, so line numbers are not misread',()=>{
  assert.equal(fileQuote({path:'a.ts',text:'x',from:3,to:3,language:'typescript',note:'before the change'}),'`a.ts`, line 3 (before the change):\n\n```typescript\nx\n```\n\n');
});

test('nothing selected gives nothing',()=>{
  assert.equal(fileQuote({path:'a.ts',text:' \n ',language:'typescript'}),'');
});

test('a drag in any direction becomes whole pixels inside the picture',()=>{
  const shown={left:100,top:50,width:200,height:100}, natural={w:1000,h:500};
  assert.deepEqual(plain(areaIn({x:120,y:60},{x:160,y:80},shown,natural)),{x:100,y:50,w:200,h:100});
  assert.deepEqual(plain(areaIn({x:160,y:80},{x:120,y:60},shown,natural)),{x:100,y:50,w:200,h:100});
  assert.deepEqual(plain(areaIn({x:0,y:0},{x:900,y:900},shown,natural)),{x:0,y:0,w:1000,h:500});
  assert.equal(areaIn({x:120,y:60},{x:122,y:61},shown,natural),null,'a click is not an area');
});

test('arrow keys move an area and Shift resizes it, never past the edge',()=>{
  const natural={w:1000,h:500}, box={x:0,y:50,w:200,h:100};
  assert.deepEqual(plain(moveArea(box,'ArrowLeft',false,natural)),box);
  assert.deepEqual(plain(moveArea(box,'ArrowRight',false,natural)),{...box,x:20});
  assert.deepEqual(plain(moveArea(box,'ArrowDown',true,natural)),{...box,h:120});
  assert.deepEqual(plain(moveArea({...box,w:20},'ArrowLeft',true,natural)),{...box,w:20});
  assert.equal(moveArea(box,'a',false,natural),null);
});

test('an area says which part of which picture it is, and its file has a name of its own',()=>{
  assert.equal(areaName('82c4b924f473-chart.webp', 'k1'), 'chart-area-k1.png');
  assert.equal(shownName('C:\\n\\attachments\\c1\\2aefb4e5c541-brief.docx'), 'brief.docx');
  assert.equal(shownName('/repo/2aefb4e5c541-brief.docx'), '2aefb4e5c541-brief.docx');
  assert.equal(areaName('shots/Login page.png','k3x'),'Login page-area-k3x.png');
  assert.equal(areaQuote({path:'shots/login.png',area:{x:100,y:50,w:200,h:100},natural:{w:1000,h:500},file:'login-area-k3x.png'}),
    'Part of `shots/login.png` (from 100, 50 to 300, 150 of 1000 x 500 pixels), attached as `login-area-k3x.png`:\n\n');
  assert.equal(areaQuote({path:'spec.pdf',page:2,area:{x:0,y:0,w:10,h:10},natural:{w:100,h:100},file:'f.png'}),'Part of page 2 of `spec.pdf`, attached as `f.png`:\n\n');
});

test('a huge area is made smaller and a small drawing is drawn larger, keeping its shape',()=>{
  assert.deepEqual(plain(cropSize({x:0,y:0,w:8000,h:4000},false)),{w:2048,h:1024});
  assert.deepEqual(plain(cropSize({x:0,y:0,w:300,h:150},false)),{w:300,h:150});
  assert.deepEqual(plain(cropSize({x:0,y:0,w:300,h:150},true)),{w:1024,h:512});
});

// The rule for every viewer, now and later: a file kind the desktop can send must say how a person
// selects in it. Of a file nobody can read it is what is said about it.
test('every kind of file the desktop sends can be selected from',()=>{
  const rust=read('../../crates/core/src/file_preview.rs');
  const kinds=[...rust.match(/pub enum PreviewKind \{([\s\S]*?)\n\}/)[1].matchAll(/^\s{4}(\w+),/gm)].map((m)=>m[1].toLowerCase());
  const artifacts=[...read('../../crates/daemon/src/session_artifacts.rs').match(/fn classify_path[\s\S]*?\n\}/)[0].matchAll(/\("(\w+)", "/g)].map((m)=>m[1]);
  assert.ok(kinds.length>=9&&artifacts.length>=4);
  for(const kind of new Set([...kinds,...artifacts])){
    assert.ok(kind in SELECTS,`${kind} files have no way to select from them: add it to SELECTS and to FileContents`);
    assert.ok(SELECTS[kind],`${kind} files can be shown, so they must be selectable`);
  }
});
