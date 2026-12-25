// The start page in a real sandboxed window: it shows while the daemon starts, says when that
// failed, and its buttons work although the page runs no script.
const { app, BrowserWindow, session } = require('electron');
const { mkdtempSync } = require('node:fs');
const { tmpdir } = require('node:os');
const path = require('node:path');
const { isAllowedResource } = require('../dist/security.js');
const { handleLinks } = require('../dist/links.js');
const { ChatsNotReady, connectBehindStartPage, isStartPage } = require('../dist/start-page.js');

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
  let updating = false;
  const wentBack = [];
  const connected = connectBehindStartPage(window, true, () => { tries += 1; return new Promise((resolve, reject) => { settle = { resolve, reject }; }); }, () => { quits += 1; }, { updating: () => updating, goBack: async name => { wentBack.push(name); } });
  await until(['Starting Noyce']);
  updating = true;
  await until(['Getting your chats ready', 'Noyce keeps a copy of your chats']);
  updating = false;
  settle.reject(new ChatsNotReady('A newer version of Noyce has changed how your chats are stored.', { name: 'before_2.7.0_30_x.db', madeAt: '2026-12-25T14:03:00Z' }));
  await until(['Noyce could not start', 'A newer version of Noyce', 'Go back to the copy from', '2026', 'what you have now is kept beside it']);
  await window.webContents.executeJavaScript("document.querySelector('a[href=\"noyce-start:copy\"]').click()");
  while (tries < 2) await new Promise(resolve => setTimeout(resolve, 20));
  if (wentBack.join() !== 'before_2.7.0_30_x.db') throw new Error(`Went back to ${wentBack}`);
  await until(['Starting Noyce']);
  settle.reject(new Error('no daemon'));
  await until(['Noyce could not start', 'Check that the local daemon is installed and try again.', 'Try again', 'Quit']);
  await press('Quit');
  while (!quits) await new Promise(resolve => setTimeout(resolve, 20));
  await press('Try again');
  await until(['Starting Noyce']);
  if (tries !== 3) throw new Error(`Tried ${tries} times`);
  settle.resolve('http://127.0.0.1:1/');
  if (await connected !== 'http://127.0.0.1:1/') throw new Error('The address of the daemon was lost');
  console.log('PASS: the start page');
  app.exit(0);
}).catch(error => { console.error(error); app.exit(1); });
