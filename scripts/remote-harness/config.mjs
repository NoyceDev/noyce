// Shared settings for the Remote harness. Every port is off the defaults so the harness never
// clashes with a developer's own Supabase stack, relay or Noyce app.
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
export const harnessDir = path.dirname(fileURLToPath(import.meta.url));

export const SUPABASE_VERSION = '3.5.0';
export const ports = {
  api: Number(process.env.HARNESS_SB_API_PORT || 55421),
  db: Number(process.env.HARNESS_SB_DB_PORT || 55422),
  shadow: Number(process.env.HARNESS_SB_SHADOW_PORT || 55420),
  relay: Number(process.env.HARNESS_RELAY_PORT || 58787),
  console: Number(process.env.HARNESS_CONSOLE_PORT || 53100),
  daemon: Number(process.env.HARNESS_DAEMON_PORT || 57421),
  slowGit: Number(process.env.HARNESS_SLOW_GIT_PORT || 58900),
};
export const PROJECT_ID = 'noyce-remote-harness';
export const TEST_USER = { email: 'harness@noyce.test', password: 'harness-throwaway-password-1' };
// Host the services are reached at from the machine running the harness. The Android emulator
// reaches the same services at 10.0.2.2 (see android.mjs).
export const LOCAL_HOST = '127.0.0.1';
export const outDir = path.resolve(process.env.HARNESS_OUT || path.join(repoRoot, 'scripts', 'remote-harness', 'out'));
