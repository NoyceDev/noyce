#!/usr/bin/env node
// Add every other package Noyce updates itself from (update-files.mjs) to a prepared update manifest.
//
// prepare-windows-release.mjs downloads them into the assets directory and runs this after
// prepare-update-manifest.mjs; then sign the manifest with sign-update-manifest.mjs: the new entries
// and the version signature are only trusted once signed.
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync, renameSync, rmSync } from 'node:fs';
import path from 'node:path';
import { androidFile, updateFiles } from './update-files.mjs';

// How each kind of file starts; a page saved instead of a download must never be signed.
const STARTS = { '.exe': 'MZ', '.zip': 'PK', '.apk': 'PK', '.deb': '!<arch>', '.gz': '\x1f\x8b' };

try {
  const [assetsDirectory, manifestPath] = process.argv.slice(2);
  if (!assetsDirectory || !manifestPath || process.argv.length !== 4) throw new Error('Usage: node scripts/release/add-packages-to-manifest.mjs <assets-directory> <latest.json>');
  const { version } = JSON.parse(readFileSync(new URL('../../web/package.json', import.meta.url), 'utf8'));
  const { releasesRepository } = JSON.parse(readFileSync(new URL('../../web/branding.json', import.meta.url), 'utf8'));
  const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
  if (manifest.version !== version) throw new Error(`The manifest is for ${manifest.version}, not ${version}.`);
  const files = Object.entries(updateFiles(version)).map(([key, { name }]) => [key, name]);
  const apk = androidFile(version);
  if (existsSync(path.join(assetsDirectory, apk))) files.push(['android', apk]);
  else console.warn(`No ${apk}: Android phones will not be offered v${version}.`);
  for (const [key, name] of files) {
    const bytes = readFileSync(path.join(assetsDirectory, name));
    if (!bytes.subarray(0, 8).toString('latin1').startsWith(STARTS[path.extname(name)])) throw new Error(`${name} is not a ${path.extname(name)} file.`);
    manifest.platforms[key] = {
      url: `${releasesRepository.replace(/\/$/, '')}/releases/download/v${version}/${name}`,
      sha256: createHash('sha256').update(bytes).digest('hex'),
      file_name: name,
    };
  }
  // Every entry changes the signed content: drop the old signatures so nothing ships half-signed.
  delete manifest.version_signature;
  for (const asset of Object.values(manifest.platforms)) { delete asset.signature; delete asset.asset_signature; }
  const temporary = `${manifestPath}.packages-part`;
  // Only ever a partial write: a killed run leaves it, and the exclusive write below would stop on it.
  rmSync(temporary, { force: true });
  writeFileSync(temporary, JSON.stringify(manifest, null, 2) + '\n', { flag: 'wx' });
  renameSync(temporary, manifestPath);
  console.log(`Added ${files.map(([key]) => key).join(', ')} to the v${version} manifest. Sign it before publishing.`);
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
