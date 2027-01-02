import assert from 'node:assert/strict';
import {readFile, access} from 'node:fs/promises';
const root=new URL('../',import.meta.url);
const read=path=>readFile(new URL(path,root),'utf8');
const pkg=JSON.parse(await read('web/package.json'));
const version=pkg.version;
assert.match(version,/^\d+\.\d+\.\d+$/);
for (const path of ['npm/noyce/package.json', 'apps/desktop/package.json', 'mobile/package.json']) {
  assert.equal(JSON.parse(await read(path)).version, version, path);
}
for (const path of ['web/package-lock.json', 'apps/desktop/package-lock.json', 'mobile/package-lock.json']) {
  const lock = JSON.parse(await read(path));
  assert.equal(lock.version, version, path);
  assert.equal(lock.packages?.['']?.version, version, path);
}
const shim=JSON.parse(await read('npm/noyce/package.json'));
for(const [name,dependencyVersion] of Object.entries(shim.optionalDependencies)) {
 assert.equal(dependencyVersion,version,name);
 assert.equal(JSON.parse(await read(`npm/platform/${name.replace('@noycedev/cli-','')}/package.json`)).version,version,name);
}
assert.match(await read('Cargo.toml'),new RegExp('\\[workspace\\.package\\][\\s\\S]*?version = "'+version.replaceAll('.','\\.')+'"'));
// The Windows setup takes its version from apps/desktop/package.json at build time; it must not pin one.
assert.doesNotMatch(await read('apps/desktop/installer/windows/noyce.iss'),/^AppVersion=\d/m,'Windows installer version must come from package.json');
// install.sh serves the unix version in web/platform-versions.json: the release itself, or the last stable release during a pre-release.
const unixVersion=JSON.parse(await read('web/platform-versions.json')).unix||version;
for(const extension of ['sh','ps1']) {
 const source=await read(`scripts/install.${extension}`);
 assert.equal(source,await read(`web/public/downloads/install.${extension}`),'public installer mirror');
 const expected=extension==='sh'?unixVersion:version;
 assert.ok(source.includes(`="${expected}"`) || source.includes(`= "${expected}"`),`install.${extension} version ${expected}`);
}
for(const path of ['web/app/downloads/page.tsx','web/app/downloads/PlatformDownloads.tsx']) {
 const source=await read(path);
 assert.ok(source.includes('package.json'),'website version must use package metadata');
 assert.doesNotMatch(source,/v\d+\.\d+\.\d+/,'no hardcoded product version in website copy');
}
for(const route of ['downloads','docs']) {
 const html=(await read(`web/.next/server/app/${route}.html`)).replace(/<!--.*?-->/g,'');
 assert.ok(html.includes(`v${version}`),`${route}: rendered version`);
 if(process.argv.includes('--artifacts')) assert.ok(html.includes(`/downloads/Noyce-v${version}-windows-x64.zip`),`${route}: archive link`);

 // Any other Noyce 1.x version in the page is stale; the current one is expected.
 const stale=[...html.matchAll(/v1\.\d+\.\d+/g)].map(m=>m[0]).filter(v=>v!==`v${version}`);
 assert.deepEqual(stale,[],'no obsolete product version in rendered routes');
}
// The built site sends download links to the release from its routing table, and builds no function under /downloads:
// one would run for every download link and, since every install reads /downloads/latest.json, for every update check.
const built=async name=>JSON.parse(await read(`web/.next/${name}`));
assert.deepEqual(Object.keys(await built('server/app-paths-manifest.json')).filter(page=>/^\/downloads?\//.test(page)),['/downloads/page'],'only the downloads page is built under /downloads');
assert.ok(Object.hasOwn((await built('prerender-manifest.json')).routes,'/downloads'),'the downloads page is static');
const {redirects,dynamicRoutes}=await built('routes-manifest.json');
assert.deepEqual(dynamicRoutes.filter(route=>/^\/downloads?\//.test(route.page)),[],'no dynamic route under /downloads');
for(const source of ['/download','/downloads/Noyce-Setup.exe']) assert.equal(redirects.find(rule=>rule.source===source)?.destination,`https://github.com/NoyceDev/noyce/releases/download/v${version}/Noyce-Setup.exe`,`${source}: redirect to the release`);
if(process.argv.includes('--artifacts')) for(const name of [`Noyce-v${version}-windows-x64.zip`,`noyce-v${version}-linux-x86_64.tar.gz`,`noyce-v${version}-linux-aarch64.tar.gz`,`SHA256SUMS-v${version}.txt`]) await access(new URL('web/public/downloads/'+name,root));
console.log(`PASS: v${version} version consistency${process.argv.includes("--artifacts") ? " and release artifact availability" : " (release artifact availability not checked)"}`);
