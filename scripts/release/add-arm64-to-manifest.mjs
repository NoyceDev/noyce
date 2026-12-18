#!/usr/bin/env node
// Add the Windows on ARM installer to a prepared update manifest.
//
// Noyce-Setup-arm64.exe is built natively in CI (ci.yml package=true, windows-11-arm).
// prepare-windows-release.mjs downloads it into the assets directory and runs this after
// prepare-update-manifest.mjs; then sign the manifest with sign-update-manifest.mjs: the new entry
// and the version signature are only trusted once signed.
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync, renameSync, rmSync } from 'node:fs';
import path from 'node:path';

try {
  const [assetsDirectory, manifestPath] = process.argv.slice(2);
  if (!assetsDirectory || !manifestPath || process.argv.length !== 4) throw new Error('Usage: node scripts/release/add-arm64-to-manifest.mjs <assets-directory> <latest.json>');
  const { version } = JSON.parse(readFileSync(new URL('../../web/package.json', import.meta.url), 'utf8'));
  const { releasesRepository } = JSON.parse(readFileSync(new URL('../../web/branding.json', import.meta.url), 'utf8'));
  const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
  if (manifest.version !== version) throw new Error(`The manifest is for ${manifest.version}, not ${version}.`);
  const name = 'Noyce-Setup-arm64.exe';
  const bytes = readFileSync(path.join(assetsDirectory, name));
  if (bytes.length < 2 || bytes.subarray(0, 2).toString() !== 'MZ') throw new Error('Expected a packaged Windows installer.');
  manifest.platforms['win32-arm64'] = {
    url: `${releasesRepository.replace(/\/$/, '')}/releases/download/v${version}/${name}`,
    sha256: createHash('sha256').update(bytes).digest('hex'),
    file_name: name,
  };
  // Every entry changes the signed content: drop the old signatures so nothing ships half-signed.
  delete manifest.version_signature;
  for (const asset of Object.values(manifest.platforms)) { delete asset.signature; delete asset.asset_signature; }
  const temporary = `${manifestPath}.arm64-part`;
  // Only ever a partial write: a killed run leaves it, and the exclusive write below would stop on it.
  rmSync(temporary, { force: true });
  writeFileSync(temporary, JSON.stringify(manifest, null, 2) + '\n', { flag: 'wx' });
  renameSync(temporary, manifestPath);
  console.log(`Added win32-arm64 to the v${version} manifest. Sign it again before publishing.`);
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
