// Plugins (Settings > Plugins): what the desktop says installed plugins add, the panel bridge
// that answers a sandboxed plugin panel's postMessage calls, and reading a plugin zip file.
import { useEffect, useState } from 'react';
import type { Change, Source } from './source';
import { applyPluginTheme, readPluginTheme } from '../../lib/theme';

export interface PluginThemeEntry { key: string; plugin: string; plugin_name: string; label: string; dark?: Record<string, string>; light?: Record<string, string> }
export interface PluginCommandEntry { plugin: string; name: string; description: string; prompt: string }
export interface PluginAgentEntry { plugin: string; id: string; label: string; agent: string; command_line: string; installed: boolean }
export interface PluginPanelEntry { key: string; plugin: string; plugin_name: string; id: string; title: string; url?: string; permissions: string[] }
export interface PluginContributions { themes: PluginThemeEntry[]; commands: PluginCommandEntry[]; agents: PluginAgentEntry[]; panels: PluginPanelEntry[] }

export interface InstalledPlugin {
  id: string; name: string; version: string; description: string; author: string;
  enabled: boolean; needs_review: boolean; active: boolean; problem: string | null;
  source: { kind: 'folder' | 'zip' | 'git'; label: string }; can_update: boolean; adds: string[];
}

export interface PluginReview {
  stage_id: string | null; id: string; name: string; version: string; description: string; author: string; source: string;
  installed_version: string | null; was_enabled: boolean;
  themes: string[]; commands: { name: string; description: string }[];
  agents: { label: string; command_line: string; resume_line: string | null; env: string[]; installed: boolean }[];
  panels: string[]; permissions: { id: string; text: string }[];
  mcp_servers?: { id: string; command_line: string; env: string[] }[];
}

export interface ManifestProblem { field: string; problem: string; fix: string }

export const NO_CONTRIBUTIONS: PluginContributions = { themes: [], commands: [], agents: [], panels: [] };

/** Fired after any plugin change, so the composer, themes and panels reload what plugins add. */
export const PLUGINS_CHANGED = 'noyce:plugins-changed';

export function pluginsChanged(): void {
  if (typeof window !== 'undefined') window.dispatchEvent(new Event(PLUGINS_CHANGED));
}

const list = <T,>(value: unknown): T[] => (Array.isArray(value) ? (value as T[]) : []);

/** What plugins that are on add. An older desktop without plugins answers with nothing. */
export async function loadContributions(source: Source): Promise<PluginContributions> {
  const r = await source.command({ type: 'plugin_contributions' }, 'plugin_contributions', 8000);
  return { themes: list(r.themes), commands: list(r.commands), agents: list(r.agents), panels: list(r.panels) };
}

/** What plugins add, reloaded when plugins change; empty while loading or when unavailable. */
export function usePluginContributions(source: Source): PluginContributions {
  const [value, setValue] = useState<PluginContributions>(NO_CONTRIBUTIONS);
  useEffect(() => {
    let live = true;
    const load = () => { loadContributions(source).then((c) => { if (live) setValue(c); }).catch(() => undefined); };
    load();
    window.addEventListener(PLUGINS_CHANGED, load);
    return () => { live = false; window.removeEventListener(PLUGINS_CHANGED, load); };
  }, [source]);
  return value;
}

/**
 * Keeps the chosen plugin theme in step with the desktop: a theme whose plugin was turned off or
 * removed goes back to Noyce's own colours, and an updated plugin's new colours apply.
 */
export function usePluginThemeSync(source: Source): void {
  useEffect(() => {
    let live = true;
    const sync = () => {
      const chosen = readPluginTheme();
      if (!chosen) return;
      loadContributions(source).then(({ themes }) => {
        if (!live) return;
        const now = themes.find((t) => t.key === chosen.key);
        if (!now) applyPluginTheme(null);
        else if (JSON.stringify([now.dark, now.light]) !== JSON.stringify([chosen.dark, chosen.light])) applyPluginTheme(now);
      }).catch(() => undefined);
    };
    sync();
    window.addEventListener(PLUGINS_CHANGED, sync);
    return () => { live = false; window.removeEventListener(PLUGINS_CHANGED, sync); };
  }, [source]);
}

/* ---------- The panel bridge ---------- */

/** Each panel method and the permission it needs. Nothing here writes or reads secrets. */
export const PANEL_METHODS: Record<string, string> = {
  'chat.get': 'chat.read',
  'chat.changes': 'chat.changes.read',
  'theme.get': 'theme.read',
};

const PERMISSION_WORDS: Record<string, string> = {
  'chat.read': "see the open chat's title, agent, state and project name",
  'chat.changes.read': 'see which files the open chat changed and how many lines',
  'theme.read': 'see your current colours',
};

/** What a panel can read, gathered by the pane that shows it. */
export interface PanelContext {
  chat(): { title: string; agent: string; project: string; state: string };
  changes(): Promise<Change[]>;
  theme(): { mode: 'dark' | 'light'; colors: Record<string, string> };
}

/** Largest request a panel may send, as JSON. */
export const MAX_PANEL_REQUEST = 2048;

/**
 * The answer to one message from a panel: null when it is not a panel call (ignored), else a reply.
 * Every call is checked against the permissions the person approved for this plugin.
 */
