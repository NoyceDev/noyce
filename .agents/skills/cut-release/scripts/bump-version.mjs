#!/usr/bin/env node

/**
 * Noyce Version Synchronizer & Release Bumper
 * Usage:
 *   node .agents/skills/cut-release/scripts/bump-version.mjs <version | patch | minor | major> [--pre-release]
 * --pre-release (Windows setup and APK only) leaves install.sh and web/platform-versions.json at the last
 * stable release, since no macOS, Linux or Windows on ARM command-line packages ship with it.
 * Examples:
 *   node .agents/skills/cut-release/scripts/bump-version.mjs 1.1.2
 *   node .agents/skills/cut-release/scripts/bump-version.mjs patch
 */

import fs from "fs";
import path from "path";
import { fileURLToPath } from "url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT = path.resolve(__dirname, "../../../../");

function read(relPath) {
  const fullPath = path.join(ROOT, relPath);
  return fs.existsSync(fullPath) ? fs.readFileSync(fullPath, "utf-8") : null;
}

function write(relPath, content) {
  const fullPath = path.join(ROOT, relPath);
  fs.writeFileSync(fullPath, content, "utf-8");
}

function getCurrentVersion() {
  const cargoToml = read("Cargo.toml");
  if (cargoToml) {
    const match = cargoToml.match(/\[workspace\.package\][\s\S]*?version\s*=\s*"([^"]+)"/);
    if (match && match[1] !== "0.0.1") return match[1];
  }
  const webPkg = read("web/package.json");
  if (webPkg) {
    try {
      const parsed = JSON.parse(webPkg);
      if (parsed.version) return parsed.version;
    } catch {}
  }
  return "1.1.2";
}

function calculateNextVersion(current, bumpType) {
  const parts = current.split(".").map((n) => parseInt(n, 10));
  while (parts.length < 3) parts.push(0);

  if (bumpType === "major") {
    return `${parts[0] + 1}.0.0`;
  } else if (bumpType === "minor") {
    return `${parts[0]}.${parts[1] + 1}.0`;
  } else if (bumpType === "patch") {
    return `${parts[0]}.${parts[1]}.${parts[2] + 1}`;
  }
  return bumpType.replace(/^v/, "").trim();
}

const preRelease = process.argv.includes("--pre-release");
const inputArg = process.argv.slice(2).find((arg) => arg !== "--pre-release");
if (!inputArg) {
  console.error("Usage: node bump-version.mjs <version | patch | minor | major> [--pre-release]");
  process.exit(1);
}

const currentVersion = getCurrentVersion();
const newVersion = calculateNextVersion(currentVersion, inputArg);

if (!/^\d+\.\d+\.\d+$/.test(newVersion)) {
  console.error(`Error: Invalid SemVer version: "${newVersion}". Expected format X.Y.Z`);
  process.exit(1);
}

console.log(`[noyce:release] Updating version: ${currentVersion} -> ${newVersion}\n`);

const results = [];

