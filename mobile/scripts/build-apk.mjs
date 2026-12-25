#!/usr/bin/env node
// Builds the signed release APK into mobile/dist/noyce-android-<version>.apk (ADR 0066).
//
// Required environment:
//   JAVA_HOME                  JDK 21
//   ANDROID_HOME               Android SDK (platform 36, build-tools)
//   NOYCE_UPDATE_PUBLIC_KEY    key the app's updates are signed with (release builds)
//   NOYCE_ANDROID_SIGNING   properties file with storeFile, storePassword, keyAlias, keyPassword
// Optional:
//   NOYCE_GOOGLE_SERVICES   path to google-services.json (Firebase push); never committed
//   --debug                    unsigned-for-release debug build, for local testing
//   NOYCE_TEST_SITE            http://localhost:<port> a debug build opens instead of noyce.dev (update test)
import { execFileSync } from 'node:child_process';
import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export function prepareBuildWww({ wwwDir, buildDir, appJsPath, appCssPath, version, pubKey }) {
  rmSync(buildDir, { recursive: true, force: true });
  cpSync(wwwDir, buildDir, { recursive: true });
  copyFileSync(appJsPath, path.join(buildDir, 'app-ui.js'));
  copyFileSync(appCssPath, path.join(buildDir, 'app.css'));
  const indexHtmlPath = path.join(buildDir, 'index.html');
  const indexHtml = readFileSync(indexHtmlPath, 'utf8')
    .replace(/<meta name="noyce-version" content="[^"]*">/, `<meta name="noyce-version" content="${version}">`)
    .replace(/<meta name="noyce-update-key" content="[^"]*">/, `<meta name="noyce-update-key" content="${pubKey}">`);
  writeFileSync(indexHtmlPath, indexHtml);
}

function main() {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  const android = path.join(root, 'android');
  const debug = process.argv.includes('--debug');
  const { version } = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8'));

  function fail(message) {
    console.error(`[noyce:android] ${message}`);
    process.exit(1);
  }

  for (const name of ['JAVA_HOME', 'ANDROID_HOME']) if (!process.env[name] || !existsSync(process.env[name])) fail(`${name} is not set to an existing folder`);
  if (!debug && !existsSync(process.env.NOYCE_ANDROID_SIGNING || '')) fail('NOYCE_ANDROID_SIGNING must point to the signing properties file for a release build');

  if (!debug && !/^[0-9a-f]{64}$/i.test((process.env.NOYCE_UPDATE_PUBLIC_KEY || '').trim())) fail('NOYCE_UPDATE_PUBLIC_KEY must be the 64-digit update key, or this app could never update itself');

  writeFileSync(path.join(android, 'local.properties'), `sdk.dir=${process.env.ANDROID_HOME.replaceAll('\\', '/')}\n`);
  if (process.env.NOYCE_GOOGLE_SERVICES) copyFileSync(process.env.NOYCE_GOOGLE_SERVICES, path.join(android, 'app', 'google-services.json'));

  const repoRoot = path.resolve(root, '..');
  const www = path.join(root, 'www');
  const buildDir = path.join(root, '.build-www');
  const appJs = path.join(repoRoot, 'crates', 'daemon', 'src', 'app-ui.js');
  const appCss = path.join(repoRoot, 'web', 'app-ui', 'app.css');
  if (!existsSync(appJs) || !existsSync(appCss)) fail('Run node scripts/build-local-console.mjs before building the APK');

  const configPath = path.join(root, 'capacitor.config.json');
  const origConfig = readFileSync(configPath, 'utf8');
  const config = JSON.parse(origConfig);
  config.webDir = '.build-www';
  if (debug && process.env.NOYCE_TEST_SITE) config.server = { ...config.server, url: `${process.env.NOYCE_TEST_SITE}/console`, cleartext: true };

  const shell = process.platform === 'win32';
  try {
    prepareBuildWww({
      wwwDir: www,
      buildDir,
      appJsPath: appJs,
      appCssPath: appCss,
      version,
      pubKey: (process.env.NOYCE_UPDATE_PUBLIC_KEY || '').trim(),
    });
    writeFileSync(configPath, `${JSON.stringify(config, null, 2)}\n`);
    execFileSync('npx', ['cap', 'sync', 'android'], { cwd: root, stdio: 'inherit', shell });
    execFileSync(shell ? path.join(android, 'gradlew.bat') : './gradlew', [debug ? 'assembleDebug' : 'assembleRelease', '-q'], { cwd: android, stdio: 'inherit', shell });
  } finally {
    writeFileSync(configPath, origConfig);
    rmSync(buildDir, { recursive: true, force: true });
  }

  const kind = debug ? 'debug' : 'release';
  const built = path.join(android, 'app', 'build', 'outputs', 'apk', kind, `app-${kind}.apk`);
  if (!existsSync(built)) fail(`expected ${built}`);
  mkdirSync(path.join(root, 'dist'), { recursive: true });
  const out = path.join(root, 'dist', `noyce-android-${version}${debug ? '-debug' : ''}.apk`);
  copyFileSync(built, out);
  console.log(`[noyce:android] ${out}`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
