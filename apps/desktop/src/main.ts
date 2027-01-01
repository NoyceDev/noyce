import { createFileLogger, watchRenderer } from './renderer-watchdog';
import { app, BrowserWindow, clipboard, dialog, ipcMain, Menu, nativeImage, Notification, powerMonitor, screen, session, systemPreferences, shell, Tray, WebContentsView, type MenuItemConstructorOptions } from 'electron';
import { clampBrowserBounds, EmbeddedBrowserController, isAllowedBrowserNavigation, registerAnnotateIpc } from './browser';
import type { AgentJob } from './browser-agent';
import { configureBrowserProfile, type BrowserProfile } from './browser-session';
import { normalizeBrowserProfileId, setShellKeys } from './browser-profile';
import { randomUUID } from 'node:crypto';
import { copyFile, mkdir, realpath, rename, writeFile } from 'node:fs/promises';
import { existsSync, readFileSync } from 'node:fs';
import { execFile, spawn, type ChildProcess } from 'node:child_process';
import { get, type IncomingMessage } from 'node:http';
import * as path from 'node:path';
import { activationArguments, workspaceLaunchHash, daemonEnvironment, isAllowedResource, isAllowedSpotifyUri, isDaemonNavigation, trayTooltip, windowChrome } from './security';
import { handleLinks } from './links';
import { ChatsNotReady, connectBehindStartPage, isStartPage } from './start-page';
import { childRunning, claimNotices, databaseNow, dataHome, readDaemon, daemonRequest, startDaemon, type Notice } from './daemon-client';
import { cliStatus, installCli } from './cli-path';
import { keepTypedText } from './typed-text';
import { trayMood, trayPlayer } from './tray-jake';
import { formatTrayMenu, formatTrayTooltip, parseJake, type TrayAction, type TrayItem, type TrayProvider, type TrayRemoteStatus, type TraySession } from './tray-menu';
import {lookingAt,retainNotification,repairNotificationShortcut} from './notifications';
import { helperArguments, parseUpdateStatus, startUpdateHelper, verifyStagedInstaller, type DesktopUpdateStatus, type InstallerLaunch } from './updater';
import { getLoginItemEnabled, setLoginItemEnabled } from './autostart';
import { desktopOverlay, followDesktop, type Box } from './desktop-overlay';

let window: BrowserWindow | null = null;
/** Where the console's own storage lives; the name is older than Noyce and stays, so nothing kept there is lost. */
const CONSOLE_PARTITION = 'persist:gnomcode-local';
let tray: Tray | null = null;
let quitting = false;
let daemonPort = 0;
let spawnedDaemon: ChildProcess | null = null;
const retainedNotifications=new Set<Notification>();
const browserProfiles = new Map<string, BrowserProfile>();
let trayMenuOpen = false;
let trayMenuKey = '';
let trayLimitsTooltip: string | null = null;
let trayStatusTooltip = 'Noyce';

/** Closes every open question when Noyce quits. */
const leaving = new AbortController();

let rested = false;

/** Tells Jake that this computer stops or sleeps: his last changes are written and another computer can have him at once. Without another one it is done immediately. */
async function restJake(): Promise<void> {
  if (currentDaemonUrl) await daemonRequest(currentDaemonUrl, 'POST', '/api/v1/command', 8000, { type: 'jake', op: 'rest' }).catch(() => undefined);
}

function stopDaemon(): void {
  // Windows gives the daemon no time of its own to say goodbye, so quitting asks for it first.
  if (process.platform === 'win32' && !rested) return;
  // An exited child's PID may belong to another process by now; taskkill /T would stop its whole tree.
  if (!childRunning(spawnedDaemon)) { desktopLog('quitting: this app has no daemon of its own to stop'); return; }
  try {
    if (process.platform === 'win32' && spawnedDaemon.pid) {
      spawn('taskkill', ['/F', '/T', '/PID', String(spawnedDaemon.pid)], { windowsHide: true, stdio: 'ignore' });
    } else {
      desktopLog(`quitting: daemon ${spawnedDaemon.pid} ${spawnedDaemon.kill('SIGTERM') ? 'was asked to stop' : 'did not take the signal'}`);
    }
  } catch (error) { desktopLog(`quitting: the daemon could not be stopped: ${(error as Error).message}`); }
}

function notify({title,body,to}: Notice): void {
  if(!Notification.isSupported())return;
  const jake=app.isPackaged?path.join(process.resourcesPath,'jake-192.png'):path.resolve(__dirname,'../../../web/public/icons/jake-192.png');
  const notification=new Notification({title,body,...(to==='jake'?{icon:jake}:{})});
  const open=()=>{if(to)openView(to==='jake'?'jake':`/chat/${encodeURIComponent(to)}`);else showWindow();};
  retainNotification(notification,retainedNotifications,open,process.platform,to);
  notification.show();
}

function noyceBinary(): string {
  const extension = process.platform === 'win32' ? '.exe' : '';
  return app.isPackaged
    ? path.join(process.resourcesPath, 'bin', `noyce${extension}`)
    : path.resolve(__dirname, '../../../target/debug', `noyce${extension}`);
}

// Offer once to put `noyce` on PATH for terminals (macOS and Linux), on the second packaged launch:
// the first launch belongs to the setup wizard, and two prompts at once is one too many.
async function offerCliOnce(parent: BrowserWindow): Promise<void> {
  if (!app.isPackaged) return;
  const marker = path.join(app.getPath('userData'), 'cli-offered');
  const state = existsSync(marker) ? readFileSync(marker, 'utf8').trim() : '';
  if (state === 'offered') return;
  const status = await cliStatus(process.platform, app.getPath('home'), noyceBinary()).catch(() => null);
  if (!status?.supported || status.installed) return;
  if (state !== 'launched') { await writeFile(marker, 'launched').catch(() => {}); return; }
  await writeFile(marker, 'offered').catch(() => {});
  const mac = process.platform === 'darwin';
  const { response } = await dialog.showMessageBox(parent, { signal: leaving.signal,
    type: 'question', buttons: ['Add command', 'Not now'], defaultId: 0, cancelId: 1,
    message: 'Use Noyce from your terminal?',
    detail: `Adds the noyce command at ${status.linkPath}.${mac ? ' macOS may ask for your password.' : ''} You can do this later in Settings > General.`,
  });
  if (response !== 0) return;
  try {
    await installCli(process.platform, app.getPath('home'), noyceBinary());
  } catch (error) {
    await dialog.showMessageBox(parent, { signal: leaving.signal, type: 'warning', message: 'The noyce command was not added', detail: `${(error as Error).message} You can try again in Settings > General.` });
  }
}

