import assert from 'node:assert/strict';
import test from 'node:test';

const { assertManifestInstallers, assertSignedManifest } = await import('./finish-cross-platform-release.mjs');

test('assertSignedManifest requires version_signature plus signature and asset_signature on every platform', () => {
  const valid = {
    version: '2.1.2',
    version_signature: 'aa'.repeat(64),
    platforms: {
      'win32-x64': { url: 'https://noyce.dev/downloads/Noyce-Setup.exe', sha256: 'bb'.repeat(32), signature: 'cc'.repeat(64), asset_signature: 'dd'.repeat(64) },
      'android-console': { url: 'https://noyce.dev/downloads/noyce-android-console-2.1.2.json', sha256: 'ee'.repeat(32), signature: 'ff'.repeat(64), asset_signature: '11'.repeat(64) },
    },
  };
  assert.doesNotThrow(() => assertSignedManifest(valid, '2.1.2'));

  assert.throws(() => assertSignedManifest({ ...valid, version: '2.1.1' }, '2.1.2'));
  assert.throws(() => assertSignedManifest({ ...valid, version_signature: '' }, '2.1.2'));
  assert.throws(() => assertSignedManifest({
    ...valid,
    platforms: {
      ...valid.platforms,
      'android-console': { ...valid.platforms['android-console'], asset_signature: '' },
    },
  }, '2.1.2'));
  assert.throws(() => assertSignedManifest({
    ...valid,
    platforms: {
      ...valid.platforms,
      'win32-x64': { ...valid.platforms['win32-x64'], signature: '' },
    },
  }, '2.1.2'));
});

test('assertManifestInstallers requires the signed installers to be the ones from the CI run', () => {
  const manifest = {
    platforms: {
      'win32-x64': { sha256: 'aa'.repeat(32) },
      'win32-arm64': { sha256: 'bb'.repeat(32) },
    },
  };
  assert.doesNotThrow(() => assertManifestInstallers(manifest, { 'win32-x64': 'aa'.repeat(32), 'win32-arm64': 'bb'.repeat(32) }));
  assert.throws(() => assertManifestInstallers(manifest, { 'win32-x64': 'cc'.repeat(32), 'win32-arm64': 'bb'.repeat(32) }), /win32-x64/);
  assert.throws(() => assertManifestInstallers({ platforms: { 'win32-x64': manifest.platforms['win32-x64'] } }, { 'win32-arm64': 'bb'.repeat(32) }), /win32-arm64/);
});
