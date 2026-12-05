const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { compilerArguments, findCompiler } = require('../installer/windows/inno.cjs');

test('finds Inno Setup from the override, then PATH, then its install folders', () => {
  assert.equal(findCompiler({ INNO_SETUP_COMPILER: 'X:\\iscc\\ISCC.exe', PATH: '' }, file => file === 'X:\\iscc\\ISCC.exe'), 'X:\\iscc\\ISCC.exe');
  const fromPath = path.join('tools', 'ISCC.exe');
  assert.equal(findCompiler({ PATH: 'tools' }, file => file === fromPath), fromPath);
  const installed = path.join('PF86', 'Inno Setup 6', 'ISCC.exe');
  assert.equal(findCompiler({ PATH: '', 'ProgramFiles(x86)': 'PF86' }, file => file === installed), installed);
});

test('a missing compiler says what to install and how to point at it', () => {
  assert.throws(() => findCompiler({ PATH: '' }, () => false), /Inno Setup 6 was not found.*INNO_SETUP_COMPILER/);
});

test('compiler arguments pass the version and folders, and refuse a version Windows cannot use', () => {
  const args = compilerArguments({ sourceDir: 'S', outputDir: 'O', version: '2.0.0' });
  assert.ok(args.includes('/DAppVersion=2.0.0') && args.includes('/DSourceDir=S') && args.includes('/DOutputDir=O'));
  assert.match(args.at(-1), /noyce\.iss$/);
  assert.throws(() => compilerArguments({ sourceDir: 'S', outputDir: 'O', version: '2.0.0-beta.1' }), /x\.y\.z/);
});
