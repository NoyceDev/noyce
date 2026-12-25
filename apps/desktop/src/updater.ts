import { spawn, type ChildProcess, type SpawnOptions } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

export interface DesktopUpdateStatus {
  state: string;
  available_version: string | null;
  downloaded_path: string | null;
  sha256: string | null;
  auto_update_enabled: boolean;
  /** What the person has to do so that this copy can update: `password`, `move` or `access`. */
  needs: string | null;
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
    needs: typeof record.needs === 'string' ? record.needs : null,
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

/** What the update helper needs to know (`noyce update-install`, crates/daemon/src/update/install.rs). */
export function helperArguments(staged: string, status: DesktopUpdateStatus, from: string, appBinary: string, leaving: boolean): string[] {
  return ['update-install', '--package', staged, '--sha256', String(status.sha256), '--to', String(status.available_version), '--from', from, '--app-binary', appBinary, ...(leaving ? ['--quitting'] : [])];
}

/**
 * Starts the helper that replaces Noyce once it has quit, from a copy outside the app's own folder.
 * Resolves when the helper has everything ready, or with the reason why nothing was changed. The
 * helper takes the end of its input as the sign that Noyce has quit, so the pipe is left open.
 */
export function startUpdateHelper(binary: string, args: readonly string[], timeoutMs = 10 * 60_000,
  spawner: (command: string, args: readonly string[], options: SpawnOptions) => ChildProcess = (cmd, list, opts) => spawn(cmd, [...list], opts)): Promise<InstallerLaunch> {
  return new Promise(resolve => {
    let child: ChildProcess;
    const finish = (result: InstallerLaunch) => {
      clearTimeout(timer);
      if (!result.launched) { try { child?.kill(); } catch { /* it has ended */ } }
      resolve(result);
    };
    // Long, because a person may take their time over the system's password box.
    const timer = setTimeout(() => finish({ launched: false, reason: 'the update helper did not answer' }), timeoutMs);
    try {
      child = spawner(binary, args, { detached: true, stdio: ['pipe', 'pipe', 'ignore'], windowsHide: true });
    } catch (error) {
      finish({ launched: false, reason: describeLaunchError(error) });
      return;
    }
    let said = '';
    child.on('error', error => finish({ launched: false, reason: describeLaunchError(error) }));
    child.stdin?.on('error', () => undefined);
    child.stdout?.on('data', (chunk: Buffer) => {
      said += chunk.toString('utf8');
      const line = said.split(/\r?\n/)[0];
      if (!/\r?\n/.test(said)) return;
      if (line !== 'ready') { finish({ launched: false, reason: line || 'the update helper gave no reason' }); return; }
      child.unref();
      finish({ launched: true });
    });
    child.once('exit', () => finish({ launched: false, reason: said.trim() || 'the update helper stopped' }));
  });
}

function describeLaunchError(error: unknown): string {
  const code = (error as { code?: unknown } | null)?.code;
  if (code === 'ENOENT') return 'its helper program is missing';
  if (code === 'EACCES' || code === 'EPERM') return 'the operating system refused to run its helper program';
  const message = error instanceof Error ? error.message : String(error);
  return message || 'its helper program could not be started';
}
