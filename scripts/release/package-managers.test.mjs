import test from 'node:test';
import assert from 'node:assert/strict';
import { parseSums, scoopManifest, homebrewFormula } from './package-managers.mjs';

const hash = (c) => c.repeat(64);
const sums = parseSums([
  `${hash('a')}  Noyce-Setup.exe`, `${hash('b')}  Noyce-Setup-arm64.exe`,
  `${hash('c')}  noyce-v9.9.9-darwin-aarch64.tar.gz`, `${hash('d')}  noyce-v9.9.9-darwin-x86_64.tar.gz`,
  `${hash('e')}  noyce-v9.9.9-linux-aarch64.tar.gz`, `${hash('f')}  noyce-v9.9.9-linux-x86_64.tar.gz`,
].join('\n'));

test('the Scoop manifest pins both Windows setups to the release and runs them silently', () => {
  const manifest = scoopManifest('9.9.9', sums);
  assert.equal(manifest.architecture['64bit'].url, 'https://github.com/NoyceDev/noyce/releases/download/v9.9.9/Noyce-Setup.exe#/setup.exe');
  assert.equal(manifest.architecture['64bit'].hash, hash('a'));
  assert.equal(manifest.architecture.arm64.hash, hash('b'));
  assert.match(manifest.installer.script.join('\n'), /\/VERYSILENT/);
  assert.match(manifest.autoupdate.architecture.arm64.url, /v\$version\/Noyce-Setup-arm64\.exe/);
});

test('the Homebrew formula has an archive and checksum per platform and checks the version', () => {
  const formula = homebrewFormula('9.9.9', sums);
  for (const [target, c] of [['darwin-aarch64', 'c'], ['darwin-x86_64', 'd'], ['linux-aarch64', 'e'], ['linux-x86_64', 'f']]) {
    assert.ok(formula.includes(`noyce-v9.9.9-${target}.tar.gz"\n      sha256 "${hash(c)}"`), target);
  }
  assert.match(formula, /assert_equal "noyce #\{version\}"/);
});

test('a missing asset stops the build instead of writing a broken package', () => {
  assert.throws(() => scoopManifest('9.9.9', parseSums(`${hash('a')}  Noyce-Setup.exe`)), /Noyce-Setup-arm64\.exe/);
  assert.throws(() => homebrewFormula('1.0.0', sums), /noyce-v1\.0\.0-darwin-aarch64/);
});
