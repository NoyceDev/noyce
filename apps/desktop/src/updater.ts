import { spawn, type SpawnOptions } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

export interface DesktopUpdateStatus {
  state: string;
  available_version: string | null;
  downloaded_path: string | null;
  sha256: string | null;
  auto_update_enabled: boolean;
}

const ALLOWED_INSTALLER_EXTENSIONS = new Set([
  '.exe',
  '.msi',
  '.zip',
  '.dmg',
  '.deb',
  '.rpm',
  '.appimage',
]);

/** The part of a spawned child process the installer launch relies on. */
export interface InstallerChild {
  once(event: 'spawn', listener: () => void): unknown;
  once(event: 'error', listener: (error: Error) => void): unknown;
  on(event: 'error', listener: (error: Error) => void): unknown;
  unref(): void;
}

export type InstallerSpawner = (
  command: string,
  args: readonly string[],
  options: SpawnOptions,
) => InstallerChild;

/** Outcome of starting the installer: launched, or the reason it could not start. */
export type InstallerLaunch = { launched: true } | { launched: false; reason: string };

export function parseUpdateStatus(raw: unknown): DesktopUpdateStatus | null {
  if (!raw || typeof raw !== 'object') return null;
  const record = raw as Record<string, unknown>;
  if (typeof record.state !== 'string') return null;
  return {
    state: record.state,
    available_version: typeof record.available_version === 'string' ? record.available_version : null,
    downloaded_path: typeof record.downloaded_path === 'string' ? record.downloaded_path : null,
    sha256: typeof record.sha256 === 'string' ? record.sha256 : null,
    auto_update_enabled: record.auto_update_enabled !== false,
  };
}

export function verifyStagedInstaller(
  status: DesktopUpdateStatus | null,
  updatesRoot: string,
): string | null {
  if (!status || status.state !== 'ready' || !status.downloaded_path || !status.sha256) {
    return null;
  }
  const expectedHash = status.sha256.trim().toLowerCase();
  if (!/^[0-9a-f]{64}$/.test(expectedHash)) return null;

  try {
    const rootReal = fs.realpathSync(updatesRoot);
    const fileReal = fs.realpathSync(status.downloaded_path);
    const rel = path.relative(rootReal, fileReal);
    if (!rel || rel.startsWith('..') || path.isAbsolute(rel)) return null;
    if (!ALLOWED_INSTALLER_EXTENSIONS.has(path.extname(fileReal).toLowerCase())) return null;
    if (!fs.statSync(fileReal).isFile()) return null;

    const actualHash = crypto.createHash('sha256').update(fs.readFileSync(fileReal)).digest('hex');
    if (actualHash !== expectedHash) return null;
    return fileReal;
  } catch {
    return null;
  }
}

/**
 * Arguments for the staged installer. The Windows setup (Inno Setup) runs without questions,
 * shows its progress, closes Noyce if it still holds files, never restarts Windows, and starts
 * Noyce again when it finishes (/RELAUNCH). Other installers are opened as they are.
 */
export function installerArguments(stagedPath: string, platform: NodeJS.Platform = process.platform): string[] {
  if (platform === 'win32' && path.extname(stagedPath).toLowerCase() === '.exe') {
    return ['/SILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/RELAUNCH'];
  }
  return [];
}

/**
 * Starts the verified installer and resolves once the operating system has
 * either started it ('spawn') or refused it ('error', for example a missing
 * file, antivirus removal or access denied). Node reports those failures
 * asynchronously, so a caller that quits Noyce must wait for this promise.
 */
export function launchVerifiedInstaller(
  stagedPath: string,
  spawner: InstallerSpawner = (cmd, args, opts) => spawn(cmd, [...args], opts),
  platform: NodeJS.Platform = process.platform,
  timeoutMs = 15_000,
): Promise<InstallerLaunch> {
  return new Promise(resolve => {
    let settled = false;
    const finish = (result: InstallerLaunch) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve(result);
    };
    const timer = setTimeout(
      () => finish({ launched: false, reason: 'the operating system did not confirm that the installer started' }),
      timeoutMs,
    );
    let child: InstallerChild;
    try {
      child = spawner(stagedPath, installerArguments(stagedPath, platform), {
        detached: true,
        stdio: 'ignore',
        windowsHide: false,
      });
    } catch (error) {
      finish({ launched: false, reason: describeLaunchError(error) });
      return;
    }
    // Keep a listener for the child's lifetime so a late error is never an uncaught exception.
    child.on('error', () => undefined);
    child.once('error', error => finish({ launched: false, reason: describeLaunchError(error) }));
    child.once('spawn', () => {
      child.unref();
      finish({ launched: true });
    });
  });
}

function describeLaunchError(error: unknown): string {
  const code = (error as { code?: unknown } | null)?.code;
  if (code === 'ENOENT') return 'the downloaded installer file is missing';
  if (code === 'EACCES' || code === 'EPERM') return 'the operating system refused to run the installer';
  const message = error instanceof Error ? error.message : String(error);
  return message || 'the installer could not be started';
}
