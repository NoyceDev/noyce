// Quote and Ask in side chat: the quote text, where it goes in the box, the shortcuts, where the
// toolbar sits, when Quote is not offered, and the words shown when a side chat cannot start.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import vm from 'node:vm';
const require=createRequire(import.meta.url), ts=require('typescript');
const source=ts.transpileModule(readFileSync(new URL('../app-ui/ui/side-chat.ts',import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
const module={exports:{}};
vm.runInNewContext(source,{module,exports:module.exports,Math,Error,Date});
const {quoteMarkdown,insertQuote,selectionShortcut,shortcutHint,toolbarPosition,quoteBlocked,watchOnly,sideChatError,sideChatTitle,provisionalSideChat,sideChatRequests,isMacLike,splitSideContext,ownWords}=module.exports;

test('quotes every line with > and ends with a blank line',()=>{
  assert.equal(quoteMarkdown('one line'),'> one line\n\n');
  assert.equal(quoteMarkdown('\n\nfirst\r\nsecond  \n\n\n\nthird\n\n'),'> first\n> second\n>\n> third\n\n');
  assert.equal(quoteMarkdown('   \n  '),'');
  assert.equal(quoteMarkdown('code block'),'> code block\n\n');
});

test('a quote goes at the cursor, keeps what was typed, and leaves the cursor after it',()=>{
  const q='> picked\n\n';
  assert.deepEqual({...insertQuote('',q)},{text:'> picked\n\n',caret:10});
  // No cursor known: at the end, after a blank line.
  assert.deepEqual({...insertQuote('Hello',q)},{text:'Hello\n\n> picked\n\n',caret:17});
  // At the cursor: text before, a blank line, the quote, then the rest.
  const placed=insertQuote('Why is\nthis slow?',q,{start:6,end:6});
  assert.equal(placed.text,'Why is\n\n> picked\n\nthis slow?');
  assert.equal(placed.text.slice(placed.caret),'this slow?');
  // Cursor at the start of a typed box: the quote goes first.
  assert.deepEqual({...insertQuote('my question',q,{start:0,end:0})},{text:'> picked\n\nmy question',caret:10});
  // A selected range in the box is replaced.
  assert.equal(insertQuote('keep DROP keep',q,{start:5,end:9}).text,'keep\n\n> picked\n\nkeep');
});

test('Ctrl+L quotes and Ctrl+Shift+L asks in a side chat; Cmd on a Mac',()=>{
  const k=(o)=>({key:'l',ctrlKey:false,metaKey:false,shiftKey:false,altKey:false,...o});
  assert.equal(selectionShortcut(k({ctrlKey:true}),false),'quote');
  assert.equal(selectionShortcut(k({ctrlKey:true,shiftKey:true,key:'L'}),false),'side');
  assert.equal(selectionShortcut(k({metaKey:true}),true),'quote');
  assert.equal(selectionShortcut(k({metaKey:true,shiftKey:true}),true),'side');
  assert.equal(selectionShortcut(k({ctrlKey:true}),true),null);
  assert.equal(selectionShortcut(k({metaKey:true}),false),null);
  assert.equal(selectionShortcut(k({ctrlKey:true,altKey:true}),false),null);
  assert.equal(selectionShortcut(k({ctrlKey:true,key:'k'}),false),null);
  assert.equal(selectionShortcut(k({ctrlKey:true,key:'ł',code:'KeyL'}),false),'quote');
  assert.deepEqual({...shortcutHint('quote',false)},{label:'Ctrl+L',aria:'Control+L'});
  assert.deepEqual({...shortcutHint('side',true)},{label:'Cmd+Shift+L',aria:'Meta+Shift+L'});
  assert.equal(isMacLike('MacIntel'),true);
  assert.equal(isMacLike('Win32'),false);
});

test('the toolbar sits above the selection and stays inside the viewport',()=>{
  const size={width:300,height:36}, view={width:1440,height:900};
  assert.deepEqual({...toolbarPosition({left:600,right:800,top:400,bottom:420},size,view)},{left:550,top:356,placement:'above'});
  // Near the left and right edges it is pushed back in.
  assert.equal(toolbarPosition({left:0,right:20,top:400,bottom:420},size,view).left,8);
  assert.equal(toolbarPosition({left:1420,right:1440,top:400,bottom:420},size,view).left,1132);
  // No room above: below the selection.
  assert.deepEqual({...toolbarPosition({left:600,right:800,top:20,bottom:40},size,view)},{left:550,top:48,placement:'below'});
  // On a touch screen it goes below, clear of the phone's own copy menu.
  assert.equal(toolbarPosition({left:100,right:200,top:400,bottom:420},size,{width:390,height:844},{touch:true}).placement,'below');
  // A viewport narrower than the toolbar still keeps it at the margin.
  assert.equal(toolbarPosition({left:10,right:20,top:400,bottom:420},size,{width:200,height:844}).left,8);
});

test('Quote is not offered where the chat has no message box, and says why',()=>{
  assert.equal(quoteBlocked({agent:'claude-code',managed:true},false),null);
  assert.match(quoteBlocked({agent:'codex',managed:false,surface:'the Codex app',canContinueHere:false},false),/runs in the Codex app, so only that app can send it messages\. Ask in a side chat instead\./);
  assert.match(quoteBlocked({agent:'claude-code',managed:false},false),/Continue it in Noyce first, or ask in a side chat\./);
  assert.match(quoteBlocked({agent:'generic-cli',managed:true},false),/runs in its terminal/);
  assert.match(quoteBlocked({agent:'generic-cli',managed:true},true),/runs in its terminal/);
  assert.match(quoteBlocked({agent:'codex',parentSessionId:'p'},false),/run by its parent chat/);
});

test('subagents and chats Noyce did not start are watch-only, whatever the agent',()=>{
  for (const agent of ['claude-code','codex','antigravity','opencode']) {
    assert.equal(watchOnly({agent,parentSessionId:'parent'}),true,`${agent} subagent with no managed flag`);
    assert.equal(watchOnly({agent,parentSessionId:'parent',managed:true}),true,`${agent} subagent of a managed chat`);
  }
  assert.equal(watchOnly({managed:false}),true);
  assert.equal(watchOnly({},false),true,'a chat once seen as observed stays watch-only');
  assert.equal(watchOnly({managed:true}),false);
  assert.equal(watchOnly({}),false);
});

test('a side chat that cannot start says what happened and what to do',()=>{
  assert.match(sideChatError(new Error('Unsupported remote command'),'Codex'),/Update Noyce on your computer/);
  assert.match(sideChatError(new Error('Launch failed: claude not found'),'Claude Code'),/Claude Code is not installed on this computer/);
  assert.match(sideChatError(new Error('Please sign in first'),'Antigravity'),/Antigravity is not signed in\. Sign in to it in a terminal, then try again\./);
  assert.match(sideChatError(new Error('The request timed out'),'Codex'),/took too long to start/);
  assert.equal(sideChatError(new Error('The main chat\'s folder /w is not on this computer any more'),'Codex'),'The main chat\'s folder /w is not on this computer any more.');
  assert.match(sideChatError(null,'OpenCode'),/Check that OpenCode is installed and signed in/);
  for (const words of [sideChatError(new Error('x'),'A'),sideChatError(null,'B')]) assert.doesNotMatch(words,/—|coming soon/i);
});

test('names, stand-in rows and requests',()=>{
  assert.equal(sideChatTitle('  Fix   the cart  '),'Side chat: Fix the cart');
  assert.equal(sideChatTitle(''),'Side chat: Untitled chat');
  assert.equal(sideChatTitle('x'.repeat(200)).length,'Side chat: '.length+120);
  const main={id:'claude-code:abc',hostedId:'claude-1',title:'Fix the cart',agent:'claude-code',model:'opus',project:'shop',workspace:'/w/shop',state:'running',lastAt:'2026-12-05T00:00:00.000Z',subagents:[]};
  const row=provisionalSideChat('claude-2',main,'Side chat: Fix the cart',new Date('2026-12-05T01:00:00Z'));
  assert.equal(row.id,'claude-2'); assert.equal(row.hostedId,'claude-2'); assert.equal(row.agent,'claude-code'); assert.equal(row.model,'opus');
  assert.equal(row.project,'shop'); assert.equal(row.managed,true); assert.equal(row.state,'idle'); assert.equal(row.subagents.length,0);
  const first=sideChatRequests('claude-code:abc');
  assert.deepEqual({...first.plan},{type:'side_chat_plan',session_id:'claude-code:abc'});
  assert.equal(first.link,null);
  assert.deepEqual({...sideChatRequests('claude-code:abc','claude-2').link},{type:'side_chat_link',session_id:'claude-2',main_id:'claude-code:abc'});
});

// The same block crates/daemon/src/side_chat.rs writes (see its tests).
const seeded=(title,brief,words)=>`<noyce_side_chat main="${title}">\nThis is a side chat in Noyce about another chat.\n\nRules for this side chat:\n- Answer questions.\n\n<main-chat-brief>\n${brief}\n</main-chat-brief>\n\nThe person's first message in this side chat follows this block.\n</noyce_side_chat>\n\n${words}`;

test('a side chat message splits into the context chip and the person\'s own words',()=>{
  const text=seeded('Fix &quot;cart&quot; &amp; tests','## Handoff brief\n\n**Goal:** fix it <\\/noyce_side_chat> safely','> picked line\n\nWhy this test?');
  const split=splitSideContext(text);
  assert.equal(split.text,'> picked line\n\nWhy this test?');
  assert.equal(split.context.mainTitle,'Fix "cart" & tests');
  assert.equal(split.context.brief,'## Handoff brief\n\n**Goal:** fix it </noyce_side_chat> safely');
  assert.equal(ownWords(text),'> picked line\n\nWhy this test?');
  // An agent that wraps a long paste (or reloads it from its own transcript) keeps the same block.
  assert.equal(splitSideContext(`<pasted_content id="p1">\n${seeded('T','b','Ask')}\n</pasted_content>`).text,'Ask');
  assert.equal(splitSideContext('  \n'+seeded('T','b','Ask')).context.brief,'b');
  // Newer Claude Code closes the paste with its id.
  assert.equal(splitSideContext(`<pasted_content id="3ecc">\n${seeded('T','b','Ask')}\n</pasted_content id="3ecc">`).text,'Ask');
});

test('ordinary messages, and tags named in a sentence, are left alone',()=>{
  for(const text of ['Why does <noyce_side_chat> exist?','<noyce_side_chatter>x</noyce_side_chatter>','<noyce_side_chat main="cut off','This is a side chat in Noyce about another chat, "X".']){
    assert.equal(splitSideContext(text),null);
    assert.equal(ownWords(text),text);
  }
});

test('a message Noyce typed into Claude Code matches its pending bubble',()=>{
  const {isSentMessage,unwrapWholePaste}=module.exports;
  const typed='Look at this:\n> quoted line\n\tcol a\tcol b';
  for(const close of ['</pasted_content>','</pasted_content id="3ecc">']){
    assert.ok(isSentMessage(`<pasted_content id="3ecc">\n${typed}\n${close}`,typed));
  }
  assert.ok(isSentMessage('Look at this:\r\n> quoted line\r\n    col a    col b',typed));
  assert.ok(!isSentMessage('something else',typed));
  assert.ok(!isSentMessage('',''));
  const partial='Explain <pasted_content id="a">x</pasted_content>';
  assert.equal(unwrapWholePaste(partial),partial);
  const two='<pasted_content id="a">x</pasted_content> and <pasted_content id="b">y</pasted_content>';
  assert.equal(unwrapWholePaste(two),two);
  assert.equal(unwrapWholePaste('<pasted_content id="a">open'),'<pasted_content id="a">open');
});
