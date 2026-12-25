// `write`: types into a page that saves on every key, as the console's message box does, and waits
// to be killed. `read`: opens the same page and prints what was kept.
const { app, BrowserWindow, ipcMain, session } = require('electron');
const { createServer } = require('node:http');
const path = require('node:path');
const { keepTypedText } = require('../dist/typed-text.js');

const [mode, folder, port] = process.argv.slice(-3);
app.setPath('userData', folder);
setTimeout(() => app.exit(1), 20000);
app.whenReady().then(async () => {
  const server = createServer((_request, response) => {
    response.writeHead(200, { 'Content-Type': 'text/html' });
    response.end('<!doctype html><textarea autofocus></textarea><script>document.querySelector("textarea").oninput=e=>localStorage.setItem("draft",e.target.value)</script>');
  });
  await new Promise(resolve => server.listen(Number(port), '127.0.0.1', resolve));
  const stored = session.fromPartition('persist:typed-test');
  const window = new BrowserWindow({ show: false, webPreferences: { preload: path.resolve(__dirname, '../dist/preload.js'), session: stored, sandbox: true, contextIsolation: true, nodeIntegration: false } });
  keepTypedText(ipcMain, stored, event => event.sender === window.webContents);
  await window.loadURL(`http://127.0.0.1:${server.address().port}`);
  if (mode === 'read') {
    console.log(`KEPT ${JSON.stringify(await window.webContents.executeJavaScript('localStorage.getItem("draft")'))}`);
    app.exit(0);
    return;
  }
  // Chromium writes the first change out after five seconds and later ones up to a minute after them.
  await window.webContents.executeJavaScript('document.querySelector("textarea").focus()');
  for (const [words, pause] of [['first ', 6000], ['last words', 2600]]) {
    await window.webContents.insertText(words);
    await new Promise(resolve => setTimeout(resolve, pause));
  }
  console.log(`TYPED ${server.address().port}`);
});
