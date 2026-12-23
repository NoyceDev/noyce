# Release checklist

## Download and platform facts

`web/platforms.json` holds the desktop installer for each platform, the CLI-only platforms and the facts every page repeats (native Windows on ARM build, which desktops update themselves, Windows signing). `web/test/platform-facts.test.mjs` fails when a page disagrees with it.

1. Compare the installers in `web/platforms.json` with the release: `gh release view v<version> --json assets --jq '.assets[].name'`.
2. If a release adds, renames or drops a download, or changes signing, updates or how a package is built, edit `web/platforms.json` first, then the pages the test names, until `cd web && npm test` passes.
3. After checking a page against the release, move its "Last verified: <date> (v<version>)" line (`docs/PLATFORMS.md`, `docs/PRODUCT.md`, `docs/FEATURES.md`, `README.md`, `docs/readme/README.*.md`) or the `updated` date on its docs page. Between releases, a page checked against unreleased changes on `main` says "(main after v<version>)" instead.