function spawnDaemonBinary(): { child: ChildProcess; exitedEarly: () => boolean } | null {
  // The regular look at the daemon goes on while Noyce quits, and would bring back the one just stopped.
  if (quitting) return null;
  const binary = noyceBinary();
  let exited = false;
  const child = spawn(binary, ['daemon'], {
    // On Windows libuv skips CREATE_NO_WINDOW when detached is true, which causes console flashes.
    detached: process.platform !== 'win32',
    // The daemon writes its own log. Holding no file or folder in the data folder lets it
    // move .gnomcode to .noyce on Windows, and keeps Chromium output out of its log.
    stdio: 'ignore',
    cwd: app.getPath('home'),
    windowsHide: true,
    env: daemonEnvironment(process.env),
  });
  child.on('error', () => { exited = true; });
  child.once('exit', () => { exited = true; });
  // A copy started next to a running daemon exits at once; keep the one that holds the lock.
  if (!childRunning(spawnedDaemon)) spawnedDaemon = child;
  child.unref();
  return { child, exitedEarly: () => exited };
}

/** One line in the desktop app's own log: desktop.log in the Noyce logs folder, so Report a problem sends it. */
function desktopLog(line: string): void {
  createFileLogger(path.join(dataHome(), 'logs'))(line);
}

async function connectDaemon(): Promise<string> {
  const running = await readDaemon(dataHome());
  if (running) return running;
  const url = await startDaemon(spawnDaemonBinary, () => readDaemon(dataHome()), undefined, undefined, () => databaseNow(dataHome()));
  if (url) return url;
  if (quitting) throw new Error('Noyce is quitting.');
  const { problem, offer } = databaseNow(dataHome());
  if (problem) {
    desktopLog(`the local daemon did not start: ${problem}`);
    throw new ChatsNotReady(problem, offer);
  }
  desktopLog('the local daemon did not start or answer its health check in time');
  throw new Error('The local daemon could not be started. Check the installation and try again.');
}

/** Goes back to a copy of the chats while no daemon runs (`noyce copies use`). */
async function goBackToCopy(name: string): Promise<void> {
  await new Promise<void>((resolve, reject) => {
    execFile(noyceBinary(), ['copies', 'use', name], { cwd: app.getPath('home'), windowsHide: true, env: daemonEnvironment(process.env) }, (error, _out, said) => {
      if (!error) { resolve(); return; }
      desktopLog(`could not go back to the copy of the chats: ${said.trim() || error.message}`);
      reject(new ChatsNotReady(`Noyce could not go back to the copy. ${said.replace(/^Error: /, '').trim()}`.trim(), databaseNow(dataHome()).offer));
    });
  });
}

async function refreshTray(url: string): Promise<void> {
  const parsed = new URL(url);
  const status = await new Promise<unknown>(resolve => {
    const request = get({ hostname: '127.0.0.1', port: parsed.port, path: '/api/v1/sessions?status=ongoing&limit=1', headers: { Authorization: `Bearer ${parsed.searchParams.get('token')}`, Host: `127.0.0.1:${parsed.port}` }, timeout: 3000 }, response => {
      if (response.statusCode !== 200) { response.resume(); resolve(null); return; }
      let body = '';
      response.setEncoding('utf8');
      response.on('data', chunk => { body += chunk; if (body.length > 1024 * 1024) request.destroy(); });
      response.on('end', () => { try { resolve(JSON.parse(body)); } catch { resolve(null); } });
      response.on('error', () => resolve(null));
    });
    request.on('timeout', () => request.destroy());
    request.on('error', () => resolve(null));
  });
  trayStatusTooltip = trayTooltip(status);
  tray?.setToolTip(trayLimitsTooltip ?? trayStatusTooltip);
  trayStatus = status;
  playTray?.(trayMood(trayStatus, jakeMood), status !== null);
}
let trayStatus: unknown = null;
let jakeMood: string | null = null;
let playTray: ReturnType<typeof trayPlayer> | null = null;

function trayPicture(name: string): string {
  const folder = app.isPackaged ? process.resourcesPath : path.resolve(__dirname, '../../../scripts');
  // macOS takes black template pictures and tints them for its menu bar.
  return path.join(folder, 'jake-tray', `${name}${process.platform === 'darwin' ? 'Template' : ''}.png`);
}
let currentDaemonUrl = '';
let latestTrayTemplate: TrayItem[] | null = null;
let trayMenuOpenedAt = 0;

let latestUpdateStatus: DesktopUpdateStatus | null = null;
// The update helper only tries whether this version opens: the person has quit Noyce.
const updateCheck = process.argv.includes('--update-check');
// idle: nothing started; launching: waiting for the OS to confirm; launched: the installer runs.
let installState: 'idle' | 'launching' | 'launched' = 'idle';
let exitInstallChecked = false;

/**
 * Hands the verified staged update to the helper, and resolves once it is ready to replace Noyce as
 * soon as Noyce has quit. A refused update resolves with the reason, so the caller can keep running.
 */
async function handOverUpdate(leaving: boolean): Promise<InstallerLaunch | null> {
  if (installState !== 'idle' || !latestUpdateStatus) return null;
  const updates = path.join(dataHome(), 'updates');
  const verified = verifyStagedInstaller(latestUpdateStatus, updates);
  if (!verified) return null;
  installState = 'launching';
  let result: InstallerLaunch;
  try {
    // A copy: the update replaces the one inside the app, and Windows setup closes every noyce.exe.
    const helper = path.join(updates, process.platform === 'win32' ? 'noyce-updater.exe' : 'noyce-updater');
    await copyFile(noyceBinary(), helper);
    result = await startUpdateHelper(helper, helperArguments(verified, latestUpdateStatus, app.getVersion(), noyceBinary(), leaving));
  } catch (error) {
    result = { launched: false, reason: error instanceof Error ? error.message : String(error) };
  }
  installState = result.launched ? 'launched' : 'idle';
  return result;
}

async function say(type: 'info' | 'warning', message: string, detail: string, buttons = ['OK']): Promise<number> {
  const options = { signal: leaving.signal, type, message, detail, buttons, defaultId: 0, cancelId: buttons.length - 1 };
  return (window ? await dialog.showMessageBox(window, options) : await dialog.showMessageBox(options)).response;
}

