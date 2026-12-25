// The start page in a real sandboxed window: it shows while the daemon starts, says when that
// failed, and its buttons work although the page runs no script.
const { app, BrowserWindow, session } = require('electron');
const { mkdtempSync } = require('node:fs');
const { tmpdir } = require('node:os');
const path = require('node:path');
const { isAllowedResource } = require('../dist/security.js');
const { handleLinks } = require('../dist/links.js');
const { connectBehindStartPage, isStartPage } = require('../dist/start-page.js');

app.setPath('userData', mkdtempSync(path.join(tmpdir(), 'noyce-electron-test-')));
setTimeout(() => { console.error('Start page timed out'); app.exit(1); }, 15000);
app.whenReady().then(async () => {
  const isolated = session.fromPartition('start-test');
  isolated.webRequest.onBeforeRequest((details, callback) => callback({ cancel: !isAllowedResource(details.url, 0) && !isStartPage(details.url) }));
  const window = new BrowserWindow({ width: 700, show: false, webPreferences: { preload: path.resolve(__dirname, '../dist/preload.js'), session: isolated, sandbox: true, contextIsolation: true, nodeIntegration: false } });
  handleLinks(window.webContents, () => 0, url => { throw new Error(`Opened outside: ${url}`); });
  const page = () => window.webContents.executeJavaScript('document.body.innerText + " | " + getComputedStyle(document.body).display');
  const until = async (words) => {
    for (;;) {
      const text = await page().catch(() => '');
      // The style is there too: the page's own policy lets it in.
      if (words.every(word => text.includes(word)) && text.endsWith('flex')) return;
      await new Promise(resolve => setTimeout(resolve, 50));
    }
  };
  const press = name => window.webContents.executeJavaScript(`[...document.querySelectorAll('a')].find(a => a.textContent === ${JSON.stringify(name)}).click()`);
  let tries = 0;
  let settle;
  let quits = 0;
  const connected = connectBehindStartPage(window, true, () => { tries += 1; return new Promise((resolve, reject) => { settle = { resolve, reject }; }); }, () => { quits += 1; });
  await until(['Starting Noyce']);
  settle.reject(new Error('no daemon'));
  await until(['Noyce could not start', 'Check that the local daemon is installed and try again.', 'Try again', 'Quit']);
  await press('Quit');
  while (!quits) await new Promise(resolve => setTimeout(resolve, 20));
  await press('Try again');
  await until(['Starting Noyce']);
  if (tries !== 2) throw new Error(`Tried ${tries} times`);
  settle.resolve('http://127.0.0.1:1/');
  if (await connected !== 'http://127.0.0.1:1/') throw new Error('The address of the daemon was lost');
  console.log('PASS: the start page');
  app.exit(0);
}).catch(error => { console.error(error); app.exit(1); });
