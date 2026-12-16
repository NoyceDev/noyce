import { app, BrowserWindow, clipboard, dialog, Menu, session, shell } from 'electron';
import { randomUUID } from 'node:crypto';
import * as path from 'node:path';
import { CookieClock, DEFAULT_BROWSER_PROFILE_ID, DownloadList, JsonFile, PermissionStore, ZoomStore, normalizeBrowserProfileId, partitionForProfile, type MenuItem } from './browser-profile';
import type { BrowserHooks } from './browser';

export interface BrowserProfile {
  profileId: string;
  partition: string;
  hooks: BrowserHooks;
  downloads: DownloadList;
  cancelDownload(id: string): void;
  openDownload(id: string): Promise<void>;
  showDownload(id: string): void;
  clearData(options: { since: number; cookies: boolean; cache: boolean }): Promise<void>;
}

const READABLE_PERMISSION: Record<string, string> = {
  media: 'use your camera or microphone',
  geolocation: 'know your location',
  notifications: 'show notifications',
  'clipboard-read': 'read your clipboard',
};

/** Sets up one profile-isolated persistent browsing partition: permissions, downloads, cookie tracking, zoom and menus. */
export function configureBrowserProfile(getWindow: () => BrowserWindow | null, profileId: string = DEFAULT_BROWSER_PROFILE_ID): BrowserProfile {
  const safeId = normalizeBrowserProfileId(profileId);
  const partition = partitionForProfile(safeId);
  const folder = path.join(app.getPath('userData'), 'browser-profiles', safeId);
  const ses = session.fromPartition(partition);
  const zoom = new ZoomStore(new JsonFile(path.join(folder, 'zoom.json'), () => ({})));
  const permissions = new PermissionStore(new JsonFile(path.join(folder, 'permissions.json'), () => ({})));
  const clock = new CookieClock(new JsonFile(path.join(folder, 'cookies-seen.json'), () => ({})));
  const downloads = new DownloadList();
  const items = new Map<string, Electron.DownloadItem>();

  const decide = async (origin: string, permission: string): Promise<boolean> => {
    const known = permissions.check(origin, permission);
    if (known !== 'ask') return known === 'allow';
    const parent = getWindow();
    const options: Electron.MessageBoxOptions = {
      type: 'question', buttons: ['Allow', 'Block'], defaultId: 1, cancelId: 1,
      title: 'Site permission', message: `Allow ${origin} to ${READABLE_PERMISSION[permission] ?? 'use this feature'}?`,
      detail: 'Noyce remembers your choice for this site. Agents cannot see or change it.',
    };
    const { response } = parent && !parent.isDestroyed() ? await dialog.showMessageBox(parent, options) : await dialog.showMessageBox(options);
    permissions.remember(origin, permission, response === 0 ? 'allow' : 'deny');
    return response === 0;
  };
  ses.setPermissionCheckHandler((_contents, permission, origin) => permissions.check(origin, permission) === 'allow');
  ses.setPermissionRequestHandler((_contents, permission, callback, details) => {
    const origin = (() => { try { return new URL(details.requestingUrl).origin; } catch { return ''; } })();
    void decide(origin, permission).then(callback, () => callback(false));
  });

  ses.cookies.on('changed', (_event, cookie, _cause, removed) => {
    if (removed) clock.forget(CookieClock.key(cookie)); else clock.note(CookieClock.key(cookie), Date.now());
  });
  app.once('before-quit', () => clock.flush());

  ses.on('will-download', (event, item) => {
    const parent = getWindow();
    if (!parent || parent.isDestroyed()) { event.preventDefault(); return; }
    const destination = dialog.showSaveDialogSync(parent, {
      title: 'Save download',
      defaultPath: path.join(app.getPath('downloads'), path.basename(item.getFilename())),
    });
    if (!destination) { event.preventDefault(); return; }
    item.setSavePath(destination);
    const id = randomUUID();
    items.set(id, item);
    downloads.add({ id, name: path.basename(destination), path: destination, total: item.getTotalBytes(), time: Date.now() });
    item.on('updated', () => downloads.update(id, { received: item.getReceivedBytes(), total: item.getTotalBytes() }));
    item.once('done', (_done, state) => {
      items.delete(id);
      downloads.update(id, { state: state === 'completed' ? 'completed' : state === 'cancelled' ? 'cancelled' : 'interrupted', received: item.getReceivedBytes() });
    });
  });

  const hooks: BrowserHooks = {
    zoom,
    writeClipboard: (text) => clipboard.writeText(text),
    popupMenu: (menuItems: MenuItem[]) => new Promise((resolve) => {
      let chosen: string | null = null;
      const menu = Menu.buildFromTemplate(menuItems.map((item) => item.type === 'separator' ? { type: 'separator' as const }
        : item.role ? { label: item.label, role: item.role, enabled: item.enabled }
          : { label: item.label, enabled: item.enabled, click: () => { chosen = item.action ?? null; } }));
      const parent = getWindow();
      menu.popup({ window: parent && !parent.isDestroyed() ? parent : undefined, callback: () => resolve(chosen) });
    }),
  };

  const known = (id: string) => downloads.get(id);
  return {
    profileId: safeId, partition, hooks, downloads,
    cancelDownload: (id) => { items.get(id)?.cancel(); },
    openDownload: async (id) => {
      const entry = known(id);
      if (!entry || entry.state !== 'completed') throw new Error('Could not open the file because the download has not finished. Wait for it to complete, then try again.');
      const problem = await shell.openPath(entry.path);
      if (problem) throw new Error('Could not open the file because it was moved, deleted or has no app to open it. Use Show in folder to find it.');
    },
    showDownload: (id) => { const entry = known(id); if (entry) shell.showItemInFolder(entry.path); },
    clearData: async ({ since, cookies, cache }) => {
      if (cookies) {
        if (since <= 0) {
          await ses.clearData({ dataTypes: ['cookies', 'localStorage', 'indexedDB', 'serviceWorkers', 'webSQL', 'fileSystems'] });
        } else {
          const doomed = new Set(clock.since(since));
          for (const cookie of await ses.cookies.get({})) {
            if (!doomed.has(CookieClock.key(cookie))) continue;
            const host = (cookie.domain ?? '').replace(/^\./, '');
            if (host) await ses.cookies.remove(`${cookie.secure ? 'https' : 'http'}://${host}${cookie.path ?? '/'}`, cookie.name);
          }
        }
      }
      // Cached files carry no creation time, so any range clears the whole cache; it only costs a slower next load.
      if (cache) await ses.clearCache();
    },
  };
}
