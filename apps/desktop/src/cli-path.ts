// Puts the bundled `noyce` command on PATH for terminals on macOS and Linux.
// Windows setup does this itself (the "addtopath" task), and the Debian package links /usr/bin/noyce.
import { execFile } from 'node:child_process';
import { lstat, mkdir, readlink, realpath, symlink, unlink } from 'node:fs/promises';
import * as path from 'node:path';

export interface CliStatus {
  /** False on Windows, where setup manages PATH. */
  supported: boolean;
  /** A `noyce` link on PATH already points at this app's binary. */
  installed: boolean;
  /** Where Noyce puts the link. */
  linkPath: string;
  /** Something else already sits at linkPath (another install, or a plain file). */
  other: string | null;
}

/** /usr/local/bin is on the default macOS PATH; ~/.local/bin is on PATH in most Linux login shells. */
export function cliLinkPath(platform: string, home: string): string | null {
  if (platform === 'darwin') return '/usr/local/bin/noyce';
  if (platform === 'linux') return path.join(home, '.local', 'bin', 'noyce');
  return null;
}

async function sameFile(a: string, b: string): Promise<boolean> {
  try { return (await realpath(a)) === (await realpath(b)); } catch { return false; }
}

export async function cliStatus(platform: string, home: string, binary: string): Promise<CliStatus> {
  const linkPath = cliLinkPath(platform, home);
  if (!linkPath) return { supported: false, installed: false, linkPath: '', other: null };
  // The deb's /usr/bin/noyce counts too.
  for (const candidate of [linkPath, '/usr/bin/noyce', '/usr/local/bin/noyce']) {
    if (await sameFile(candidate, binary)) return { supported: true, installed: true, linkPath: candidate, other: null };
  }
  let other: string | null = null;
  try {
    const info = await lstat(linkPath);
    other = info.isSymbolicLink() ? await readlink(linkPath) : linkPath;
  } catch { /* nothing there */ }
  return { supported: true, installed: false, linkPath, other };
}

/** AppleScript string literal for a path, so `quoted form of` can shell-quote it. */
export function appleScriptString(value: string): string {
  return `"${value.replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"`;
}

export function adminLinkScript(binary: string, linkPath: string): string {
  const dir = path.posix.dirname(linkPath);
  return `do shell script "mkdir -p " & quoted form of ${appleScriptString(dir)} & " && ln -sfn " & quoted form of ${appleScriptString(binary)} & " " & quoted form of ${appleScriptString(linkPath)} with prompt "Noyce wants to add the noyce command to ${dir} so you can run it in Terminal." with administrator privileges`;
}

export type RunAdmin = (script: string) => Promise<void>;

export const runOsascript: RunAdmin = (script) => new Promise((resolve, reject) => {
  execFile('osascript', ['-e', script], (error, _stdout, stderr) => {
    if (!error) { resolve(); return; }
    reject(new Error(/-128|cancel/i.test(String(stderr)) ? 'You cancelled the password prompt, so the noyce command was not added.' : `macOS refused to create the link: ${String(stderr).trim() || error.message}.`));
  });
});

/**
 * Links linkPath to the bundled binary. Replaces an existing symlink (an older or moved install),
 * but never a plain file, which is someone else's `noyce`.
 */
export async function installCli(platform: string, home: string, binary: string, runAdmin: RunAdmin = runOsascript): Promise<CliStatus> {
  const before = await cliStatus(platform, home, binary);
  if (!before.supported || before.installed) return before;
  const { linkPath } = before;
  try {
    const info = await lstat(linkPath).catch(() => null);
    if (info && !info.isSymbolicLink()) {
      throw Object.assign(new Error(`${linkPath} is another program, not a link, so Noyce left it alone. Remove or rename it, then try again.`), { code: 'NOYCE_OTHER' });
    }
    await mkdir(path.dirname(linkPath), { recursive: true });
    if (info) await unlink(linkPath);
    await symlink(binary, linkPath);
  } catch (error) {
    const code = (error as NodeJS.ErrnoException).code;
    if (code === 'NOYCE_OTHER') throw error;
    if (platform === 'darwin' && (code === 'EACCES' || code === 'EPERM')) {
      await runAdmin(adminLinkScript(binary, linkPath));
    } else {
      throw new Error(`Could not create ${linkPath}: ${(error as Error).message}`, { cause: error });
    }
  }
  const after = await cliStatus(platform, home, binary);
  if (!after.installed) throw new Error(`The link at ${linkPath} does not point at Noyce. Check the folder's permissions, then try again.`);
  return after;
}
