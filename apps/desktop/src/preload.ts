import { contextBridge, ipcRenderer } from 'electron';
import type { AnnotationNote, BrowserBounds, BrowserState } from './browser';
import type { DownloadEntry } from './browser-profile';

export interface DesktopBrowserApi {
  open(opts: { paneId?: string; workspaceKey: string; profileId?: string; url: string; bounds: BrowserBounds }): Promise<{ url: string; partition: string }>;
  navigate(url: string, paneId?: string): Promise<string>;
  setBounds(bounds: BrowserBounds, paneId?: string): Promise<void>;
  setAnnotate(enabled: boolean, paneId: string, colors?: Record<string, string>): Promise<boolean>;
  annotations(paneId: string): Promise<AnnotationNote[]>;
  updateAnnotation(paneId: string, id: string, note: string): Promise<void>;
  removeAnnotation(paneId: string, id: string): Promise<void>;
  clearAnnotations(paneId: string): Promise<void>;
  close(paneId?: string): Promise<void>;
  setVisible(visible: boolean, paneId?: string): Promise<string | null | void>;
  state(paneId?: string): Promise<BrowserState>;
  find(paneId: string, query: string, forward?: boolean, next?: boolean): Promise<void>;
  stopFind(paneId: string): Promise<void>;
  zoom(paneId: string, direction: 'in' | 'out' | 'reset'): Promise<number>;
  print(paneId: string): Promise<void>;
  devTools(paneId: string): Promise<void>;
  downloads(profileId?: string): Promise<DownloadEntry[]>;
  cancelDownload(id: string, profileId?: string): Promise<void>;
  openDownload(id: string, profileId?: string): Promise<void>;
  showDownload(id: string, profileId?: string): Promise<void>;
  clearFinishedDownloads(profileId?: string): Promise<void>;
  clearData(options: { since: number; cookies: boolean; cache: boolean }, profileId?: string): Promise<void>;
  history(action: 'back' | 'forward' | 'reload' | 'stop', paneId?: string): Promise<void>;
  proof(action: 'text' | 'screenshot', paneId: string): Promise<string>;
  act(job: Record<string, unknown>, paneId: string): Promise<Record<string, unknown>>;
  openExternal(url: string): Promise<void>;
}

export interface CliStatus { supported: boolean; installed: boolean; linkPath: string; other: string | null }

export interface DesktopApi {
  setAppearance(theme: 'light' | 'dark'): Promise<void>;
  /** The keys that still reach Noyce while a page in the browser pane has the keyboard. */
  setShortcuts(keys: { action: string; key: string; control: boolean; meta: boolean; alt: boolean; shift: boolean }[]): Promise<void>;
  getVersion(): Promise<string>;
  bringToFront(): Promise<void>;
  chooseWorkspace(): Promise<string | null>;
  launchSession(agent: string, repoPath: string, model?: string): Promise<unknown>;
  stopSession(sessionId: string): Promise<unknown>;
  restartToUpdate(): Promise<boolean>;
  getLoginItem(): Promise<boolean>;
  setLoginItem(enabled: boolean): Promise<boolean>;
  cliStatus(): Promise<CliStatus>;
  installCli(): Promise<CliStatus>;
  openSpotify(uri?: string): Promise<boolean>;
  browser: DesktopBrowserApi;
}

