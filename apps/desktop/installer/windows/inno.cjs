// Builds Noyce-Setup.exe from a packaged Windows app with Inno Setup 6 (installer/windows/noyce.iss).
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
function compilerArguments({ sourceDir, outputDir, version }) {
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`Version ${version} is not in x.y.z form, which the Windows installer needs.`);
  return [
    '/Q',
    `/DAppVersion=${version}`,
    `/DSourceDir=${sourceDir}`,
    `/DRepoRoot=${repoRoot}`,
    `/DOutputDir=${outputDir}`,
    path.join(__dirname, 'noyce.iss'),
  ];
}

function buildInstaller({ sourceDir, outputDir, version, compiler = findCompiler() }) {
  if (!fs.existsSync(path.join(sourceDir, 'noyce-desktop.exe'))) {
    throw new Error(`${sourceDir} does not contain noyce-desktop.exe. Run electron-forge package for win32 first.`);
  }
  fs.mkdirSync(outputDir, { recursive: true });
  const output = path.join(outputDir, 'Noyce-Setup.exe');
  fs.rmSync(output, { force: true });
  execFileSync(compiler, compilerArguments({ sourceDir, outputDir, version }), { stdio: 'inherit' });
  if (!fs.existsSync(output)) throw new Error('Inno Setup finished without writing Noyce-Setup.exe.');
  return output;
}

module.exports = { buildInstaller, compilerArguments, findCompiler };
