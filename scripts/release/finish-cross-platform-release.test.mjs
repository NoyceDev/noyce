import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash, generateKeyPairSync, sign } from 'node:crypto';
import { createServer } from 'node:http';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const { assertChecksums, assertListedSha256, assertUnlistedUnchanged, assertManifestInstallers, assertManifestSignatures, assertNpmUnchanged, assertPublishedChecksumsKept, assertSignedManifest, checksumsPr, closeUnlessMerged, downloadRunFiles, ensureConsoleBundle, leaveChecksumsBranch, publishRelease, releaseNotes, sha256Lines, siteServes, staleWebInstall } = await import('./finish-cross-platform-release.mjs');
const { consoleBundle, consoleBundleAt } = await import('./android-console-bundle.mjs');

test('assertSignedManifest requires this version and at least one platform', () => {
  const manifest = { version: '2.1.2', platforms: { 'win32-x64': { sha256: 'bb'.repeat(32) } } };
  assert.doesNotThrow(() => assertSignedManifest(manifest, '2.1.2'));
  assert.throws(() => assertSignedManifest({ ...manifest, version: '2.1.1' }, '2.1.2'));
  assert.throws(() => assertSignedManifest({ ...manifest, platforms: {} }, '2.1.2'));
});

test('assertManifestInstallers requires the signed installers to be the ones from the CI run', () => {
  const bytes = { 'win32-x64': Buffer.from('x64'), 'win32-arm64': Buffer.from('arm64'), 'android-console': Buffer.from('{}') };
  const sha = (b) => createHash('sha256').update(b).digest('hex');
  // sign-update-manifest.mjs accepts an uppercase sha256, so this check does too.
  const manifest = { platforms: Object.fromEntries(Object.entries(bytes).map(([p, b]) => [p, { sha256: sha(b).toUpperCase() }])) };
  assert.doesNotThrow(() => assertManifestInstallers(manifest, bytes));
  assert.throws(() => assertManifestInstallers(manifest, { 'android-console': Buffer.from('other') }), /android-console entry is not the file this release ships/);
  assert.throws(() => assertManifestInstallers(manifest, { ...bytes, 'win32-x64': Buffer.from('other') }), /win32-x64/);
  assert.throws(() => assertManifestInstallers({ platforms: { 'win32-x64': manifest.platforms['win32-x64'] } }, bytes), /win32-arm64/);
});

test('assertNpmUnchanged refuses an npm/ that changed after the tag', () => {
  const repo = mkdtempSync(path.join(tmpdir(), 'noyce-npm-tag-'));
  try {
    const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false', ...args], { cwd: repo, encoding: 'utf8' }).trim();
    git('init', '-q');
    mkdirSync(path.join(repo, 'npm'));
    writeFileSync(path.join(repo, 'npm', 'package.json'), '{"version":"1.0.0"}');
    git('add', '-A');
    git('commit', '-q', '-m', 'release');
    const tag = git('rev-parse', 'HEAD');
    writeFileSync(path.join(repo, 'README'), 'later, outside npm/');
    git('add', '-A');
    git('commit', '-q', '-m', 'docs');
    assert.doesNotThrow(() => assertNpmUnchanged(tag, repo));
    // The checksums PR commits the shim's notices after the tag.
    mkdirSync(path.join(repo, 'npm', 'noyce'));
    writeFileSync(path.join(repo, 'npm', 'noyce', 'THIRD_PARTY_NOTICES.html'), 'notices');
    git('add', '-A');
    git('commit', '-q', '-m', 'checksums');
    assert.doesNotThrow(() => assertNpmUnchanged(tag, repo));
    writeFileSync(path.join(repo, 'npm', 'package.json'), '{"version":"1.0.1"}');
    git('commit', '-q', '-am', 'npm');
    assert.throws(() => assertNpmUnchanged(tag, repo), /npm\/ changed after the tag.*If nothing is published/);
    // Nothing published: move the tag. Published: the tag stays, so the npm/ change has to wait.
    assert.throws(() => assertNpmUnchanged(tag, repo, () => 'no'), /Nothing is published yet, so move the tag/);
    assert.throws(() => assertNpmUnchanged(tag, repo, () => 'yes'), /the tag cannot move: revert the npm\/ change/);
  } finally {
    rmSync(repo, { recursive: true, force: true });
  }
});

