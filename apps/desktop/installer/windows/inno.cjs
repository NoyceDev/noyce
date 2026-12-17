// Builds Noyce-Setup.exe (x64) or Noyce-Setup-arm64.exe (Windows on ARM) from a packaged Windows app with Inno Setup 6 (installer/windows/noyce.iss).
// Used by the Electron Forge maker in forge.config.cjs, so `npm run make` on Windows produces it.
const { execFileSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const repoRoot = path.resolve(__dirname, '../../../..');

/** ISCC.exe from INNO_SETUP_COMPILER, PATH, or Inno Setup 6's usual install folders. */
function findCompiler(env = process.env, exists = fs.existsSync) {
  const candidates = [];
  if (env.INNO_SETUP_COMPILER) candidates.push(env.INNO_SETUP_COMPILER);
  for (const dir of (env.PATH || env.Path || '').split(path.delimiter)) if (dir) candidates.push(path.join(dir, 'ISCC.exe'));
  for (const base of [env['ProgramFiles(x86)'], env.ProgramFiles, env.LOCALAPPDATA && path.join(env.LOCALAPPDATA, 'Programs')]) {
    if (base) candidates.push(path.join(base, 'Inno Setup 6', 'ISCC.exe'));
  }
  const found = candidates.find(candidate => exists(candidate));
  if (!found) {
    throw new Error('Inno Setup 6 was not found, so the Windows installer cannot be built. Install Inno Setup 6 from https://jrsoftware.org/isinfo.php, or set INNO_SETUP_COMPILER to the full path of ISCC.exe, then run the build again.');
  }
  return found;
}

/** The ISCC command line for a packaged app folder. */
function compilerArguments({ sourceDir, outputDir, version, arch = 'x64' }) {
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`Version ${version} is not in x.y.z form, which the Windows installer needs.`);
  if (!['x64', 'arm64'].includes(arch)) throw new Error(`The Windows installer is built for x64 or arm64, not ${arch}.`);
  return [
    '/Q',
    `/DAppVersion=${version}`,
    `/DArch=${arch}`,
    `/DSourceDir=${sourceDir}`,
    `/DRepoRoot=${repoRoot}`,
    `/DOutputDir=${outputDir}`,
    path.join(__dirname, 'noyce.iss'),
  ];
}

/** The setup file name for an architecture. */
function installerName(arch = 'x64') {
  return arch === 'arm64' ? 'Noyce-Setup-arm64.exe' : 'Noyce-Setup.exe';
}

function buildInstaller({ sourceDir, outputDir, version, arch = 'x64', compiler = findCompiler() }) {
  if (!fs.existsSync(path.join(sourceDir, 'noyce-desktop.exe'))) {
    throw new Error(`${sourceDir} does not contain noyce-desktop.exe. Run electron-forge package for win32 first.`);
  }
  fs.mkdirSync(outputDir, { recursive: true });
  const output = path.join(outputDir, installerName(arch));
  fs.rmSync(output, { force: true });
  execFileSync(compiler, compilerArguments({ sourceDir, outputDir, version, arch }), { stdio: 'inherit' });
  if (!fs.existsSync(output)) throw new Error(`Inno Setup finished without writing ${installerName(arch)}.`);
  return output;
}

module.exports = { buildInstaller, compilerArguments, findCompiler, installerName };
