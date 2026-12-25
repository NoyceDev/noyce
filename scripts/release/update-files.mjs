// The files Noyce updates itself from, besides the Windows x64 setup and the phone's console: manifest key ->
// where the file is in the downloaded build artifacts, and its name in the release. The keys are the ones
// crates/daemon/src/update.rs (`update_target`) and the Android app ask for.
import path from 'node:path';

export function updateFiles(version) {
  const cli = (artifact, file) => [artifact, `noyce-v${version}-${file}.tar.gz`];
  return Object.fromEntries(Object.entries({
    'win32-arm64': ['desktop-windows-11-arm-arm64/inno/arm64', 'Noyce-Setup-arm64.exe'],
    'darwin-arm64': ['desktop-macos-15-arm64/zip/darwin/arm64', `Noyce-darwin-arm64-${version}.zip`],
    'darwin-x64': ['desktop-macos-15-intel-x64/zip/darwin/x64', `Noyce-darwin-x64-${version}.zip`],
    'linux-x64': ['desktop-ubuntu-22.04-x64/zip/linux/x64', `Noyce-linux-x64-${version}.zip`],
    'linux-x64-deb': ['desktop-ubuntu-22.04-x64/deb/x64', `noyce-desktop_${version}_amd64.deb`],
    'cli-win32-x64': ['release-windows-x64', `Noyce-v${version}-windows-x64.zip`],
    'cli-win32-arm64': ['cli-archive-win32-arm64', `Noyce-v${version}-windows-arm64-cli.zip`],
    'cli-darwin-arm64': cli('native-aarch64-apple-darwin', 'darwin-aarch64'),
    'cli-darwin-x64': cli('native-x86_64-apple-darwin', 'darwin-x86_64'),
    'cli-linux-arm64': cli('native-aarch64-unknown-linux-gnu', 'linux-aarch64'),
    'cli-linux-x64': cli('native-x86_64-unknown-linux-gnu', 'linux-x86_64'),
    'cli-linux-x64-musl': cli('cli-archive-linux-x64-musl', 'linux-x86_64-musl'),
  }).map(([key, [folder, name]]) => [key, { name, from: path.join(folder, name) }]));
}

/** The Android app, which is built on the owner's computer and not in CI. */
export const androidFile = (version) => `noyce-android-${version}.apk`;