const desktop: DesktopApi = Object.freeze({
  setAppearance: (theme: 'light' | 'dark'): Promise<void> => ipcRenderer.invoke('desktop:set-appearance', theme),
  setShortcuts: (keys: unknown): Promise<void> => ipcRenderer.invoke('desktop:set-shortcuts', keys),
  getVersion: (): Promise<string> => ipcRenderer.invoke('desktop:get-version'),
  bringToFront: (): Promise<void> => ipcRenderer.invoke('desktop:bring-to-front'),
  chooseWorkspace: (): Promise<string | null> => ipcRenderer.invoke('desktop:choose-workspace'),
  launchSession: (agent: string, repoPath: string, model?: string): Promise<unknown> =>
    ipcRenderer.invoke('desktop:launch-session', agent, repoPath, model),
  stopSession: (sessionId: string): Promise<unknown> =>
    ipcRenderer.invoke('desktop:stop-session', sessionId),
  restartToUpdate: (): Promise<boolean> => ipcRenderer.invoke('desktop:restart-to-update'),
  getLoginItem: (): Promise<boolean> => ipcRenderer.invoke('desktop:get-login-item'),
  setLoginItem: (enabled: boolean): Promise<boolean> => ipcRenderer.invoke('desktop:set-login-item', enabled),
  cliStatus: (): Promise<CliStatus> => ipcRenderer.invoke('desktop:cli-status'),
  installCli: (): Promise<CliStatus> => ipcRenderer.invoke('desktop:install-cli'),
  openSpotify: (uri?: string): Promise<boolean> => ipcRenderer.invoke('desktop:open-spotify', uri ?? 'spotify:'),
  browser: Object.freeze({
    open: (opts: { paneId?: string; workspaceKey: string; profileId?: string; url: string; bounds: BrowserBounds }) => ipcRenderer.invoke('desktop:browser-open', opts),
    navigate: (url: string, paneId?: string) => ipcRenderer.invoke('desktop:browser-navigate', url, paneId),
    setBounds: (bounds: BrowserBounds, paneId?: string) => ipcRenderer.invoke('desktop:browser-bounds', bounds, paneId),
    setAnnotate: (enabled: boolean, paneId: string, colors?: Record<string, string>) => ipcRenderer.invoke('desktop:browser-annotate', enabled, paneId, colors),
    annotations: (paneId: string) => ipcRenderer.invoke('desktop:browser-annotations', paneId),
    updateAnnotation: (paneId: string, id: string, note: string) => ipcRenderer.invoke('desktop:browser-annotation-update', paneId, id, note),
    removeAnnotation: (paneId: string, id: string) => ipcRenderer.invoke('desktop:browser-annotation-remove', paneId, id),
    clearAnnotations: (paneId: string) => ipcRenderer.invoke('desktop:browser-annotation-clear', paneId),
    close: (paneId?: string) => ipcRenderer.invoke('desktop:browser-close', paneId),
    setVisible: (visible: boolean, paneId?: string) => ipcRenderer.invoke('desktop:browser-visible', visible, paneId),
    state: (paneId?: string) => ipcRenderer.invoke('desktop:browser-state', paneId),
    history: (action: 'back' | 'forward' | 'reload' | 'stop', paneId?: string) => ipcRenderer.invoke('desktop:browser-history', action, paneId),
    proof: (action: 'text' | 'screenshot', paneId: string) => ipcRenderer.invoke('desktop:browser-proof', action, paneId),
    act: (job: Record<string, unknown>, paneId: string) => ipcRenderer.invoke('desktop:browser-act', job, paneId),
    find: (paneId: string, query: string, forward?: boolean, next?: boolean) => ipcRenderer.invoke('desktop:browser-find', paneId, query, forward, next),
    stopFind: (paneId: string) => ipcRenderer.invoke('desktop:browser-find-stop', paneId),
    zoom: (paneId: string, direction: 'in' | 'out' | 'reset') => ipcRenderer.invoke('desktop:browser-zoom', paneId, direction),
    print: (paneId: string) => ipcRenderer.invoke('desktop:browser-print', paneId),
    devTools: (paneId: string) => ipcRenderer.invoke('desktop:browser-devtools', paneId),
    downloads: (profileId?: string) => ipcRenderer.invoke('desktop:browser-downloads', profileId),
    cancelDownload: (id: string, profileId?: string) => ipcRenderer.invoke('desktop:browser-download-cancel', id, profileId),
    openDownload: (id: string, profileId?: string) => ipcRenderer.invoke('desktop:browser-download-open', id, profileId),
    showDownload: (id: string, profileId?: string) => ipcRenderer.invoke('desktop:browser-download-show', id, profileId),
    clearFinishedDownloads: (profileId?: string) => ipcRenderer.invoke('desktop:browser-download-clear', profileId),
    clearData: (options: { since: number; cookies: boolean; cache: boolean }, profileId?: string) => ipcRenderer.invoke('desktop:browser-clear-data', options, profileId),
    openExternal: (url: string) => ipcRenderer.invoke('desktop:browser-external', url),
  }),
});
contextBridge.exposeInMainWorld('noyceDesktop', desktop);

// Two seconds after a sign of typing, and while it goes on every two seconds, so that unsent text is
// on the disk even if the app is killed (typed-text.ts). A send by key or click counts too: the text
// it cleared must not come back.
let telling = false;
const typed = (): void => {
  if (telling) return;
  telling = true;
  setTimeout(() => { telling = false; ipcRenderer.send('desktop:typed'); }, 2000);
};
for (const sign of ['input', 'keyup', 'pointerup']) window.addEventListener(sign, typed, { capture: true, passive: true });

window.addEventListener('DOMContentLoaded', () => {
  // The app's own title bar is the drag region; these classes let it make room for the
  // native window buttons (right on Windows and Linux, traffic lights on the left on macOS).
  document.documentElement.classList.add('gc-desktop', `gc-desktop-${process.platform}`);
  ipcRenderer.on('desktop:fullscreen', (_event, on: unknown) => { document.documentElement.classList.toggle('gc-desktop-fullscreen', on === true); });
  const media=matchMedia('(prefers-color-scheme: dark)');
  const sync=(): void => {const theme=document.documentElement.dataset.theme;void desktop.setAppearance(theme === 'dark' || (theme !== 'light' && media.matches) ? 'dark' : 'light').catch(()=>{});};
  new MutationObserver(sync).observe(document.documentElement,{attributes:true,attributeFilter:['data-theme']});
  media.addEventListener('change',sync);sync();
});