// 1. Cargo.toml
const cargoPath = "Cargo.toml";
let cargo = read(cargoPath);
if (cargo) {
  cargo = cargo.replace(
    /(\[workspace\.package\][\s\S]*?version\s*=\s*")[^"]+(")/,
    `$1${newVersion}$2`
  );
  write(cargoPath, cargo);
  results.push({ file: cargoPath, detail: `[workspace.package] version = "${newVersion}"` });
}

// 3. web/package.json
const webPkgPath = "web/package.json";
let webPkg = read(webPkgPath);
if (webPkg) {
  webPkg = webPkg.replace(/("version":\s*")[^"]+(")/, `$1${newVersion}$2`);
  write(webPkgPath, webPkg);
  results.push({ file: webPkgPath, detail: `"version": "${newVersion}"` });
}

// 4. npm/package.json
const npmPkgPath = "npm/package.json";
let npmPkg = read(npmPkgPath);
if (npmPkg) {
  npmPkg = npmPkg.replace(/("version":\s*")[^"]+(")/, `$1${newVersion}$2`);
  write(npmPkgPath, npmPkg);
  results.push({ file: npmPkgPath, detail: `"version": "${newVersion}"` });
}

// 5. npm/noyce/package.json
const npmFleetPath = "npm/noyce/package.json";
let npmFleet = read(npmFleetPath);
if (npmFleet) {
  npmFleet = npmFleet.replace(/("version":\s*")[^"]+(")/, `$1${newVersion}$2`);
  write(npmFleetPath, npmFleet);
  results.push({ file: npmFleetPath, detail: `"version": "${newVersion}"` });
}

// Keep the desktop, platform packages and optional dependency versions together.
for (const rel of ['apps/desktop/package.json', ...fs.readdirSync(path.join(ROOT, 'npm/platform')).map(target => `npm/platform/${target}/package.json`)]) {
  const manifest = JSON.parse(read(rel));
  manifest.version = newVersion;
  write(rel, JSON.stringify(manifest, null, 2) + '\n');
}
// Android app (ADR 0066): versionName/versionCode derive from this in mobile/android/app/build.gradle.
const mobilePkg = read('mobile/package.json');
if (mobilePkg) {
  write('mobile/package.json', mobilePkg.replace(/("version":\s*")[^"]+(")/, `$1${newVersion}$2`));
  results.push({ file: 'mobile/package.json', detail: `"version": "${newVersion}" (Android versionName)` });
}
const shimManifest = JSON.parse(read(npmFleetPath));
for (const name of Object.keys(shimManifest.optionalDependencies || {})) shimManifest.optionalDependencies[name] = newVersion;
write(npmFleetPath, JSON.stringify(shimManifest, null, 2) + '\n');

// 6. scripts/install.ps1
const installPs1Path = "scripts/install.ps1";
let installPs1 = read(installPs1Path);
if (installPs1) {
  installPs1 = installPs1
    .replace(/(\$Version\s*=\s*")[^"]+(";?)/, `$1${newVersion}$2`)
    .replace(/Noyce-v[0-9.]+-windows-(?:\$Arch|x64)\.zip/g, `Noyce-v${newVersion}-windows-x64.zip`)
    .replace(/Noyce v[0-9.]+ installation complete/g, `Noyce v${newVersion} installation complete`);
  write(installPs1Path, installPs1);
  results.push({ file: installPs1Path, detail: `Archive URL & Banner -> v${newVersion}` });

  // Mirror to web/public/downloads/install.ps1
  write("web/public/downloads/install.ps1", installPs1);
  results.push({ file: "web/public/downloads/install.ps1", detail: `Synced from scripts/install.ps1` });
}

// Unix installer version and public mirror.
let unixInstaller = preRelease ? null : read("scripts/install.sh");
if (unixInstaller) {
  unixInstaller = unixInstaller.replace(/VERSION="[^"]+"/, `VERSION="${newVersion}"`);
  write("scripts/install.sh", unixInstaller);
  write("web/public/downloads/install.sh", unixInstaller);
  results.push({ file: "scripts/install.sh + public mirror", detail: `Verified archive version -> v${newVersion}` });
}

// Every platform ships in each release, so none keeps serving an older one; a pre-release ships none of them.
const platformVersions = preRelease ? null : read("web/platform-versions.json");
if (platformVersions) {
  const versions = JSON.parse(platformVersions);
  for (const key of Object.keys(versions)) if (key !== "_comment") versions[key] = newVersion;
  write("web/platform-versions.json", JSON.stringify(versions, null, 2) + "\n");
  results.push({ file: "web/platform-versions.json", detail: `every platform -> v${newVersion}` });
}

// Keep the public landing badge and npm lock root metadata synchronized.
let landing = read("web/app/page.tsx");
if (landing) write("web/app/page.tsx", landing.replace(/Noyce v[0-9.]+ Production Release/g, `Noyce v${newVersion} Production Release`));
for (const lockPath of ['web/package-lock.json', 'apps/desktop/package-lock.json', 'mobile/package-lock.json']) {
  const lockText = read(lockPath);
  if (!lockText) continue;
  const lock = JSON.parse(lockText);
  lock.version = newVersion;
  if (lock.packages?.[""]) lock.packages[""].version = newVersion;
  write(lockPath, JSON.stringify(lock, null, 2) + "\n");
}

// Keep local workspace packages synchronized without changing dependency resolution.
let cargoLock = read("Cargo.lock");
if (cargoLock) {
  cargoLock = cargoLock.replace(/(name = "noyce(?:-[^"]+)?"\nversion = ")[^"]+(")/g, `$1${newVersion}$2`);
  write("Cargo.lock", cargoLock);
}
// 7. web/app/downloads/page.tsx
const downloadsPagePath = "web/app/downloads/page.tsx";
let downloadsPage = read(downloadsPagePath);
if (downloadsPage) {
  downloadsPage = downloadsPage
    .replace(/v[0-9]+\.[0-9]+\.[0-9]+/g, `v${newVersion}`)
    .replace(/\/downloads\/Noyce-v[0-9.]+-windows-x64\.zip/g, `/downloads/Noyce-v${newVersion}-windows-x64.zip`);
  write(downloadsPagePath, downloadsPage);
  results.push({ file: downloadsPagePath, detail: `UI Badge & Download Link -> v${newVersion}` });
}

console.log("Touched files:");
for (const res of results) {
  console.log(`  - ${res.file.padEnd(35)} : ${res.detail}`);
}

console.log(`\n[noyce:release] Version successfully synchronized across all ${results.length} files to v${newVersion}`);