/** `fromTray`: the page says beside its button what the system will ask; the tray menu has no room for it. */
async function restartToUpdate(fromTray = false): Promise<boolean> {
  // The download may have ended after the last look, up to 30 seconds ago.
  await refreshTrayMenu();
  const next = latestUpdateStatus?.available_version;
  const needs = latestUpdateStatus?.needs;
  if (needs === 'move') { await offerApplications(true); return false; }
  if (needs === 'access') {
    await say('warning', 'Your account cannot replace Noyce here', `Noyce is in ${path.dirname(process.execPath)}, and your account may not change that folder. Ask the person who installed it to install Noyce ${next ?? ''} from noyce.dev/downloads. Noyce keeps running as it is.`);
    return false;
  }
  if (fromTray && needs === 'password' && await say('info', `Install Noyce ${next}?`, 'Your system asks for your password now, because Noyce was installed as a system package. Noyce then closes and opens again. If you cancel, nothing changes.', ['Continue', 'Not now']) !== 0) return false;
  const result = await handOverUpdate(false);
  if (!result?.launched) {
    if (installState === 'idle') await say('warning', 'The update was not installed', `Noyce keeps running on version ${app.getVersion()}: ${result?.reason ?? 'the downloaded update is missing or was changed'}. You can try again in Settings > About, or get the newest version from noyce.dev/downloads.`);
    return false;
  }
  quitting = true;
  stopDaemon();
  app.quit();
  return true;
}

/**
 * macOS runs an app opened from its disk image or from Downloads out of a read-only place, where it
 * cannot update itself. Asked once, and again when the person chooses to update.
 */
async function offerApplications(asked = false): Promise<void> {
  if (process.platform !== 'darwin' || !app.isPackaged || app.isInApplicationsFolder()) return;
  const mark = path.join(app.getPath('userData'), 'applications-offered');
  if (!asked && existsSync(mark)) return;
  await writeFile(mark, 'offered').catch(() => undefined);
  const move = await say('info', 'Move Noyce to your Applications folder?', 'Noyce can only update itself from there. It closes, moves and opens again; your chats and settings stay.', ['Move to Applications', 'Not now']) === 0;
  if (!move) return;
  try {
    app.moveToApplicationsFolder();
  } catch (error) {
    await say('warning', 'Noyce was not moved', `Quit Noyce, then drag it into the Applications folder in Finder and open it from there. ${error instanceof Error ? error.message : ''}`.trim());
  }
}

/** Tells the update helper that this version opened its window; without it the helper puts the old version back. */
async function sayStarted(): Promise<void> {
  const folder = path.join(dataHome(), 'updates');
  await mkdir(folder, { recursive: true });
  const part = path.join(folder, 'started.json.part');
  await writeFile(part, JSON.stringify({ version: app.getVersion() }));
  await rename(part, path.join(folder, 'started.json'));
}

function openView(view: 'usage' | 'sessions' | 'settings' | 'jake' | `/chat/${string}`): void {
  showWindow();
  goTo(view);
}

/** A place asked for while Noyce still starts; the console opens there. */
let askedView = '';

function goTo(hash: string): void {
  const now = window?.webContents.getURL() ?? '';
  if (!window || !isDaemonNavigation(now, daemonPort)) { askedView = hash; return; }
  const target = new URL(now);
  target.hash = hash;
  void window.loadURL(target.href).catch(() => {});
}

function runTrayAction(action: TrayAction): void {
  switch (action.kind) {
    case 'open': showWindow(); break;
    case 'quit': quitting = true; stopDaemon(); app.quit(); break;
    case 'restart-to-update': void restartToUpdate(true); break;
    case 'open-view': openView(action.view); break;
    case 'jake-pause':
      void daemonRequest(currentDaemonUrl, 'POST', '/api/v1/command', 3000, { type: 'jake', op: 'settings', settings: { paused: action.paused } }).then(() => refreshTrayMenu());
      break;
    case 'copy': clipboard.writeText(action.text); break;
    case 'focus-session':
      void daemonRequest(currentDaemonUrl, 'POST', `/api/v1/sessions/${encodeURIComponent(action.id)}/focus`, 5000).then(result => {
        if (!(result && typeof result === 'object' && (result as { focused?: unknown }).focused === true)) openView('sessions');
      });
      break;
    case 'toggle-remote':
      if (currentDaemonUrl) {
        void daemonRequest(currentDaemonUrl, 'POST', '/api/v1/remote/toggle', 3000, { enabled: action.enabled })
          .then(() => refreshTrayMenu())
          .catch(() => undefined);
      }
      break;
  }
}

function toMenuItem(item: TrayItem): MenuItemConstructorOptions {
  if (item.type === 'separator') return { type: 'separator' };
  const options: MenuItemConstructorOptions = { label: item.label, enabled: item.enabled !== false };
  if (item.submenu) options.submenu = item.submenu.map(toMenuItem);
  const action = item.action;
  if (action) options.click = () => runTrayAction(action);
  return options;
}

// Rebuilding a native menu while it is open is unsafe on Windows, so a changed template waits for menu-will-close.
function applyTrayMenu(): void {
  const menuOpen = trayMenuOpen && Date.now() - trayMenuOpenedAt < 120000;
  if (!tray || !latestTrayTemplate || menuOpen) return;
  const key = JSON.stringify(latestTrayTemplate);
  if (key === trayMenuKey) return;
  const menu = Menu.buildFromTemplate(latestTrayTemplate.map(toMenuItem));
  menu.on('menu-will-show', () => { trayMenuOpen = true; trayMenuOpenedAt = Date.now(); });
  menu.on('menu-will-close', () => { trayMenuOpen = false; setImmediate(applyTrayMenu); });
  tray.setContextMenu(menu);
  trayMenuKey = key;
}

function parseRemoteToggle(raw: unknown): TrayRemoteStatus | null {
  if (!raw || typeof raw !== 'object') return null;
  const obj = raw as Record<string, unknown>;
  if (typeof obj.enabled !== 'boolean') return null;
  return {
    enabled: obj.enabled,
    effective_enabled: typeof obj.effective_enabled === 'boolean' ? obj.effective_enabled : obj.enabled,
    auto_on_lock: typeof obj.auto_on_lock === 'boolean' ? obj.auto_on_lock : undefined,
    screen_locked: typeof obj.screen_locked === 'boolean' ? obj.screen_locked : undefined,
  };
}

