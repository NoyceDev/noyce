const path = require('node:path');
const { FusesPlugin } = require('@electron-forge/plugin-fuses');
const { FuseV1Options, FuseVersion } = require('@electron/fuses');
const { MakerBase } = require('@electron-forge/maker-base');
const { buildInstaller } = require('./installer/windows/inno.cjs');
const { version } = require('./package.json');

// Windows setup wizard (Inno Setup 6): out/make/inno/x64/Noyce-Setup.exe, or out/make/inno/arm64/Noyce-Setup-arm64.exe
// for Windows on ARM. See installer/windows/noyce.iss.
class MakerInno extends MakerBase {
  name = 'inno';
  defaultPlatforms = ['win32'];
  isSupportedOnCurrentPlatform() { return process.platform === 'win32'; }
  async make({ dir, makeDir, packageJSON, targetArch }) {
    if (targetArch !== 'x64' && targetArch !== 'arm64') throw new Error(`The Windows installer is built for x64 or arm64, not ${targetArch}.`);
    return [buildInstaller({ sourceDir: dir, outputDir: path.join(makeDir, 'inno', targetArch), version: packageJSON.version, arch: targetArch })];
  }
}

// Linux packages: a desktop entry named Noyce (StartupWMClass=Noyce matches the window, so the dock
// groups it) in the Development category, with the mark in every hicolor size.
const icons = path.join(__dirname, '../../web/public/icons');
const linuxOptions = {
  productName: 'Noyce',
  genericName: 'Agentic Development Environment',
  description: 'Noyce, the open-source Agentic Development Environment',
  homepage: 'https://noyce.dev',
  categories: ['Development'],
  icon: {
    ...Object.fromEntries([16, 24, 32, 48, 64, 128, 256, 512].map(size => [`${size}x${size}`, path.join(icons, `noyce-${size}.png`)])),
    scalable: path.join(__dirname, '../../web/public/noyce-mark.svg'),
  },
};

// macOS disk image: Noyce on the left, Applications on the right, on the installer artwork.
const dmgConfig = {
  title: `Noyce ${version}`,
  background: path.join(__dirname, 'installer', 'macos', 'dmg-background.png'),
  icon: path.join(__dirname, '../../web/public/icons/noyce.icns'),
  iconSize: 96,
  format: 'UDZO',
  contents: opts => [
    { x: 140, y: 190, type: 'file', path: opts.appPath },
    { x: 400, y: 190, type: 'link', path: '/Applications' },
  ],
  additionalDMGOptions: { window: { size: { width: 540, height: 380 } } },
};

module.exports = {
  packagerConfig: {
    name: 'Noyce',
    executableName: 'noyce-desktop',
    icon: path.join(__dirname, process.platform === 'darwin'
      ? '../../web/public/icons/noyce.icns'
      : process.platform === 'linux'
        ? '../../web/public/icons/noyce-512.png'
        : '../../scripts/noyce.ico'),
    appBundleId: 'app.gnomcode.desktop',
    asar: true,
    extraResource: [
      path.join(__dirname, 'staging', 'bin'),
      path.join(__dirname, 'staging', 'LICENSE'),
      path.join(__dirname, 'staging', 'THIRD_PARTY_NOTICES.html'),
      path.join(__dirname, 'staging', 'DESKTOP_THIRD_PARTY_NOTICES.html'),
      path.join(__dirname, 'staging', 'ELECTRON_LICENSE.txt'),
      path.join(__dirname, 'staging', 'CHROMIUM_LICENSES.html'),
      path.join(__dirname, '../../scripts/noyce.ico'),
      path.join(__dirname, '../../scripts/noyce-tray.ico'),
      path.join(__dirname, '../../scripts/tray-badges'),
      path.join(__dirname, '../../scripts/noyce-trayTemplate.png'),
      path.join(__dirname, '../../scripts/noyce-trayTemplate@2x.png'),
      path.join(__dirname, '../../web/public/icons/noyce-64.png'),
    ],
    ignore: file => Boolean(file && file !== '/package.json' && file !== '/dist' && !file.startsWith('/dist/') && file !== '/node_modules' && !file.startsWith('/node_modules/')),
  },
  makers: [
    new MakerInno(),
    { name: '@electron-forge/maker-dmg', platforms: ['darwin'], config: dmgConfig },
    { name: '@electron-forge/maker-zip', platforms: ['win32', 'darwin', 'linux'] },
    { name: '@electron-forge/maker-deb', platforms: ['linux'], config: { options: { ...linuxOptions, section: 'devel', scripts: {
      postinst: path.join(__dirname, 'installer', 'linux', 'postinst'),
      prerm: path.join(__dirname, 'installer', 'linux', 'prerm'),
    } } } },
    { name: '@electron-forge/maker-rpm', platforms: ['linux'], config: { options: { ...linuxOptions, license: 'Apache-2.0' } } },
  ],
  plugins: [new FusesPlugin({
    version: FuseVersion.V1,
    [FuseV1Options.RunAsNode]: false,
    [FuseV1Options.EnableNodeOptionsEnvironmentVariable]: false,
    [FuseV1Options.EnableNodeCliInspectArguments]: false,
    [FuseV1Options.OnlyLoadAppFromAsar]: true,
  })],
};
