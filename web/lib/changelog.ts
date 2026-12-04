import { readFileSync } from "node:fs";
import path from "node:path";

export type Release = { version: string; date: string; groups: Array<{ title: string; items: string[] }> };

// Read at build time from the repository CHANGELOG so the page and feed never drift from release notes.
export function parseChangelog(source: string): Release[] {
  const releases: Release[] = [];
  for (const line of source.split(/\r?\n/)) {
    const release = line.match(/^## (\d+\.\d+\.\d+)(?:\s+-\s+(\S+))?/);
    if (release) { releases.push({ version: release[1], date: release[2] ?? "", groups: [{ title: "", items: [] }] }); continue; }
    const current = releases[releases.length - 1];
    if (!current) continue;
    const group = line.match(/^###\s+(.+)/);
    if (group) { current.groups.push({ title: group[1].trim(), items: [] }); continue; }
    const item = line.match(/^\s*[-*]\s+(.+)/);
    if (item) current.groups[current.groups.length - 1].items.push(item[1].replace(/`([^`]+)`/g, "$1").replace(/\*\*([^*]+)\*\*/g, "$1").replace(/\[([^\]]+)\]\([^)]+\)/g, "$1"));
  }
  return releases.map(r => ({ ...r, groups: r.groups.filter(g => g.items.length) })).filter(r => r.groups.length);
}

export function loadReleases(): Release[] {
  try { return parseChangelog(readFileSync(path.join(process.cwd(), "..", "CHANGELOG.md"), "utf8")).slice(0, 12); }
  catch { return []; }
}