async function refreshTrayMenu(): Promise<void> {
  const [overview, sessions, updateRaw, remoteRaw, jakeRaw] = currentDaemonUrl
    ? await Promise.all([
        daemonRequest(currentDaemonUrl, 'GET', '/api/v1/providers/overview'),
        daemonRequest(currentDaemonUrl, 'GET', '/api/v1/sessions?status=ongoing&limit=100'),
        daemonRequest(currentDaemonUrl, 'GET', '/api/v1/update/status'),
        daemonRequest(currentDaemonUrl, 'GET', '/api/v1/remote/toggle'),
        daemonRequest(currentDaemonUrl, 'POST', '/api/v1/command', 3000, { type: 'jake', op: 'state' }),
      ])
    : [null, null, null, null, null];
  const providers = Array.isArray(overview) ? overview as TrayProvider[] : null;
  const list = sessions && typeof sessions === 'object' && Array.isArray((sessions as { sessions?: unknown }).sessions) ? (sessions as { sessions: TraySession[] }).sessions : null;
  latestUpdateStatus = parseUpdateStatus(updateRaw);
  const jake = parseJake(jakeRaw);
  latestTrayTemplate = formatTrayMenu(providers, list, new Date(), {
    update: latestUpdateStatus,
    remote: parseRemoteToggle(remoteRaw),
    jake,
  });
  jakeMood = jake?.mood ?? null;
  playTray?.(trayMood(trayStatus, jakeMood));
  trayLimitsTooltip = providers ? formatTrayTooltip(providers) : null;
  tray?.setToolTip(trayLimitsTooltip ?? trayStatusTooltip);
  applyTrayMenu();
}

function showWindow(): void {
  if (!window) return;
  if (window.isMinimized()) window.restore();
  window.show();
  window.focus();
}

function getAppIcon(): string {
  const iconName = process.platform === 'win32' ? 'noyce.ico' : 'noyce-64.png';
  return app.isPackaged
    ? path.join(process.resourcesPath, iconName)
    : path.resolve(__dirname, process.platform === 'win32' ? '../../../scripts/noyce.ico' : '../../../web/public/icons/noyce-64.png');
}

/** The theme the console last said it has, so that the window opens in it. */
const themeFile = (): string => path.join(app.getPath('userData'), 'appearance');
function lastTheme(): string {
  try { return readFileSync(themeFile(), 'utf8').trim(); } catch { return ''; }
}

