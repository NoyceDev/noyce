# Contributing to Noyce

Noyce is licensed under the Apache License 2.0. Read [`AGENTS.md`](../AGENTS.md) first: it holds the invariants (no telemetry, fail open, loopback only, a trust level kept with every number, business logic in Rust) and the repo map.

## Workflow

1. Open an issue for anything beyond a small fix.
2. Branch from `main` (`feat/...`, `fix/...`, `docs/...`). Never commit to `main`.
3. Keep commits small. Use Conventional Commits: `feat(adapters): ...`.
4. Run the local gate before opening a pull request:
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - `cargo deny check`
   - For `web/` changes: `npm ci`, `npm run lint`, `npm run typecheck`, `npm test`. After changing `web/app-ui`, run `node scripts/build-local-console.mjs` and commit the rebuilt `crates/daemon/src/app-ui.js`. Console e2e: `npm run test:e2e` with `NOYCE_BINARY` pointing at a built `noyce`.
   - For `apps/desktop/` changes: `npm ci`, `npm run lint`, `npm run typecheck`, `npm test`.
   - On Windows, `scripts/check-local.ps1` runs these together (see [AGENTS.md](../AGENTS.md) for its flags).

## Developer Certificate of Origin

Sign off every commit with `git commit -s`. This certifies the [DCO](https://developercertificate.org/): you wrote the change or have the right to submit it under Apache-2.0. Pull requests with unsigned commits are not merged.

## Contributor License Agreement

First-time contributors also sign the [Contributor License Agreement](CLA.md). The CLA Assistant bot comments on your first pull request with a link; signing with your GitHub account covers that and every later contribution. You keep ownership of your work. Pull requests are merged only after the CLA check passes.

## Style

No emojis anywhere (code, docs, UI, commits). Fixtures must be anonymized with the script named in [`AGENTS.md`](../AGENTS.md); never commit raw personal logs.

Maintainers: the site's `/api/report` route (`web/app/api/report/route.ts`) emails problem reports through Resend. It needs `RESEND_API_KEY` and optionally `REPORT_INBOX` in the site's environment; the desktop posts to it through the daemon, and `NOYCE_REPORT_URL` points a daemon at another address for testing.

Building and testing asks noyce.dev for nothing. A development build does not check for updates or download the price list unless it runs with `NOYCE_AUTO_UPDATE=1`, and the test harnesses (`crates/cli/tests/common`, `web/e2e/daemon.ts`) set `NOYCE_AUTO_UPDATE=0` for the programs they start, also for a release build. `NOYCE_PUSH_URL` points the notifications a signed-in daemon posts at a copy of the site on this computer (`http://127.0.0.1:...`).

By contributing you agree to follow [`CODE_OF_CONDUCT.md`](../CODE_OF_CONDUCT.md).
