import type { IpcMain, IpcMainEvent, Session } from 'electron';

/**
 * Puts what the console stored on the disk soon after the person typed. Unsent messages are saved
 * on every key, but Chromium writes them out much later, so an app that is killed would lose them.
 * The preload script says when something was typed; it says nothing about what.
 */
export function keepTypedText(ipc: Pick<IpcMain, 'on'>, stored: Pick<Session, 'flushStorageData'>, fromConsole: (event: IpcMainEvent) => boolean): void {
  ipc.on('desktop:typed', event => { if (fromConsole(event)) stored.flushStorageData(); });
}