async function start(): Promise<void> {
  const appIconPath = getAppIcon();
  if(process.platform==='win32'){
    // Electron's toast setup (re)creates the Start Menu shortcut without an icon, so repair after it.
    Notification.isSupported();
    repairNotificationShortcut(path.join(app.getPath('appData'),'Microsoft','Windows','Start Menu','Programs','Noyce.lnk'),process.execPath,shell,appIconPath);
  }
  const silent = updateCheck || process.argv.includes('--background');
  const dark = lastTheme() !== 'light';
  const isolatedSession = session.fromPartition(CONSOLE_PARTITION);
  isolatedSession.webRequest.onBeforeRequest((details, callback) => callback({ cancel: !isAllowedResource(details.url, daemonPort) && !isStartPage(details.url) }));
  // The console is Noyce's own local page: it may use the clipboard (terminal copy and right-click
  // paste) and nothing else.
  const consoleAllowed = (permission: string) => permission === 'clipboard-read' || permission === 'clipboard-sanitized-write';
  isolatedSession.setPermissionRequestHandler((_contents, permission, callback) => callback(consoleAllowed(permission)));
  Menu.setApplicationMenu(null);
  const iconImage = nativeImage.createFromPath(appIconPath);
  window = new BrowserWindow({
    // As the person last had it; the page says which as it loads (desktop:set-appearance).
    ...windowChrome(process.platform, dark),
    icon: iconImage.isEmpty() ? appIconPath : iconImage,
    title: 'Noyce', width: 1280, height: 820, show: false,
    webPreferences: { preload: path.join(__dirname, 'preload.js'), contextIsolation: true, nodeIntegration: false, sandbox: true, devTools: !app.isPackaged, session: isolatedSession }
  });
  if (!iconImage.isEmpty()) {
    window.setIcon(iconImage);
  }
  const current = window;
  // In macOS full screen the traffic lights are hidden, so the title bar must stop reserving room for them.
  const sendFullScreen = (): void => { current.webContents.send('desktop:fullscreen', current.isFullScreen()); };
  current.on('enter-full-screen', sendFullScreen);
  current.on('leave-full-screen', sendFullScreen);
  // Full screen asked for by the page (a video, or the Fullscreen API) hides the traffic lights too.
  current.on('enter-html-full-screen', sendFullScreen);
  current.on('leave-html-full-screen', sendFullScreen);
  current.webContents.on('did-finish-load', sendFullScreen);
  const consoleLoaded = (): void => {
    if (!isDaemonNavigation(current.webContents.getURL(), daemonPort)) return;
    current.webContents.off('did-finish-load', consoleLoaded);
    void sayStarted().catch(error => desktopLog(`could not note that this version started: ${error}`)).then(() => {
      if (updateCheck) { quitting = true; app.quit(); } else void offerApplications();
    });
  };
  current.webContents.on('did-finish-load', consoleLoaded);
  // Whichever comes first: the console can take the start page's place before it is painted, and
  // then `ready-to-show` comes only with the console.
  const showFirst = (): void => { if (!silent && !current.isVisible()) showWindow(); };
  current.once('ready-to-show', showFirst);
  current.webContents.once('did-finish-load', showFirst);
  // A link clicked in a chat opens in the system browser; the app window itself never leaves the daemon page.
  handleLinks(current.webContents, () => daemonPort, url => { void shell.openExternal(url).catch(() => {}); });
  current.on('close', event => {
    if (!quitting && tray) { event.preventDefault(); current.hide(); }
  });
  // The window opens at once and says that Noyce is starting; the console replaces it when the
  // daemon answers. A silent start has nothing to show.
  const baseUrl = await (silent ? connectDaemon() : connectBehindStartPage(current, dark, connectDaemon, () => app.quit(), { updating: () => databaseNow(dataHome()).working, goBack: goBackToCopy }));
  let connectedUrl = baseUrl;
  daemonPort = Number(new URL(baseUrl).port || '80');
  const profileFor = (profileId?: unknown): BrowserProfile => {
    const safeId = normalizeBrowserProfileId(profileId);
    let existing = browserProfiles.get(safeId);
    if (!existing) {
      existing = configureBrowserProfile(() => window, safeId);
      browserProfiles.set(safeId, existing);
    }
    return existing;
  };
  const browserPanes = new Map<string, EmbeddedBrowserController>();
  const browserFor = (paneId: unknown = 'default', create = false, profileId?: unknown) => {
    if (typeof paneId !== 'string' || !/^[a-zA-Z0-9:_-]{1,80}$/.test(paneId)) throw new Error('Invalid browser pane');
    let controller = browserPanes.get(paneId);
    if (!controller) {
      if (!create) throw new Error('The browser action could not run because the tab is closed. Open a tab and try again.');
      if (browserPanes.size >= 81) throw new Error('Could not open the tab because the browser view limit was reached. Close an existing pane and try again.');
      const prof = profileFor(profileId);
      controller = new EmbeddedBrowserController(current, (opts) => new WebContentsView(opts), prof.hooks);
      browserPanes.set(paneId, controller);
    }
    return controller;
  };
  const clearBrowserPanes = () => { for (const pane of browserPanes.values()) pane.close(); browserPanes.clear(); };
  current.on('closed', clearBrowserPanes);
  current.webContents.on('did-start-navigation', (details) => {
    if (details.isMainFrame && !details.isSameDocument) clearBrowserPanes();
  });
  current.webContents.on('render-process-gone', clearBrowserPanes);
  watchRenderer(current.webContents, {
    log: desktopLog,
    visibility: {
      isHidden: () => current.isDestroyed() || !current.isVisible() || current.isMinimized(),
      onShown: (listener) => { current.on('show', listener); current.on('restore', listener); },
    },
  });
  const fromConsole = (event: Electron.IpcMainInvokeEvent | Electron.IpcMainEvent): boolean =>
    event.sender === current.webContents && event.senderFrame === current.webContents.mainFrame && isDaemonNavigation(event.senderFrame.url, daemonPort);
  const assertMainSender = (event: Electron.IpcMainInvokeEvent): void => {
    if (!fromConsole(event)) throw new Error('Invalid IPC sender');
  };
  keepTypedText(ipcMain, isolatedSession, fromConsole);
  ipcMain.handle('desktop:browser-open', async (event, opts: unknown) => {
    assertMainSender(event);
    const o = (opts && typeof opts === 'object' ? opts : {}) as Record<string, unknown>;
    const bounds = clampBrowserBounds(o.bounds);
    if (!bounds || typeof o.url !== 'string') throw new Error('Invalid browser open parameters');
    const workspaceKey = typeof o.workspaceKey === 'string' ? o.workspaceKey : 'default';
    const prof = profileFor(o.profileId);
    return browserFor(o.paneId, true, prof.profileId).open(workspaceKey, o.url, bounds, {
      profileId: prof.profileId,
      hooks: prof.hooks,
    });
  });
  ipcMain.handle('desktop:browser-navigate', async (event, url: unknown, paneId?: unknown) => {
    assertMainSender(event);
    if (typeof url !== 'string') throw new Error('Invalid URL');
    return browserFor(paneId).navigate(url);
  });
  ipcMain.handle('desktop:browser-bounds', (event, bounds: unknown, paneId?: unknown) => {
    assertMainSender(event);
    const clamped = clampBrowserBounds(bounds);
    if (clamped) browserFor(paneId).setBounds(clamped);
  });
  registerAnnotateIpc(ipcMain, assertMainSender, (paneId) => browserFor(paneId));
  ipcMain.handle('desktop:browser-close', (event, paneId: unknown = 'default') => {
    assertMainSender(event);
    if (typeof paneId !== 'string') throw new Error('Invalid browser pane');
    browserPanes.get(paneId)?.close(); browserPanes.delete(paneId);
  });
  ipcMain.handle('desktop:browser-visible', async (event, visible: unknown, paneId?: unknown) => {
    assertMainSender(event);
    if (typeof visible !== 'boolean') throw new Error('Invalid visibility');
    const browser = browserFor(paneId);
    if (visible) {
      browser.setVisible(true);
      return null;
    }
    return browser.hideWithSnapshot();
  });
  ipcMain.handle('desktop:browser-state', (event, paneId?: unknown) => { assertMainSender(event); return browserFor(paneId).state(); });
  ipcMain.handle('desktop:set-shortcuts', (event, keys: unknown) => { assertMainSender(event); setShellKeys(keys); });
  ipcMain.handle('desktop:browser-history', (event, action: unknown, paneId?: unknown) => {
    assertMainSender(event);
    if (action !== 'back' && action !== 'forward' && action !== 'reload' && action !== 'stop') throw new Error('Invalid navigation action');
    browserFor(paneId).history(action);
  });
  ipcMain.handle('desktop:browser-proof', async (event, action: unknown, paneId?: unknown) => {
    assertMainSender(event);
    if (action !== 'text' && action !== 'screenshot') throw new Error('Unknown browser proof action');
    const controller = browserFor(paneId);
    if (action === 'text') return controller.pageProof(action);
    return saveProofImage(await controller.pageProof(action) as Buffer);
  });
  ipcMain.handle('desktop:browser-act', async (event, job: unknown, paneId?: unknown) => {
    assertMainSender(event);
    if (!job || typeof job !== 'object' || typeof (job as { action?: unknown }).action !== 'string') throw new Error('Invalid agent action');
    const result = await browserFor(paneId).agentAct(job as AgentJob);
    return Buffer.isBuffer(result) ? { path: await saveProofImage(result) } : result;
  });
  const profile = (profileId?: unknown) => profileFor(profileId);
  ipcMain.handle('desktop:browser-find', (event, paneId: unknown, query: unknown, forward: unknown, next: unknown) => {
    assertMainSender(event);
    if (typeof query !== 'string') throw new Error('Invalid search text');
    browserFor(paneId).findInPage(query, forward !== false, next === true);
  });
  ipcMain.handle('desktop:browser-find-stop', (event, paneId: unknown) => { assertMainSender(event); browserFor(paneId).stopFind(); });
  ipcMain.handle('desktop:browser-zoom', (event, paneId: unknown, direction: unknown) => {
    assertMainSender(event);
    if (direction !== 'in' && direction !== 'out' && direction !== 'reset') throw new Error('Invalid zoom action');
    return browserFor(paneId).zoom(direction);
  });
  ipcMain.handle('desktop:browser-print', (event, paneId: unknown) => { assertMainSender(event); browserFor(paneId).print(); });
  ipcMain.handle('desktop:browser-devtools', (event, paneId: unknown) => { assertMainSender(event); browserFor(paneId).toggleDevTools(); });
  ipcMain.handle('desktop:browser-downloads', (event, profileId?: unknown) => { assertMainSender(event); return profile(profileId).downloads.list(); });
  const downloadId = (id: unknown) => { if (typeof id !== 'string' || id.length > 64) throw new Error('Invalid download'); return id; };
  ipcMain.handle('desktop:browser-download-cancel', (event, id: unknown, profileId?: unknown) => { assertMainSender(event); profile(profileId).cancelDownload(downloadId(id)); });
  ipcMain.handle('desktop:browser-download-open', (event, id: unknown, profileId?: unknown) => { assertMainSender(event); return profile(profileId).openDownload(downloadId(id)); });
  ipcMain.handle('desktop:browser-download-show', (event, id: unknown, profileId?: unknown) => { assertMainSender(event); profile(profileId).showDownload(downloadId(id)); });
  ipcMain.handle('desktop:browser-download-clear', (event, profileId?: unknown) => { assertMainSender(event); profile(profileId).downloads.clearFinished(); });
  ipcMain.handle('desktop:browser-clear-data', async (event, options: unknown, profileId?: unknown) => {
    assertMainSender(event);
    const o = (options && typeof options === 'object' ? options : {}) as Record<string, unknown>;
    if (typeof o.since !== 'number' || !Number.isFinite(o.since) || o.since < 0 || o.since > Date.now() + 60_000 || typeof o.cookies !== 'boolean' || typeof o.cache !== 'boolean') {
      throw new Error('Could not clear browsing data because the request was not valid. Choose a time range and try again.');
    }
    try { await profile(profileId).clearData({ since: o.since, cookies: o.cookies, cache: o.cache }); }
    catch (cause) { throw new Error('Could not clear cookies or cache because the browser profile is busy. Close open pages and try again.', { cause }); }
  });
  ipcMain.handle('desktop:browser-external', async (event, url: unknown) => {
    assertMainSender(event);
    if (!isAllowedBrowserNavigation(url)) throw new Error('Could not open the system browser because the address is unsupported. Enter an HTTP or HTTPS address without credentials.');
    try { await shell.openExternal(url); }
    catch { throw new Error('Could not open the system browser because the device did not accept the link. Check your default browser or copy the address.'); }
  });
  ipcMain.handle('desktop:open-spotify', async (event, uri: unknown = 'spotify:') => {
    assertMainSender(event);
    if (!isAllowedSpotifyUri(uri)) throw new Error('Invalid Spotify URI.');
    // macOS can start Spotify behind Noyce, so playback starts without leaving the app.
    try { await shell.openExternal(uri, { activate: false }); return true; }
    catch { return false; }
  });
  ipcMain.handle('desktop:set-appearance', (event, theme: unknown, ...extra: unknown[]) => {
    if (extra.length || !['light','dark'].includes(String(theme)) || typeof theme !== 'string' || event.sender !== current.webContents || event.senderFrame !== current.webContents.mainFrame || !isDaemonNavigation(event.senderFrame.url, daemonPort)) throw new Error('Invalid IPC sender or appearance');
    const { titleBarOverlay: overlay, backgroundColor } = windowChrome(process.platform, theme === 'dark');
    if (backgroundColor) current.setBackgroundColor(backgroundColor);
    if (overlay && typeof overlay === 'object') current.setTitleBarOverlay(overlay);
    if (theme !== lastTheme()) void writeFile(themeFile(), theme).catch(() => {});
  });
  ipcMain.handle('desktop:get-version', (event, ...args: unknown[]) => {
    if (args.length !== 0 || event.sender !== current.webContents || event.senderFrame !== current.webContents.mainFrame || !isDaemonNavigation(event.senderFrame.url, daemonPort)) throw new Error('Invalid IPC sender');
    return app.getVersion();
  });
  ipcMain.handle('desktop:bring-to-front', (event, ...args: unknown[]) => {
    if (args.length !== 0 || event.sender !== current.webContents || event.senderFrame !== current.webContents.mainFrame || !isDaemonNavigation(event.senderFrame.url, daemonPort)) throw new Error('Invalid IPC sender');
    showWindow();
  });
  ipcMain.handle('desktop:restart-to-update', (event, ...args: unknown[]) => {
    if (args.length !== 0 || event.sender !== current.webContents || event.senderFrame !== current.webContents.mainFrame || !isDaemonNavigation(event.senderFrame.url, daemonPort)) throw new Error('Invalid IPC sender');
    return restartToUpdate();
  });
  ipcMain.handle('desktop:get-login-item', (event, ...args: unknown[]) => {
    if (args.length !== 0 || event.sender !== current.webContents || event.senderFrame !== current.webContents.mainFrame || !isDaemonNavigation(event.senderFrame.url, daemonPort)) throw new Error('Invalid IPC sender');
    return getLoginItemEnabled(app);
  });
  ipcMain.handle('desktop:set-login-item', (event, enabled: unknown, ...extra: unknown[]) => {
    if (extra.length !== 0 || typeof enabled !== 'boolean' || event.sender !== current.webContents || event.senderFrame !== current.webContents.mainFrame || !isDaemonNavigation(event.senderFrame.url, daemonPort)) throw new Error('Invalid IPC sender or login item state');
    return setLoginItemEnabled(enabled, app, process.execPath);
  });
  ipcMain.handle('desktop:cli-status', (event, ...args: unknown[]) => {
    if (args.length !== 0 || event.sender !== current.webContents || event.senderFrame !== current.webContents.mainFrame || !isDaemonNavigation(event.senderFrame.url, daemonPort)) throw new Error('Invalid IPC sender');
    return cliStatus(process.platform, app.getPath('home'), noyceBinary());
  });
  ipcMain.handle('desktop:install-cli', (event, ...args: unknown[]) => {
    if (args.length !== 0 || event.sender !== current.webContents || event.senderFrame !== current.webContents.mainFrame || !isDaemonNavigation(event.senderFrame.url, daemonPort)) throw new Error('Invalid IPC sender');
    return installCli(process.platform, app.getPath('home'), noyceBinary());
  });
  ipcMain.handle('desktop:choose-workspace', async (event, ...args: unknown[]) => {
    if (args.length !== 0 || event.sender !== current.webContents || event.senderFrame !== current.webContents.mainFrame || !isDaemonNavigation(event.senderFrame.url, daemonPort)) throw new Error('Invalid IPC sender');
    const result = await dialog.showOpenDialog(current, {title:'Choose workspace',properties:['openDirectory']});
    return result.canceled ? null : result.filePaths[0] || null;
  });
  ipcMain.handle('desktop:launch-session', async (event, agent: unknown, repoPath: unknown, model: unknown) => {
    if (event.sender !== current.webContents || event.senderFrame !== current.webContents.mainFrame || !isDaemonNavigation(event.senderFrame.url, daemonPort)) throw new Error('Invalid IPC sender');
    if (typeof agent !== 'string' || typeof repoPath !== 'string') throw new Error('Invalid launch parameters');
    const parsed = new URL(connectedUrl);
    const postData = JSON.stringify({ agent, repo_path: repoPath, model: typeof model === 'string' ? model : undefined });
    return new Promise((resolve, reject) => {
      const request = get({
        hostname: '127.0.0.1', port: daemonPort, path: '/api/v1/sessions/launch', method: 'POST',
        headers: {
          Authorization: `Bearer ${parsed.searchParams.get('token')}`,
          Host: `127.0.0.1:${daemonPort}`,
          'Content-Type': 'application/json',
          'Content-Length': Buffer.byteLength(postData),
        },
        timeout: 10000,
      }, (res: IncomingMessage) => {
        let body = '';
        res.on('data', (c: Buffer | string) => { body += c.toString(); });
        res.on('end', () => {
          try { resolve(JSON.parse(body)); } catch { resolve({ ok: res.statusCode === 200 }); }
        });
      });
      request.on('error', reject);
      request.write(postData);
      request.end();
    });
  });
  ipcMain.handle('desktop:stop-session', async (event, sessionId: unknown) => {
    if (event.sender !== current.webContents || event.senderFrame !== current.webContents.mainFrame || !isDaemonNavigation(event.senderFrame.url, daemonPort)) throw new Error('Invalid IPC sender');
    if (typeof sessionId !== 'string') throw new Error('Invalid session ID');
    const parsed = new URL(connectedUrl);
    return new Promise((resolve, reject) => {
      const request = get({
        hostname: '127.0.0.1', port: daemonPort, path: `/api/v1/sessions/${encodeURIComponent(sessionId)}/stop`, method: 'POST',
        headers: {
          Authorization: `Bearer ${parsed.searchParams.get('token')}`,
          Host: `127.0.0.1:${daemonPort}`,
        },
        timeout: 5000,
      }, (res: IncomingMessage) => {
        let body = '';
        res.on('data', (c: Buffer | string) => { body += c.toString(); });
        res.on('end', () => {
          try { resolve(JSON.parse(body)); } catch { resolve({ ok: res.statusCode === 200 }); }
        });
      });
      request.on('error', reject);
      request.end();
    });
  });
  try {
    const icon = new Tray(trayPicture('watching-0'));
    tray = icon;
    playTray = trayPlayer(name => icon.setImage(trayPicture(name)), () => systemPreferences.getAnimationSettings().prefersReducedMotion);
    playTray('watching');
    tray.setToolTip('Noyce');
    currentDaemonUrl = baseUrl;
    latestTrayTemplate = formatTrayMenu(null, null, new Date());
    applyTrayMenu();
    if(process.platform==='win32')tray.on('click',showWindow);
    tray.on('double-click', showWindow);
  } catch {
    tray = null;
  }
  const initial = new URL(baseUrl);
  initial.hash = askedView || workspaceLaunchHash(process.argv) || '';
  await current.loadURL(initial.href);
  // Not again when it is already up: that would take the focus from what the person does meanwhile.
  if (!silent && !current.isVisible()) showWindow();
  setTimeout(() => { void offerCliOnce(current); }, 4000);
  if (!tray) {
    void dialog.showMessageBox(current, { type: 'info', message: 'System tray unavailable', detail: 'Keep this window open to use Noyce. Closing it quits the desktop shell; the daemon keeps running.' });
  }
  let checking = false;
  const checkDaemon = async (): Promise<void> => {
    if (checking) return;
    checking = true;
    try {
      const nextUrl = await readDaemon(dataHome()) ?? await connectDaemon();
      if (nextUrl !== connectedUrl) {
        daemonPort = Number(new URL(nextUrl).port || '80');
        const targetUrl = new URL(nextUrl);
        try {
          const currentUrl = new URL(current.webContents.getURL());
          if (currentUrl.hash) targetUrl.hash = currentUrl.hash;
        } catch { /* unparsable current URL; keep target without hash */ }
        await current.loadURL(targetUrl.href);
        connectedUrl = nextUrl;
      }
      currentDaemonUrl = nextUrl;
      await refreshTray(nextUrl);
      for (const notice of await claimNotices(nextUrl, Notification.isSupported())) if (!await lookingAt(window, notice.to)) notify(notice);
    } catch {
      currentDaemonUrl = '';
      trayStatus = jakeMood = null;
      playTray?.('watching', false);
      trayLimitsTooltip = null;
      latestTrayTemplate = formatTrayMenu(null, null, new Date());
      applyTrayMenu();
      tray?.setToolTip('Noyce: daemon unavailable');
    } finally {
      checking = false;
    }
  };
  void checkDaemon();
  setInterval(() => { void checkDaemon(); }, 5000).unref();
  // While an agent uses the computer: the glow, the outline, the drawn pointer and the pill with Stop.
  const overlay = desktopOverlay({
    platform: process.platform,
    pid: process.pid,
    url: () => currentDaemonUrl,
    log: desktopLog,
    ...(process.platform === 'win32' ? {
      points: (box: Box) => { const it = screen.screenToDipRect(null, { x: box.x, y: box.y, width: box.w, height: box.h }); return { x: it.x, y: it.y, w: it.width, h: it.height }; },
      pixels: (layer: BrowserWindow, box: Box) => { const it = screen.dipToScreenRect(layer, { x: box.x, y: box.y, width: box.w, height: box.h }); return { x: it.x, y: it.y, w: it.width, h: it.height }; },
    } : {}),
    displayAt: (box: Box | null) => {
      if (!box) return screen.getPrimaryDisplay();
      const rect = { x: box.x, y: box.y, width: box.w, height: box.h };
      // Windows says where things are in real pixels; Electron finds displays in points.
      return screen.getDisplayMatching(process.platform === 'win32' ? screen.screenToDipRect(null, rect) : rect);
    },
    open: (bounds, clickThrough) => {
      const layer = new BrowserWindow({
        ...bounds, show: false, frame: false, transparent: true, resizable: false, movable: false, minimizable: false, maximizable: false,
        fullscreenable: false, skipTaskbar: true, focusable: false, hasShadow: false, roundedCorners: false, title: 'Noyce',
        webPreferences: { contextIsolation: true, nodeIntegration: false, sandbox: true, devTools: false, partition: 'noyce-overlay' },
      });
      layer.setAlwaysOnTop(true, 'screen-saver');
      layer.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
      if (clickThrough) layer.setIgnoreMouseEvents(true);
      layer.once('ready-to-show', () => { if (!layer.isDestroyed()) layer.showInactive(); });
      return layer;
    },
  });
  const unfollowDesktop = followDesktop(() => currentDaemonUrl, status => overlay.update(status));
  app.once('will-quit', () => { unfollowDesktop(); overlay.close(); });
  void refreshTrayMenu();
  setInterval(() => { void refreshTrayMenu(); }, 30000).unref();
  const syncLockState = (locked: boolean): void => {
    if (!currentDaemonUrl) return;
    void daemonRequest(currentDaemonUrl, 'POST', '/api/v1/remote/toggle', 3000, { screen_locked: locked })
      .then(() => refreshTrayMenu())
      .catch(() => undefined);
  };
  powerMonitor.on('lock-screen', () => syncLockState(true));
  powerMonitor.on('unlock-screen', () => syncLockState(false));
  powerMonitor.on('suspend', () => void restJake());
}