test('consoleBundleAt rebuilds the bundle prepare wrote from the tag commit', () => {
  const repo = mkdtempSync(path.join(tmpdir(), 'noyce-console-'));
  try {
    const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false', ...args], { cwd: repo, encoding: 'utf8' }).trim();
    git('init', '-q');
    mkdirSync(path.join(repo, 'crates/daemon/src'), { recursive: true });
    mkdirSync(path.join(repo, 'web/app-ui'), { recursive: true });
    writeFileSync(path.join(repo, 'crates/daemon/src/app-ui.js'), 'console.log("Böhm");\n');
    writeFileSync(path.join(repo, 'web/app-ui/app.css'), 'body{}\n');
    git('add', '-A');
    git('commit', '-q', '-m', 'release');
    const tag = git('rev-parse', 'HEAD');
    const prepared = consoleBundle('2.3.3', readFileSync(path.join(repo, 'crates/daemon/src/app-ui.js'), 'utf8'), readFileSync(path.join(repo, 'web/app-ui/app.css'), 'utf8'));
    writeFileSync(path.join(repo, 'web/app-ui/app.css'), 'body{color:red}\n');
    git('commit', '-q', '-am', 'later');
    assert.deepEqual(consoleBundleAt(tag, '2.3.3', repo), prepared);
    assert.notDeepEqual(consoleBundleAt('HEAD', '2.3.3', repo), prepared);
    // Missing (a failed checksums branch was left for main): rebuilt from the tag, so the signed sha256 still matches.
    const file = path.join(repo, 'noyce-android-console-v2.3.3.json');
    const manifest = { platforms: { 'android-console': { sha256: createHash('sha256').update(prepared).digest('hex') } } };
    assert.equal(ensureConsoleBundle(file, tag, '2.3.3', repo), true);
    assert.doesNotThrow(() => assertManifestInstallers(manifest, { 'android-console': readFileSync(file) }));
    // Present: left as prepare wrote it.
    writeFileSync(file, 'prepared');
    assert.equal(ensureConsoleBundle(file, tag, '2.3.3', repo), false);
    assert.equal(readFileSync(file, 'utf8'), 'prepared');
  } finally {
    rmSync(repo, { recursive: true, force: true });
  }
});

test('assertManifestSignatures accepts only a manifest signed with the update public key', () => {
  const pair = () => {
    const { publicKey, privateKey } = generateKeyPairSync('ed25519');
    return { privateKey, hex: Buffer.from(publicKey.export({ format: 'jwk' }).x, 'base64url').toString('hex') };
  };
  const release = pair();
  const other = pair();
  const signed = (key) => {
    const manifest = { version: '2.3.3', platforms: { 'win32-x64': { sha256: 'ab'.repeat(32) }, 'android-console': { sha256: 'cd'.repeat(32) } } };
    for (const [platform, asset] of Object.entries(manifest.platforms)) {
      asset.signature = 'ee'.repeat(64);
      asset.asset_signature = sign(null, Buffer.from(`noyce-update-asset:v1\n2.3.3\n${platform}\n${asset.sha256}`), key).toString('hex');
    }
    manifest.version_signature = sign(null, Buffer.from('noyce-update-version:2.3.3'), key).toString('hex');
    return manifest;
  };
  assert.doesNotThrow(() => assertManifestSignatures(signed(release.privateKey), release.hex));
  // Signed with another key, unsigned, or changed after signing: never deployed.
  assert.throws(() => assertManifestSignatures(signed(other.privateKey), release.hex), /version_signature, win32-x64, android-console/);
  const unsigned = signed(release.privateKey);
  delete unsigned.version_signature;
  delete unsigned.platforms['win32-x64'].asset_signature;
  assert.throws(() => assertManifestSignatures(unsigned, release.hex), /\(version_signature, win32-x64\)/);
  const swapped = signed(release.privateKey);
  swapped.platforms['android-console'].sha256 = 'ff'.repeat(32);
  assert.throws(() => assertManifestSignatures(swapped, release.hex), /\(android-console\)/);
  const bumped = signed(release.privateKey);
  bumped.version = '2.3.4';
  assert.throws(() => assertManifestSignatures(bumped, release.hex), /version_signature, win32-x64, android-console/);
});

