const fs = require('node:fs');
const path = require('node:path');
const { createHash } = require('node:crypto');

function inspectReleaseInputs(staging, appVersion, workspaceVersion, platform, releaseBinary) {
  const errors = [];
  if (appVersion !== workspaceVersion) errors.push('Desktop version does not match the Rust workspace.');
  const binary = platform === 'win32' ? 'gnomcode.exe' : 'gnomcode';
  for (const name of ['LICENSE', 'THIRD_PARTY_NOTICES.html', 'DESKTOP_THIRD_PARTY_NOTICES.html', 'ELECTRON_LICENSE.txt', 'CHROMIUM_LICENSES.html', path.join('bin', binary)]) {
    try {
      const stat = fs.statSync(path.join(staging, name));
      if (!stat.isFile() || stat.size === 0) errors.push(`${name} must be a non-empty file.`);
    } catch { errors.push(`${name} is missing.`); }
  }
  try {
    if (/\bdraft\b/i.test(fs.readFileSync(path.join(staging, 'LICENSE'), 'utf8'))) errors.push('license is marked as a draft.');
  } catch { /* Missing license is already reported above. */ }
  if (releaseBinary) {
    try {
      const hash = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
      if (hash(releaseBinary) !== hash(path.join(staging, 'bin', binary))) errors.push('Staged daemon is stale. Copy the current release binary to staging/bin before packaging.');
    } catch { errors.push('Current release binary is missing. Build and stage it before packaging.'); }
  }
  return errors;
}

if (require.main === module) {
  const manifest = require('./package.json');
  const cargo = fs.readFileSync(path.join(__dirname, '../../Cargo.toml'), 'utf8');
  const workspaceVersion = cargo.match(/\[workspace\.package\][\s\S]*?\nversion\s*=\s*"([^"]+)"/)?.[1];
  const binary = process.platform === 'win32' ? 'gnomcode.exe' : 'gnomcode';
  const releaseBinary = process.env.GNOMCODE_BINARY || path.join(process.env.CARGO_TARGET_DIR || path.resolve(__dirname, '../../target'), 'release', binary);
  const errors = inspectReleaseInputs(path.join(__dirname, 'staging'), manifest.version, workspaceVersion, process.platform, releaseBinary);
  if (errors.length) { console.error(errors.join('\n')); process.exitCode = 1; }
}
module.exports = { inspectReleaseInputs };