export async function answerPanel(data: unknown, granted: readonly string[], ctx: PanelContext): Promise<Record<string, unknown> | null> {
  if (!data || typeof data !== 'object' || Array.isArray(data)) return null;
  const msg = data as Record<string, unknown>;
  if (msg.noyce !== 1 || typeof msg.id !== 'number' || !Number.isInteger(msg.id) || msg.id < 1 || msg.id > 1e9) return null;
  const id = msg.id;
  const fail = (error: string) => ({ noyce: 1, id, ok: false, error });
  let size = Infinity;
  try { size = JSON.stringify(msg).length; } catch { /* not serialisable */ }
  if (size > MAX_PANEL_REQUEST) return fail('The request is too large.');
  const method = typeof msg.method === 'string' ? msg.method : '';
  const needs = Object.prototype.hasOwnProperty.call(PANEL_METHODS, method) ? PANEL_METHODS[method] : undefined;
  if (!needs) return fail(`Noyce has no method "${method.slice(0, 40)}". Methods: ${Object.keys(PANEL_METHODS).join(', ')}.`);
  if (!granted.includes(needs)) return fail(`This panel may not ${PERMISSION_WORDS[needs]}. Its manifest must list "${needs}" in permissions, and you approve it when you turn the plugin on.`);
  try {
    if (method === 'chat.get') return { noyce: 1, id, ok: true, result: ctx.chat() };
    if (method === 'theme.get') return { noyce: 1, id, ok: true, result: ctx.theme() };
    const changes = await ctx.changes();
    const files = changes.map((c) => ({ file: c.file, added: c.added, removed: c.removed }));
    return { noyce: 1, id, ok: true, result: { files, added: files.reduce((n, f) => n + f.added, 0), removed: files.reduce((n, f) => n + f.removed, 0) } };
  } catch (e) {
    return fail(`Noyce could not read that: ${e instanceof Error ? e.message : 'no answer'}.`);
  }
}

/* ---------- Reading a plugin zip file in the app ---------- */

export interface ZipFile { path: string; data: Uint8Array }

const ZIP_MAX_FILES = 200;
const ZIP_MAX_FILE = 1024 * 1024;
const ZIP_MAX_TOTAL = 2 * 1024 * 1024;

async function inflateRaw(bytes: Uint8Array, expected: number): Promise<Uint8Array> {
  const stream = new Blob([bytes as BlobPart]).stream().pipeThrough(new DecompressionStream('deflate-raw'));
  const reader = stream.getReader();
  const out = new Uint8Array(expected);
  let at = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    if (at + value.length > expected) { await reader.cancel(); throw new Error('A file in the zip is larger than it says.'); }
    out.set(value, at);
    at += value.length;
  }
  if (at !== expected) throw new Error('A file in the zip is damaged.');
  return out;
}

/**
 * The files in a zip (stored or deflated), with size limits checked before anything is unpacked.
 * Folders, macOS metadata and hidden files are skipped; the desktop checks every path again.
 */
export async function readZip(buffer: ArrayBuffer): Promise<ZipFile[]> {
  const bytes = new Uint8Array(buffer);
  const view = new DataView(buffer);
  const damaged = () => new Error('This is not a zip file Noyce can read. Zip the plugin folder again and choose the new file.');
  let end = -1;
  for (let i = bytes.length - 22; i >= Math.max(0, bytes.length - 65557); i--) {
    if (view.getUint32(i, true) === 0x06054b50) { end = i; break; }
  }
  if (end < 0) throw damaged();
  const count = view.getUint16(end + 10, true);
  let at = view.getUint32(end + 16, true);
  if (count > ZIP_MAX_FILES * 2) throw new Error(`The zip holds more than ${ZIP_MAX_FILES} files. Remove files the plugin does not need.`);
  const files: ZipFile[] = [];
  let total = 0;
  const decoder = new TextDecoder();
  for (let n = 0; n < count; n++) {
    if (at + 46 > bytes.length || view.getUint32(at, true) !== 0x02014b50) throw damaged();
    const flags = view.getUint16(at + 8, true);
    const method = view.getUint16(at + 10, true);
    const compressed = view.getUint32(at + 20, true);
    const size = view.getUint32(at + 24, true);
    const nameLength = view.getUint16(at + 28, true);
    const extraLength = view.getUint16(at + 30, true);
    const commentLength = view.getUint16(at + 32, true);
    const local = view.getUint32(at + 42, true);
    const path = decoder.decode(bytes.subarray(at + 46, at + 46 + nameLength));
    at += 46 + nameLength + extraLength + commentLength;
    if (path.endsWith('/') || path.startsWith('__MACOSX/') || path.split('/').some((part) => part.startsWith('.'))) continue;
    if (flags & 1) throw new Error('The zip is password protected. Zip the plugin folder without a password.');
    if (compressed === 0xffffffff || size === 0xffffffff) throw damaged();
    if (size > ZIP_MAX_FILE) throw new Error(`${path} is larger than 1 MB. Plugins hold small files only.`);
    total += size;
    if (total > ZIP_MAX_TOTAL) throw new Error('The plugin is larger than 2 MB in total. Remove files it does not need.');
    if (files.length >= ZIP_MAX_FILES) throw new Error(`The zip holds more than ${ZIP_MAX_FILES} files. Remove files the plugin does not need.`);
    if (local + 30 > bytes.length || view.getUint32(local, true) !== 0x04034b50) throw damaged();
    const start = local + 30 + view.getUint16(local + 26, true) + view.getUint16(local + 28, true);
    const raw = bytes.subarray(start, start + compressed);
    if (raw.length !== compressed) throw damaged();
    if (method === 0) {
      if (compressed !== size) throw damaged();
      files.push({ path, data: raw.slice() });
    } else if (method === 8) files.push({ path, data: await inflateRaw(raw, size) });
    else throw new Error(`${path} uses a zip compression Noyce cannot read. Zip the folder again with standard compression.`);
  }
  return files;
}

export function toBase64(data: Uint8Array): string {
  let binary = '';
  for (let i = 0; i < data.length; i += 0x8000) binary += String.fromCharCode(...data.subarray(i, i + 0x8000));
  return btoa(binary);
}
