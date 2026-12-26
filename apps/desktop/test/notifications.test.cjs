const test=require('node:test'),assert=require('node:assert/strict'),{EventEmitter}=require('node:events');
test('Windows toast timeout keeps a strong reference for Notification Center',()=>{
 const {retainNotification}=require('../dist/notifications');const retained=new Set(),toast=new EventEmitter();let clicks=0;
 retainNotification(toast,retained,()=>clicks++,'win32');
 assert.ok(retained.has(toast));toast.emit('close',{reason:'timedOut'});assert.ok(retained.has(toast));
 toast.emit('click');assert.equal(clicks,1);assert.equal(retained.size,0);
});
test('failed and user-dismissed notifications release their references',()=>{
 const {retainNotification}=require('../dist/notifications');
 for(const event of ['failed','close']){const retained=new Set(),toast=new EventEmitter();retainNotification(toast,retained,()=>{},'win32');toast.emit(event,{reason:'userCanceled'});assert.equal(retained.size,0);}
});

test('a chat shows one notification: its newest replaces the last, and nobody else\'s',()=>{
 const {retainNotification}=require('../dist/notifications');const retained=new Set(),closed=[];
 const show=(name,to)=>{const it=new EventEmitter();it.close=()=>{closed.push(name);it.emit('close',{reason:'applicationHidden'});};retainNotification(it,retained,()=>{},'win32',to);return it;};
 show('a1','codex:a');show('b1','codex:b');show('a2','codex:a');const a3=show('a3','codex:a');
 assert.deepEqual(closed,['a1','a2']);assert.equal(retained.size,2);
 a3.emit('click');show('a4','codex:a');assert.deepEqual(closed,['a1','a2'],'a read one is not closed again');
 show('j1','jake');show('j2','jake');show('n1','');show('n2','');assert.deepEqual(closed,['a1','a2'],'reminders and notices without a chat stay');
});

test('notification registration repairs only a shortcut targeting this app',()=>{
 const {repairNotificationShortcut}=require('../dist/notifications');let written;
 const links={readShortcutLink:()=>({target:'C:\\App\\Noyce.exe'}),writeShortcutLink:(...args)=>{written=args;return true}};
 assert.equal(repairNotificationShortcut('app.lnk','C:\\App\\Noyce.exe',links),true);
 assert.deepEqual(written,['app.lnk','update',{target:'C:\\App\\Noyce.exe',appUserModelId:'app.gnomcode.desktop'}]);
 written=null;
 assert.equal(repairNotificationShortcut('app.lnk','C:\\App\\Noyce.exe',links,'C:\\App\\icon.ico'),true);
 assert.deepEqual(written,['app.lnk','update',{target:'C:\\App\\Noyce.exe',appUserModelId:'app.gnomcode.desktop',icon:'C:\\App\\icon.ico'}]);
 written=null;links.readShortcutLink=()=>({target:'C:\\Other\\App.exe'});
 assert.equal(repairNotificationShortcut('app.lnk','C:\\App\\Noyce.exe',links),false);assert.equal(written,null);
});

test('a notification is left out only for the chat the person looks at',async()=>{
 const {lookingAt}=require('../dist/notifications');const asked=[];
 const window=(focused,answer)=>({isFocused:()=>focused,webContents:{executeJavaScript:async code=>{asked.push(code);return answer();}}});
 assert.equal(await lookingAt(window(true,()=>true),'codex:a'),true);
 assert.deepEqual(asked,['window.noyceShows?.("#/chat/codex%3Aa") === true']);
 assert.equal(await lookingAt(window(true,()=>false),'codex:a'),false);
 assert.equal(await lookingAt(window(false,()=>true),'codex:a'),false,'the window is not in front');
 assert.equal(await lookingAt(window(true,()=>true),''),false,'a notice without a chat is always shown');
 assert.equal(await lookingAt(null,'codex:a'),false);
 assert.equal(await lookingAt(window(true,()=>{throw new Error('gone');}),'codex:a'),false);
 assert.equal(await lookingAt(window(true,()=>new Promise(()=>{})),'codex:a',10),false,'a page that hangs keeps nothing back');
});