test('a manifest signed by sign-update-manifest.mjs passes every signature check, and a wrong signature fails', () => {
  // The key exists only in memory for this test; it is never written to disk or committed.
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  const hex = Buffer.from(publicKey.export({ format: 'jwk' }).x, 'base64url').toString('hex');
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-sign-'));
  try {
    const bytes = { 'win32-x64': Buffer.from('MZ installer'), 'android-console': Buffer.from('{"version":"2.3.3"}') };
    const files = { 'win32-x64': 'Noyce-Setup.exe', 'android-console': 'noyce-android-console-2.3.3.json' };
    const platforms = {};
    for (const [platform, b] of Object.entries(bytes)) {
      writeFileSync(path.join(dir, files[platform]), b);
      platforms[platform] = { url: `https://noyce.dev/downloads/${files[platform]}`, sha256: createHash('sha256').update(b).digest('hex').toUpperCase() };
    }
    const manifestPath = path.join(dir, 'latest.json');
    writeFileSync(manifestPath, JSON.stringify({ version: '2.3.3', platforms }));
    const env = { ...process.env, NOYCE_UPDATE_PRIVATE_KEY: privateKey.export({ format: 'pem', type: 'pkcs8' }), NOYCE_UPDATE_PUBLIC_KEY: hex };
    delete env.NOYCE_UPDATE_PRIVATE_KEY_FILE;
    execFileSync(process.execPath, [fileURLToPath(new URL('./sign-update-manifest.mjs', import.meta.url)), manifestPath, dir], { env, stdio: 'pipe' });
    const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
    assert.doesNotThrow(() => assertSignedManifest(manifest, '2.3.3'));
    assert.doesNotThrow(() => assertManifestInstallers(manifest, bytes));
    assert.doesNotThrow(() => assertManifestSignatures(manifest, hex, bytes));
    // A signature over other bytes keeps asset_signature valid but must still fail.
    manifest.platforms['win32-x64'].signature = sign(null, Buffer.from('other'), privateKey).toString('hex');
    assert.throws(() => assertManifestSignatures(manifest, hex, bytes), /\(win32-x64 signature\)/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('sha256Lines writes sha256sum lines for every file but the skipped ones, sorted by name', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-sums-'));
  try {
    writeFileSync(path.join(dir, 'b.zip'), 'b');
    writeFileSync(path.join(dir, 'a.exe'), 'a');
    writeFileSync(path.join(dir, 'SHA256SUMS'), 'old');
    assert.equal(sha256Lines(dir, ['SHA256SUMS']), [
      'ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb  a.exe',
      '3e23e8160039594a33894f6564e1b1348bbd7a0088d42c4acb73eeaed59c009d  b.zip',
      '',
    ].join('\n'));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('assertChecksums stops an upload once a file differs from the SHA256SUMS made before third-party code ran', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-sums-'));
  try {
    writeFileSync(path.join(dir, 'a.exe'), 'a');
    writeFileSync(path.join(dir, 'noycedev-cli-1.0.0.tgz'), 'tgz');
    const lines = sha256Lines(dir, []);
    for (const name of ['SHA256SUMS', 'SHA256SUMS-v1.0.0.txt']) writeFileSync(path.join(dir, name), lines);
    assert.doesNotThrow(() => assertChecksums(dir, lines, '1.0.0', { only: true }));
    // web/public/downloads also holds the site's own files, and finish leaves the APK out of it.
    writeFileSync(path.join(dir, 'install.sh'), 'site');
    assert.doesNotThrow(() => assertChecksums(dir, lines, '1.0.0'));
    // The folder a release uploads whole must hold nothing SHA256SUMS does not list.
    assert.throws(() => assertChecksums(dir, lines, '1.0.0', { only: true }), /install\.sh, which SHA256SUMS does not list/);
    rmSync(path.join(dir, 'install.sh'));
    writeFileSync(path.join(dir, 'noycedev-cli-1.0.0.tgz'), 'swapped');
    assert.throws(() => assertChecksums(dir, lines, '1.0.0'), /noycedev-cli-1\.0\.0\.tgz is not the file SHA256SUMS lists/);
    writeFileSync(path.join(dir, 'noycedev-cli-1.0.0.tgz'), 'tgz');
    // Rewritten to match a swapped file, the checksums themselves differ from the ones finish made.
    writeFileSync(path.join(dir, 'SHA256SUMS-v1.0.0.txt'), `${lines}0000  extra\n`);
    assert.throws(() => assertChecksums(dir, lines, '1.0.0'), /SHA256SUMS-v1\.0\.0\.txt changed after finish wrote it/);
    writeFileSync(path.join(dir, 'SHA256SUMS-v1.0.0.txt'), lines);
    rmSync(path.join(dir, 'a.exe'));
    assert.throws(() => assertChecksums(dir, lines, '1.0.0'), /a\.exe is not the file SHA256SUMS lists/);
    assert.doesNotThrow(() => assertChecksums(dir, lines, '1.0.0', { skip: ['a.exe'] }));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('assertUnlistedUnchanged checks the console bundle and the npm notices copy, which SHA256SUMS does not list', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-sums-'));
  try {
    const bundle = path.join(dir, 'noyce-android-console-v1.0.0.json');
    const npmNotices = path.join(dir, 'npm-notices.html');
    writeFileSync(bundle, '{}');
    writeFileSync(path.join(dir, 'THIRD_PARTY_NOTICES.html'), 'notices');
    writeFileSync(npmNotices, 'notices');
    const manifest = { platforms: { 'android-console': { sha256: createHash('sha256').update('{}').digest('hex') } } };
    assert.doesNotThrow(() => assertUnlistedUnchanged(dir, manifest, '1.0.0', npmNotices));
    writeFileSync(bundle, '{"swapped":1}');
    assert.throws(() => assertUnlistedUnchanged(dir, manifest, '1.0.0', npmNotices), /noyce-android-console-v1\.0\.0\.json changed after finish checked it/);
    writeFileSync(bundle, '{}');
    writeFileSync(npmNotices, 'swapped');
    assert.throws(() => assertUnlistedUnchanged(dir, manifest, '1.0.0', npmNotices), /npm-notices\.html changed after finish checked it/);
    rmSync(npmNotices);
    assert.throws(() => assertUnlistedUnchanged(dir, manifest, '1.0.0', npmNotices), /npm-notices\.html changed/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('siteServes compares what the site serves with the local files, and waits for a deploy to go live', async () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-site-'));
  const served = { 'latest.json': 'old', SHA256SUMS: 'sums' };
  let requests = 0;
  // The request from which the site serves the new latest.json. Counted, not timed: a busy machine can delay the
  // first request past any timer, so a deploy timed to go live during the wait could already be live at the start.
  let liveFrom = Infinity;
  const server = createServer((request, response) => {
    if (++requests >= liveFrom) served['latest.json'] = 'new';
    const name = request.url.replace('/downloads/', '');
    if (served[name] === undefined) { response.statusCode = 404; response.end(); return; }
    response.end(served[name]);
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const baseUrl = `http://127.0.0.1:${server.address().port}`;
  try {
    writeFileSync(path.join(dir, 'latest.json'), 'new');
    writeFileSync(path.join(dir, 'SHA256SUMS'), 'sums');
    const names = ['latest.json', 'SHA256SUMS'];
    assert.equal(await siteServes(baseUrl, dir, names), false);
    // The deploy goes live during the wait: at the third check, whichever of its two requests comes first.
    requests = 0;
    liveFrom = 5;
    assert.equal(await siteServes(baseUrl, dir, names, 20, 1), true);
    assert.equal(requests, 6);
    delete served.SHA256SUMS;
    assert.equal(await siteServes(baseUrl, dir, names, 3, 1), false);
    // Nothing listening: not served, never a crash. latest.json matches what the server served, so only the closed
    // server makes this false.
    await new Promise((resolve) => server.close(resolve));
    assert.equal(await siteServes(baseUrl, dir, ['latest.json']), false);
  } finally {
    server.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test('assertListedSha256 checks one npm tarball against its SHA256SUMS line', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-sums-'));
  try {
    const tarball = path.join(dir, 'noycedev-cli-1.0.0.tgz');
    writeFileSync(tarball, 'tgz');
    const lines = sha256Lines(dir, []);
    assert.doesNotThrow(() => assertListedSha256(tarball, lines));
    writeFileSync(tarball, 'swapped');
    assert.throws(() => assertListedSha256(tarball, lines), /noycedev-cli-1\.0\.0\.tgz is not the file SHA256SUMS lists/);
    // A file SHA256SUMS does not list is never published.
    assert.throws(() => assertListedSha256(path.join(dir, 'other.tgz'), lines), /other\.tgz is not the file SHA256SUMS lists/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('finish checks the files again after the last third-party code and before each upload, with vercel pinned', () => {
  const source = readFileSync(new URL('./finish-cross-platform-release.mjs', import.meta.url), 'utf8');
  const main = source.slice(source.indexOf('async function main()'));
  // The site build runs web's npm dependencies; npx runs vercel.
  const thirdParty = [/run\('npm', \['run', 'build'\]/g, /run\('npx'/g];
  const at = (pattern) => [...main.matchAll(pattern)].map((match) => match.index);
  // Each upload, and the check of what it takes, which must come after the third-party code and the step before it.
  const steps = [
    [/checksumsPr\(version\)/g, /assertChecksums\(downloads,/g],
    [/checksumsPr\(version\)/g, /assertUnlistedUnchanged\(/g],
    [/publishRelease\(version/g, /assertChecksums\(final, checksumLines, version, \{ only: true \}\)/g],
    [/run\('npx'/g, /assertChecksums\(downloads,/g],
    [/run\('npx'/g, /assertUnlistedUnchanged\(/g],
    [/package-managers\.mjs/g, /assertChecksums\(downloads,/g],
    [/npm\(\['publish'/g, /assertListedSha256\(/g],
  ];
  for (const [upload, check] of steps) {
    const [index] = at(upload);
    assert.ok(index > 0, String(upload));
    const after = Math.max(...[...thirdParty, ...steps.map(([other]) => other)].flatMap(at).filter((other) => other < index));
    assert.ok(at(check).some((other) => other > after && other < index), `no ${check} between ${main.slice(after, after + 30)} and ${main.slice(index, index + 30)}`);
  }
  // A deploy that leaves production serving something else stops the release.
  assert.match(main, /run\('npx', \['vercel@.*\n(?: +\/\/.*\n)* +if \(!await siteServes\(baseUrl, downloads, served, \d+\)\) \{\n +throw /);
  const vercel = /vercel@(\S+?)'/.exec(main)?.[1];
  assert.match(vercel ?? '', /^\d+\.\d+\.\d+$/, 'vercel runs at an exact version');
  // The manual deploy in the cut-release skill uses the same one.
  const skill = readFileSync(new URL('../../.agents/skills/cut-release/SKILL.md', import.meta.url), 'utf8');
  assert.deepEqual([...new Set([...skill.matchAll(/vercel@(\S+)/g)].map(([, version]) => version))], [vercel]);
});

test('publishRelease publishes the draft a killed gh release create left, and refuses one that stays a draft', { skip: process.platform === 'win32' }, () => {
  // A stand-in gh on PATH: v2.3.3 exists as a draft until `release edit --draft=false` (unless KEEP_DRAFT is set).
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-gh-'));
  const PATH = process.env.PATH;
  try {
    writeFileSync(path.join(dir, 'gh'), `#!/bin/sh
echo "$*" >> "${dir}/calls"
case "$1 $2 $5" in
  "release view isDraft") if [ -e "${dir}/draft" ]; then echo '{"isDraft":true}'; else echo '{"isDraft":false}'; fi ;;
  "release view assets") echo '{"assets":[]}' ;;
esac
case "$*" in *--draft=false*) [ -z "$KEEP_DRAFT" ] && rm -f "${dir}/draft" ;; esac
exit 0
`);
    chmodSync(path.join(dir, 'gh'), 0o755);
    process.env.PATH = `${dir}${path.delimiter}${PATH}`;
    writeFileSync(path.join(dir, 'draft'), '');
    assert.equal(publishRelease('2.3.3', ['/f/a.zip'], '/f/notes.md', 'c'.repeat(40)), true);
    assert.equal(readFileSync(path.join(dir, 'calls'), 'utf8'), [
      'release view v2.3.3 --json assets',
      'release upload v2.3.3 /f/a.zip',
      'release edit v2.3.3 --notes-file /f/notes.md --draft=false',
      'release view v2.3.3 --json isDraft',
      '',
    ].join('\n'));
    writeFileSync(path.join(dir, 'draft'), '');
    process.env.KEEP_DRAFT = '1';
    assert.throws(() => publishRelease('2.3.3', ['/f/a.zip'], '/f/notes.md', 'c'.repeat(40)), /GitHub release v2\.3\.3 is still a draft/);
  } finally {
    process.env.PATH = PATH;
    delete process.env.KEEP_DRAFT;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('publishRelease uploads again only the assets that are missing, broken or different, so a re-run keeps the live ones', { skip: process.platform === 'win32' }, () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-gh-'));
  const PATH = process.env.PATH;
  try {
    const sha = (text) => `sha256:${createHash('sha256').update(text).digest('hex')}`;
    const files = { 'same.exe': 'same', 'changed.dmg': 'new', 'missing.zip': 'm', 'broken.tgz': 'b', 'old.json': 'old', 'resized.txt': 'longer' };
    for (const [name, text] of Object.entries(files)) writeFileSync(path.join(dir, name), text);
    const assets = [
      { name: 'same.exe', state: 'uploaded', size: 4, digest: sha('same') },
      { name: 'changed.dmg', state: 'uploaded', size: 3, digest: sha('old') },
      { name: 'broken.tgz', state: 'starter', size: 0, digest: sha('b') },
      // Assets uploaded before GitHub recorded digests have none: compared by size.
      { name: 'old.json', state: 'uploaded', size: 3 },
      { name: 'resized.txt', state: 'uploaded', size: 5 },
    ];
    writeFileSync(path.join(dir, 'assets.json'), JSON.stringify({ assets }));
    writeFileSync(path.join(dir, 'gh'), `#!/bin/sh
echo "$*" >> "${dir}/calls"
case "$1 $2 $5" in
  "release view assets") cat "${dir}/assets.json" ;;
  "release view isDraft") echo '{"isDraft":false}' ;;
esac
exit 0
`);
    chmodSync(path.join(dir, 'gh'), 0o755);
    process.env.PATH = `${dir}${path.delimiter}${PATH}`;
    const at = (name) => path.join(dir, name);
    assert.equal(publishRelease('2.3.3', Object.keys(files).map(at), '/f/notes.md', 'c'.repeat(40)), true);
    assert.equal(readFileSync(path.join(dir, 'calls'), 'utf8'), [
      'release view v2.3.3 --json assets',
      `release upload v2.3.3 ${at('missing.zip')}`,
      `release upload v2.3.3 --clobber ${at('changed.dmg')} ${at('broken.tgz')} ${at('resized.txt')}`,
      'release edit v2.3.3 --notes-file /f/notes.md --draft=false',
      'release view v2.3.3 --json isDraft',
      '',
    ].join('\n'));
  } finally {
    process.env.PATH = PATH;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('releaseNotes takes the whole version section, subsections included', () => {
  const changelog = ['# Changelog', '', '## 2.3.2 - 2026-12-16', '', 'Intro.', '', '### New', '', '- A', '', '### Fixes', '', '- B', '', '## 2.3.1 - 2026-12-16 (pre-release)', '', '### New', '', '- C', ''].join('\n');
  const notes = ['Intro.', '', '### New', '', '- A', '', '### Fixes', '', '- B'].join('\n');
  assert.equal(releaseNotes(changelog, '2.3.2'), notes);
  assert.equal(releaseNotes(changelog.replaceAll('\n', '\r\n'), '2.3.2'), notes);
  assert.equal(releaseNotes(changelog, '2.3.1'), '### New\n\n- C');
  assert.equal(releaseNotes(changelog, '2.3'), '');
});

test('staleWebInstall names a missing or old web/node_modules', () => {
  const web = mkdtempSync(path.join(tmpdir(), 'noyce-web-'));
  try {
    const lock = (packages) => JSON.stringify({ packages: { '': { version: '2.3.3' }, ...packages } });
    writeFileSync(path.join(web, 'package-lock.json'), lock({ 'node_modules/next': { version: '15.5.29' }, 'node_modules/@next/swc-win32-x64-msvc': { version: '15.5.29', optional: true } }));
    assert.equal(staleWebInstall(web), 'web/node_modules is missing');
    mkdirSync(path.join(web, 'node_modules'));
    // Optional packages for another platform are not installed, and that is fine.
    writeFileSync(path.join(web, 'node_modules', '.package-lock.json'), lock({ 'node_modules/next': { version: '15.5.29' } }));
    assert.equal(staleWebInstall(web), '');
    writeFileSync(path.join(web, 'node_modules', '.package-lock.json'), lock({ 'node_modules/next': { version: '15.5.28' } }));
    assert.equal(staleWebInstall(web), 'web/node_modules does not match web/package-lock.json (next)');
  } finally {
    rmSync(web, { recursive: true, force: true });
  }
});

test('closeUnlessMerged leaves a checksums PR GitHub merged despite an error, and closes an open one', { skip: process.platform === 'win32' }, () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-gh-'));
  const PATH = process.env.PATH;
  try {
    writeFileSync(path.join(dir, 'gh'), `#!/bin/sh
echo "$*" >> "${dir}/calls"
[ "$1 $2" = "pr view" ] && echo "{\\"state\\":\\"$PR_STATE\\"}"
exit 0
`);
    chmodSync(path.join(dir, 'gh'), 0o755);
    process.env.PATH = `${dir}${path.delimiter}${PATH}`;
    process.env.PR_STATE = 'MERGED';
    closeUnlessMerged('12');
    process.env.PR_STATE = 'OPEN';
    closeUnlessMerged('13');
    assert.equal(readFileSync(path.join(dir, 'calls'), 'utf8'), 'pr view 12 --json state\npr view 13 --json state\npr close 13 --delete-branch\n');
  } finally {
    process.env.PATH = PATH;
    delete process.env.PR_STATE;
    rmSync(dir, { recursive: true, force: true });
  }
});

// Step 5 against a clone of a local bare origin, with a stand-in gh on PATH: PR CI passes unless ci-fails exists,
// and `pr merge` pushes the branch onto main as GitHub's squash merge would.
function checksumsFixture() {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-checksums-'));
  const clone = path.join(dir, 'clone');
  const git = (...args) => execFileSync('git', args, { cwd: clone, encoding: 'utf8' }).trim();
  execFileSync('git', ['init', '-q', '--bare', path.join(dir, 'origin.git')]);
  execFileSync('git', ['init', '-q', clone]);
  for (const [key, value] of [['user.name', 't'], ['user.email', 't@example.com'], ['commit.gpgsign', 'false']]) git('config', key, value);
  git('checkout', '-q', '-b', 'main');
  git('remote', 'add', 'origin', path.join(dir, 'origin.git'));
  writeFileSync(path.join(clone, 'README'), 'noyce');
  git('add', '-A');
  git('commit', '-q', '-m', 'release');
  git('push', '-q', 'origin', 'main');
  writeFileSync(path.join(dir, 'gh'), `#!/bin/sh
echo "$*" >> "${dir}/calls"
case "$1 $2" in
  "pr list") cat "${dir}/open.json" 2>/dev/null || echo '[]' ;;
  "pr create") echo 'https://github.com/NoyceDev/noyce/pull/9' ;;
  "run list") echo "[{\\"databaseId\\":1,\\"headSha\\":\\"$(git -C "${clone}" rev-parse HEAD)\\"}]" ;;
  "run watch") [ -e "${dir}/ci-fails" ] && exit 1 ;;
  "run view") echo '{"conclusion":"failure"}' ;;
  "pr view") echo '{"state":"OPEN"}' ;;
  "pr merge") git -C "${clone}" push -q origin HEAD:main ;;
esac
exit 0
`);
  chmodSync(path.join(dir, 'gh'), 0o755);
  const PATH = process.env.PATH;
  process.env.PATH = `${dir}${path.delimiter}${PATH}`;
  const recorded = ['web/public/downloads/SHA256SUMS', 'web/public/downloads/SHA256SUMS-v2.3.3.txt', 'web/public/downloads/THIRD_PARTY_NOTICES.html',
    'web/public/downloads/noyce-android-console-v2.3.3.json', 'npm/noyce/THIRD_PARTY_NOTICES.html'];
  return {
    dir, clone, git,
    // What step 4 writes before step 5.
    write: (text) => { for (const file of recorded) { mkdirSync(path.dirname(path.join(clone, file)), { recursive: true }); writeFileSync(path.join(clone, file), text); } },
    // A run stopped during step 5 left its commit on a checksums branch, pushed.
    stopped: (branch, text) => { git('checkout', '-q', '-b', branch); for (const file of recorded) { mkdirSync(path.dirname(path.join(clone, file)), { recursive: true }); writeFileSync(path.join(clone, file), text); } git('add', '-A'); git('commit', '-q', '-m', 'checksums'); git('push', '-q', 'origin', branch); },
    calls: () => { try { return readFileSync(path.join(dir, 'calls'), 'utf8'); } catch { return ''; } },
    branches: () => [git('branch', '--list', 'chore/*'), git('ls-remote', '--heads', 'origin', 'refs/heads/chore/*')],
    done: () => { process.env.PATH = PATH; rmSync(dir, { recursive: true, force: true }); },
  };
}

const prList = 'pr list --state open --base main --search "chore(release): v2.3.3 checksums" in:title --limit 100 --json number,title,headRefName,url';

test('a run stopped during the checksums PR CI is re-run onto the same PR', { skip: process.platform === 'win32' }, () => {
  const f = checksumsFixture();
  try {
    const branch = 'chore/v2.3.3-checksums-old';
    f.stopped(branch, 'stopped run');
    writeFileSync(path.join(f.dir, 'open.json'), JSON.stringify([{ number: 7, title: 'chore(release): v2.3.3 checksums', headRefName: branch, url: 'https://github.com/NoyceDev/noyce/pull/7' }]));
    // An unrelated edit to a tracked file is never thrown away: it stops the run on the branch.
    writeFileSync(path.join(f.clone, 'README'), 'my edit');
    assert.throws(() => leaveChecksumsBranch('2.3.3', f.clone), /uncommitted tracked changes.*README/s);
    assert.equal(f.git('branch', '--show-current'), branch);
    assert.equal(readFileSync(path.join(f.clone, 'README'), 'utf8'), 'my edit');
    f.git('checkout', 'README');
    // The release files themselves are rewritten by every run, so an edit there does not stop it.
    writeFileSync(path.join(f.clone, 'web/public/downloads/SHA256SUMS'), 'rewritten');
    leaveChecksumsBranch('2.3.3', f.clone);
    assert.equal(f.git('branch', '--show-current'), 'main');
    f.write('re-run');
    checksumsPr('2.3.3', f.clone);
    const merged = f.git('rev-parse', 'origin/main');
    assert.equal(f.calls(), [prList, `run list --workflow ci.yml --branch ${branch} --limit 20 --json databaseId,headSha`, 'run watch 1 --exit-status',
      `pr merge 7 --squash --delete-branch=false --match-head-commit ${merged}`, ''].join('\n'));
    assert.equal(f.git('rev-parse', 'HEAD'), merged);
    assert.equal(f.git('show', 'HEAD:web/public/downloads/SHA256SUMS'), 're-run');
    assert.deepEqual(f.branches(), ['', '']);
  } finally {
    f.done();
  }
});

test('a run stopped after the checksums PR merged skips the step and deletes its branches', { skip: process.platform === 'win32' }, () => {
  const f = checksumsFixture();
  try {
    f.stopped('chore/v2.3.3-checksums-old', 'merged');
    f.git('push', '-q', 'origin', 'HEAD:main');
    leaveChecksumsBranch('2.3.3', f.clone);
    assert.equal(f.git('branch', '--show-current'), 'main');
    // The setup then fast-forwards main to origin/main.
    f.git('fetch', '-q', 'origin', 'main');
    f.git('merge', '-q', '--ff-only', 'origin/main');
    f.write('merged');
    checksumsPr('2.3.3', f.clone);
    assert.equal(f.calls(), '');
    assert.deepEqual(f.branches(), ['', '']);
  } finally {
    f.done();
  }
});

test('a checksums PR whose CI fails is closed, and the checkout goes back to main', { skip: process.platform === 'win32' }, () => {
  const f = checksumsFixture();
  try {
    f.write('new');
    writeFileSync(path.join(f.dir, 'ci-fails'), '');
    assert.throws(() => checksumsPr('2.3.3', f.clone), /Run 1 ended as failure/);
    assert.equal(f.git('branch', '--show-current'), 'main');
    assert.match(f.calls(), /^pr list .*\npr create --base main --head chore\/v2\.3\.3-checksums-\w+ /);
    assert.match(f.calls(), /\nrun watch 1 --exit-status\nrun view 1 --json conclusion\npr view 9 --json state\npr close 9 --delete-branch\n$/);
  } finally {
    f.done();
  }
});

test('assertPublishedChecksumsKept refuses to change the checksums of a published release', { skip: process.platform === 'win32' }, () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-sums-kept-'));
  const PATH = process.env.PATH;
  try {
    const repo = path.join(dir, 'repo');
    const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false', ...args], { cwd: repo, encoding: 'utf8' }).trim();
    mkdirSync(path.join(repo, 'web/public/downloads'), { recursive: true });
    git('init', '-q');
    const withoutApk = `${'aa'.repeat(32)}  Noyce-Setup.exe\n`;
    const withApk = `${withoutApk}${'bb'.repeat(32)}  noyce-android-2.3.3.apk\n`;
    // Not recorded on main yet: the first run.
    assert.doesNotThrow(() => assertPublishedChecksumsKept('2.3.3', withApk, repo));
    writeFileSync(path.join(repo, 'web/public/downloads/SHA256SUMS-v2.3.3.txt'), withApk);
    git('add', '-A');
    git('commit', '-q', '-m', 'checksums');
    // A stand-in gh: RELEASE is published, draft or missing.
    writeFileSync(path.join(dir, 'gh'), `#!/bin/sh
case "$RELEASE" in
  missing) echo 'release not found' >&2; exit 1 ;;
  draft) echo '{"isDraft":true}' ;;
  *) echo '{"isDraft":false}' ;;
esac
`);
    chmodSync(path.join(dir, 'gh'), 0o755);
    process.env.PATH = `${dir}${path.delimiter}${PATH}`;
    process.env.RELEASE = 'published';
    assert.doesNotThrow(() => assertPublishedChecksumsKept('2.3.3', withApk, repo));
    assert.throws(() => assertPublishedChecksumsKept('2.3.3', withoutApk, repo), /v2\.3\.3 is published.*noyce-android-2\.3\.3\.apk missing this time.*--android-apk/);
    assert.throws(() => assertPublishedChecksumsKept('2.3.3', `${withApk}${'cc'.repeat(32)}  extra.zip\n`, repo), /extra\.zip not in the published set/);
    assert.throws(() => assertPublishedChecksumsKept('2.3.3', withApk.replace('aa'.repeat(32), 'dd'.repeat(32)), repo), /Noyce-Setup\.exe with another SHA-256/);
    // Not public yet: a re-run may still change them.
    for (const release of ['draft', 'missing']) {
      process.env.RELEASE = release;
      assert.doesNotThrow(() => assertPublishedChecksumsKept('2.3.3', withoutApk, repo));
    }
  } finally {
    process.env.PATH = PATH;
    delete process.env.RELEASE;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('downloadRunFiles refuses the files when a run was re-run during the download', { skip: process.platform === 'win32' }, () => {
  // A stand-in gh: runs 11 and 22 built the commit on attempt 1; a download bumps the attempt when RERUN is set.
  const dir = mkdtempSync(path.join(tmpdir(), 'noyce-gh-'));
  const PATH = process.env.PATH;
  const commit = 'a'.repeat(40);
  try {
    writeFileSync(path.join(dir, 'attempt'), '1');
    writeFileSync(path.join(dir, 'gh'), `#!/bin/sh
case "$1 $2 $3" in
  "run view 11") echo '{"headSha":"${commit}","workflowName":"Release build","attempt":'$(cat "${dir}/attempt")'}' ;;
  "run view 22") echo '{"headSha":"${commit}","workflowName":"Npm additional release targets","attempt":1}' ;;
  "run download 11") [ -n "$RERUN" ] && echo 2 > "${dir}/attempt" ;;
esac
exit 0
`);
    chmodSync(path.join(dir, 'gh'), 0o755);
    process.env.PATH = `${dir}${path.delimiter}${PATH}`;
    const runs = { '--package-run': '11', '--npm-run': '22' };
    const attempts = { '--package-run': '1', '--npm-run': '1' };
    assert.doesNotThrow(() => downloadRunFiles(runs, commit, attempts, dir));
    process.env.RERUN = '1';
    assert.throws(() => downloadRunFiles(runs, commit, attempts, dir), /release-build\.yml run 11 was re-run \(attempt 2, not 1/);
  } finally {
    process.env.PATH = PATH;
    delete process.env.RERUN;
    rmSync(dir, { recursive: true, force: true });
  }
});
