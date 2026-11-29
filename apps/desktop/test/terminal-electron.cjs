const { app, BrowserWindow, session, ipcMain } = require('electron');
const { createServer } = require('node:http');
const { mkdtempSync } = require('node:fs');
const { tmpdir } = require('node:os');
const path = require('node:path');
const { WebSocketServer } = require('ws');
const { isAllowedResource, windowChrome } = require('../dist/security.js');
const { handleLinks } = require('../dist/links.js');

app.setPath('userData', mkdtempSync(path.join(tmpdir(), 'gnomcode-electron-test-')));
const timeout = setTimeout(() => { console.error('Terminal WebSocket timed out'); app.exit(1); }, 15000);
app.whenReady().then(async () => {
  const server = createServer((_request, response) => {
    response.writeHead(200, {'Content-Type':'text/html'}); response.end('<!doctype html><title>Terminal test</title><body><header class="titlebar"></header></body>');
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const sockets = new WebSocketServer({server});
  sockets.on('connection', socket => socket.on('message', data => {
    if (data.toString() === 'keyboard-test') socket.send(Buffer.from('terminal-output'));
  }));
  const isolated = session.fromPartition('terminal-test');
  isolated.webRequest.onBeforeRequest((details, callback) => callback({cancel:!isAllowedResource(details.url, port)}));
  const window = new BrowserWindow({...windowChrome(process.platform,true),width:700,show:false,webPreferences:{preload:path.resolve(__dirname,'../dist/preload.js'),session:isolated,sandbox:true,contextIsolation:true,nodeIntegration:false,devTools:false}});
  let appearance;ipcMain.handle('desktop:set-appearance',(_event,theme)=>{appearance=theme;});
  await window.loadURL(`http://127.0.0.1:${port}`);
  const chrome = await window.webContents.executeJavaScript(`new Promise(resolve=>setTimeout(()=>{document.documentElement.dataset.theme='dark';resolve(document.documentElement.className);},100))`);
  if(!chrome.split(' ').includes('gc-desktop-'+process.platform)) throw new Error('Desktop platform class missing: '+chrome);
  await new Promise(resolve=>setTimeout(resolve,100));
  if(appearance !== 'dark') throw new Error('Titlebar theme did not synchronize');
  console.log('PASS: real sandboxed Electron window-control classes and theme synchronization');
  // A link clicked in the page opens in the system browser (web addresses only); the window stays on the page.
  const opened = [];
  handleLinks(window.webContents, port, url => opened.push(url));
  const click = href => window.webContents.executeJavaScript(`new Promise(resolve=>{const a=document.createElement('a');a.href=${JSON.stringify(href)};document.body.appendChild(a);a.click();setTimeout(()=>resolve(location.href),300);})`);
  const stay = await click('https://github.com/mwahaj36/gnomcode/releases/tag/v1.3.4');
  await click('file:///C:/Windows/System32/cmd.exe');
  await click('ms-msdt:/id');
  // A link to another address on the daemon itself (a file name in a chat) must not replace the app page.
  const here = await window.webContents.executeJavaScript('location.href');
  const after = await click('/AGENTS.md');
  if (after !== here) throw new Error('A same-origin link replaced the app page: ' + after);
  if (opened.length !== 1 || opened[0] !== 'https://github.com/mwahaj36/gnomcode/releases/tag/v1.3.4') throw new Error('Link handling opened: ' + JSON.stringify(opened));
  if (!stay.startsWith(`http://127.0.0.1:${port}`)) throw new Error('The window left the daemon page: ' + stay);
  console.log('PASS: real Electron opens a clicked web link in the system browser and refuses files and custom protocols');
  // Saving a file you are looking at is a download the shell must not block (blob address, download attribute).
  let downloaded = null;
  isolated.on('will-download', (_event, item) => { downloaded = item.getFilename(); item.cancel(); });
  await window.webContents.executeJavaScript(`(()=>{const blob=new Blob(['hello'],{type:'text/plain'});const a=document.createElement('a');a.href=URL.createObjectURL(blob);a.download='notes.txt';document.body.appendChild(a);a.click();})()`);
  await new Promise(resolve=>setTimeout(resolve,500));
  if (downloaded !== 'notes.txt') throw new Error('Saving a file was blocked: ' + downloaded);
  console.log('PASS: real Electron lets the user save a file from the page');
  const result = await window.webContents.executeJavaScript(`new Promise((resolve,reject) => {
    const socket = new WebSocket('ws://127.0.0.1:${port}/api/v1/sessions/test/pty?token=synthetic');
    socket.binaryType = 'arraybuffer';
    socket.onopen = () => socket.send(new TextEncoder().encode('keyboard-test'));
    socket.onmessage = event => { resolve(new TextDecoder().decode(event.data)); socket.close(); };
    socket.onerror = () => reject(new Error('Electron blocked terminal WebSocket'));
  })`);
  if (result !== 'terminal-output') throw new Error('Terminal roundtrip failed');
  console.log('PASS: real sandboxed Electron renderer sends keyboard input and receives binary terminal output');
  clearTimeout(timeout); window.destroy(); sockets.close(); server.close(); app.exit(0);
}).catch(error => { console.error(error.message); app.exit(1); });
