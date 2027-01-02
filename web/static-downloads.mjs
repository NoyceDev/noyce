// What /downloads answers without running code. `next.config.mjs` hands the redirects to Next, so the
// host sends every installer and archive link to the GitHub release from its routing table. A route
// handler used to do this, and ran for every download link, every crawler that followed one and
// every unknown name. The checksums, notices, install scripts and the update manifest are files in
// public/downloads, and a name nothing here knows is the site's ordinary 404.
import { existsSync, readFileSync } from 'node:fs';

const json = (file) => JSON.parse(readFileSync(new URL(file, import.meta.url), 'utf8'));
const inPublic = (name) => existsSync(new URL(`./public/downloads/${name}`, import.meta.url));
// Release files the site holds itself: they are tracked, and small.
const SITE_FILE = /^(?:LICENSE|THIRD_PARTY_NOTICES\.html|SHA256SUMS(?:-v[\d.]+\.txt)?)$/;
// Command-line archives are named by the machine they run on.
const UNIX_TARGETS = 'darwin-aarch64|darwin-x86_64|linux-aarch64|linux-x86_64|linux-x86_64-musl';

/**
 * The `redirects()` entries for /downloads and /download, each a 302 to the release an asset is
 * published on. Platforms not built for this version yet keep serving their last release
 * (platform-versions.json). Redirects are matched before files, so the license, the notices and a
 * checksum list get one only when public/downloads does not hold the file (`served`), and the file
 * is sent otherwise. Installers and archives always get one: a deployment never carries them
 * (.vercelignore), whatever the checkout it is built from holds.
 */
export function downloadRedirects({
  version = json('./package.json').version,
  platforms = json('./platform-versions.json'),
  repository = json('./branding.json').releasesRepository,
  served = inPublic,
} = {}) {
  const unix = platforms.unix || version;
  const armCli = platforms.windowsArm64Cli || version;
  const assets = new Map([
    ...['Noyce-Setup.exe', 'Noyce-Setup-arm64.exe', `Noyce-win32-arm64-${version}.zip`, 'noyce.exe', 'LICENSE', 'THIRD_PARTY_NOTICES.html', `Noyce-v${version}-windows-x64.zip`,
      `noyce-android-${version}.apk`, `SHA256SUMS-v${version}.txt`, 'SHA256SUMS'].map((name) => [name, version]),
    [`Noyce-v${armCli}-windows-arm64-cli.zip`, armCli],
    ...[`Noyce-${unix}-arm64.dmg`, `Noyce-${unix}-x64.dmg`,
      `Noyce-darwin-arm64-${unix}.zip`, `Noyce-darwin-x64-${unix}.zip`,
      `Noyce-linux-x64-${unix}.zip`, `noyce-desktop_${unix}_amd64.deb`,
      `noyce-v${unix}-darwin-aarch64.tar.gz`, `noyce-v${unix}-darwin-x86_64.tar.gz`,
      `noyce-v${unix}-linux-aarch64.tar.gz`, `noyce-v${unix}-linux-x86_64.tar.gz`,
      `noyce-v${unix}-linux-x86_64-musl.tar.gz`, `SHA256SUMS-v${unix}.txt`].map((name) => [name, unix]),
    [`SHA256SUMS-v${armCli}.txt`, armCli],
  ]);
  const release = `${repository}/releases/download`;
  const to = (source, destination) => ({ source, destination, statusCode: 302 });
  // Any release but this one: this version's archives are the ones listed above, and a platform
  // still on its last release must not offer this version.
  const older = `:version((?!${version.replaceAll('.', '\\.')}-)\\d+\\.\\d+\\.\\d+)`;
  return [
    to('/download', `${release}/v${version}/Noyce-Setup.exe`),
    ...[...assets].filter(([name]) => !(SITE_FILE.test(name) && served(name))).map(([name, at]) => to(`/downloads/${name}`, `${release}/v${at}/${name}`)),
    // Command-line archives of any release: a desktop sets up an SSH machine with its own version,
    // which is not the newest once another release ships.
    to(`/downloads/noyce-v${older}-:target(${UNIX_TARGETS}).tar.gz`, `${release}/v:version/noyce-v:version-:target.tar.gz`),
    to(`/downloads/Noyce-v${older}-windows-:target([a-z0-9-]+).zip`, `${release}/v:version/Noyce-v:version-windows-:target.zip`),
  ];
}

/**
 * Throws unless public/downloads holds a signed update manifest. Every installed Noyce reads
 * /downloads/latest.json, and the file is git-ignored: a production site built from a checkout
 * without it, or with the unsigned one `prepare-windows-release.mjs` writes, would stop updates or
 * offer an unsigned one. The signatures themselves are checked by `finish-cross-platform-release.mjs`
 * and by each install.
 */
export function assertUpdateManifest(file = new URL('./public/downloads/latest.json', import.meta.url)) {
  const fix = 'Copy the signed latest.json of the current release into web/public/downloads, then deploy again.';
  let manifest;
  try {
    manifest = JSON.parse(readFileSync(file, 'utf8'));
  } catch {
    throw new Error(`web/public/downloads/latest.json is missing or is not JSON, so this site would serve no update manifest. ${fix}`);
  }
  if (!/^[0-9a-f]{128}$/i.test(String(manifest?.version_signature ?? '').trim())) {
    throw new Error(`web/public/downloads/latest.json is not signed (docs/release-signing.md). ${fix}`);
  }
}