// The data folder keeps its Gnomcode-era name so the browser profile, sign-ins and UI state
// survive the rename. Electron would otherwise derive it from the package name (noyce-desktop).
try {
  app.setPath('userData', path.join(app.getPath('appData'), 'gnomcode-desktop'));
} catch {
  // Windows could not resolve %APPDATA% (broken profile or an overridden USERPROFILE): keep Electron's default data folder and say so, instead of crashing with an uncaught exception.
  app.whenReady().then(() => dialog.showErrorBox('Noyce could not find your AppData folder', 'Windows did not report a valid AppData folder for this user, so Noyce is using a temporary data folder and your settings will not carry over. Check that the APPDATA and USERPROFILE environment variables point to an existing folder, then restart Noyce.')).catch(() => undefined);
}
app.setName('Noyce');
// Dev runs use their own identity so electron.exe never claims the installed app's taskbar icon.
if (process.platform === 'win32') app.setAppUserModelId(app.isPackaged ? 'app.gnomcode.desktop' : 'app.gnomcode.desktop.dev');

// Noyce is no longer installed with Squirrel. A launch that still carries a --squirrel-* event (from an
// old Update.exe or shortcut) has nothing to do, so it exits instead of starting a second copy.
if (process.platform === 'win32' && process.argv.some(arg => arg.startsWith('--squirrel-'))) {
  app.quit();
} else if (!app.requestSingleInstanceLock({argv:process.argv})) {
  app.quit();
} else {
  app.on('second-instance', (_event,commandLine,_cwd,additionalData) => {
    const args=activationArguments(commandLine,additionalData);
    const hash=workspaceLaunchHash(args);
    if(hash)goTo(hash);
    showWindow();
  });
  app.on('before-quit', event => {
    if (!exitInstallChecked && installState === 'idle' && latestUpdateStatus && !latestUpdateStatus.needs) {
      // Start a staged update once, and only quit after the OS confirms or refuses the
      // installer; a refused installer stays staged and Noyce simply quits.
      exitInstallChecked = true;
      event.preventDefault();
      // Getting it ready takes some seconds; the person is done with Noyce.
      window?.hide();
      void handOverUpdate(true).finally(() => app.quit());
      return;
    }
    quitting = true;
    if (process.platform === 'win32' && !rested) {
      event.preventDefault();
      window?.hide();
      void restJake().finally(() => { rested = true; app.quit(); });
      return;
    }
    // Asked to quit once more, such as by a second Cmd+Q, there is no window left to hide.
    exitInstallChecked = true;
    for (const partition of [CONSOLE_PARTITION, ...[...browserProfiles.values()].map(profile => profile.partition)]) {
      try {
        const s = session.fromPartition(partition);
        s.flushStorageData();
        void s.cookies.flushStore().catch(() => {});
      } catch {
        /* ignore flush errors during shutdown */
      }
    }
    stopDaemon();
    // macOS keeps an app with an open question, and an update would wait for it in vain: take the question
    // away, and leave without macOS if something else, such as a file picker, still holds Noyce.
    leaving.abort();
    if (process.platform === 'darwin') setTimeout(() => process.kill(process.pid, 'SIGKILL'), 5000);
  });
  app.on('window-all-closed', () => {
    if (!tray) app.quit();
  });
  app.whenReady().then(start).catch(error => {
    if (quitting) return;
    // Nobody is there to read it: the update helper puts the old version back.
    if (updateCheck) { app.exit(1); return; }
    dialog.showErrorBox('Noyce could not start', error instanceof ChatsNotReady ? error.message : 'Check that the local daemon is installed and try again.');
    app.exit(1);
  });
}

/** Saves a browser screenshot under the proof folder and returns its path. */
async function saveProofImage(image: Buffer): Promise<string> {
  const root = dataHome();
  try {
    await mkdir(root, { recursive: true, mode: 0o700 });
    let folder = await realpath(root);
    for (const name of ['proof', 'browser']) {
      folder = path.join(folder, name);
      try {
        await mkdir(folder, { mode: 0o700 });
      } catch (cause) {
        if ((cause as NodeJS.ErrnoException).code !== 'EEXIST') throw cause;
      }
      if (path.relative(folder, await realpath(folder))) throw new Error('Proof folder points elsewhere');
    }
    const file = path.join(folder, `${randomUUID()}.png`);
    await writeFile(file, image, { flag: 'wx', mode: 0o600 });
    return file;
  } catch (cause) {
    throw new Error(`Could not save the screenshot because the proof folder is unavailable. Check write access and free space under ${root}, then retry.`, { cause });
  }
}
