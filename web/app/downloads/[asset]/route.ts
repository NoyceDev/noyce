import packageInfo from '../../../package.json';
import branding from '../../../branding.json';
import platformVersions from '../../../platform-versions.json';
const { version } = packageInfo;
// Each asset name maps to the release it is published on: platforms not built for this version yet
// keep serving their last release (platform-versions.json).
const unix = platformVersions.unix || version;
const armCli = platformVersions.windowsArm64Cli || version;
const assets = new Map<string, string>([
  ...['Noyce-Setup.exe', 'Noyce-Setup-arm64.exe', `Noyce-win32-arm64-${version}.zip`, 'noyce.exe', 'LICENSE', 'THIRD_PARTY_NOTICES.html', `Noyce-v${version}-windows-x64.zip`,
    `noyce-android-${version}.apk`, `SHA256SUMS-v${version}.txt`, 'SHA256SUMS'].map((name) => [name, version] as const),
  [`Noyce-v${armCli}-windows-arm64-cli.zip`, armCli],
  ...[`Noyce-${unix}-arm64.dmg`, `Noyce-${unix}-x64.dmg`,
    `Noyce-darwin-arm64-${unix}.zip`, `Noyce-darwin-x64-${unix}.zip`,
    `Noyce-linux-x64-${unix}.zip`, `noyce-desktop_${unix}_amd64.deb`,
    `noyce-v${unix}-darwin-aarch64.tar.gz`, `noyce-v${unix}-darwin-x86_64.tar.gz`,
    `noyce-v${unix}-linux-aarch64.tar.gz`, `noyce-v${unix}-linux-x86_64.tar.gz`,
    `noyce-v${unix}-linux-x86_64-musl.tar.gz`, `SHA256SUMS-v${unix}.txt`].map((name) => [name, unix] as const),
  [`SHA256SUMS-v${armCli}.txt`, armCli],
]);
// Command-line archives of any release: a desktop sets up an SSH machine with its own version,
// which is not the newest once another release ships.
const cliArchive = /^(?:noyce-v(\d+\.\d+\.\d+)-(?:darwin-(?:aarch64|x86_64)|linux-(?:aarch64|x86_64|x86_64-musl))\.tar\.gz|Noyce-v(\d+\.\d+\.\d+)-windows-[a-z0-9-]+\.zip)$/;
export async function GET(_request: Request, { params }: { params: Promise<{ asset: string }> }) {
  const { asset } = await params;
  // Manual release artifacts are available; never advertise an unsigned automatic update.
  if (asset === 'latest.json') return Response.json({ message: 'Automatic update unavailable. Download the current installer from /downloads.' }, { status: 503, headers: { 'Cache-Control': 'no-store' } });
  const match = cliArchive.exec(asset);
  const older = match?.[1] || match?.[2];
  const release = assets.get(asset) || (older !== version ? older : undefined);
  if (!release) return new Response('Release asset not found.', { status: 404 });
  return Response.redirect(`${branding.releasesRepository}/releases/download/v${release}/${asset}`, 302);
}
