# Release update signing

The Rust daemon owns update trust. Set `NOYCE_UPDATE_PUBLIC_KEY` to the release Ed25519 public key as 64 hexadecimal characters **before compiling Rust**. Release binaries and installers for every platform, Windows included, are built by GitHub Actions (`ci.yml` with `package=true`, and `npm-release-build.yml`), which set it from the repository variable `GNOMCODE_UPDATE_PUBLIC_KEY`. `option_env!` embeds the value in the daemon. Cargo tracks changes to this compiler environment input. Confirm the resulting binary, not only the build shell, in the smoke checklist.

An embedded key always wins over the runtime environment. Unsetting, replacing or blanking the runtime variable cannot disable the embedded requirement. An empty or malformed embedded value refuses every installer; the application and existing agents remain usable. With no embedded key, the existing optional runtime-key behavior remains for development compatibility. A release build must embed the reviewed public key.

Every release build job fails closed: it stops before compiling unless `NOYCE_UPDATE_PUBLIC_KEY` is exactly 64 hexadecimal characters. Development builds do not run those jobs and are unaffected. The CI job `embedded-key` compiles the daemon tests with the RFC 8032 test public key and runs the ignored embedded-key regression with the variable unset and then set to a different value.

## Key custody

The release owner supplies an existing Ed25519 signing key through an approved secret manager or encrypted offline vault. Keep the private key outside the source tree, worktrees, artifact directories, cloud-synced folders and chat. Restrict filesystem access to the release account. Keep a separately encrypted recovery backup with an owner-approved recovery procedure. Never commit, upload, print or paste the private key into a command, PR, session log or chat. This runbook does not generate a real key.

For signing, supply exactly one source in the secure release process:

- `NOYCE_UPDATE_PRIVATE_KEY_FILE`: absolute path to the owner-provided unencrypted PEM, materialized only for signing with restrictive access; securely remove that temporary material through the secret manager afterward.
- `NOYCE_UPDATE_PRIVATE_KEY`: PEM injected directly by the secret manager into the signing subprocess environment. Do not type it into shell history. Prefer the file source when environment inheritance or process inspection is a concern.

Do not pass a private-key variable to the Rust/Electron build, and never give it to CI: no workflow holds it, and signing stays a step on the owner's machine. Clear it after the signing subprocess exits. The signer never prints key material and accepts only Ed25519. Its derived public key must match `NOYCE_UPDATE_PUBLIC_KEY` from the release build.

## Offline signing procedure

1. Build the reviewed release using the public key only. CI builds it from the merged release commit, before any tag, and runs the packaged checks, notices and SHA-256 generation. Any later byte change requires new hashes and signatures.
2. Prepare the update manifest. On `main` at the merged release commit, `node scripts/release/prepare-windows-release.mjs` starts `ci.yml` (`package=true`) and `npm-release-build.yml` on `main` (or reuses runs given with `--package-run <id> --npm-run <id>`), checks that each run built that commit (it stops if `main` has moved past it), waits for the packaging jobs, and downloads into `web/public/downloads` the Windows x64 setup, `noyce.exe`, the Windows zip, the notices and `SHA256SUMS-vX.Y.Z.txt` (artifact `release-windows-x64`) and the Windows on ARM setup `Noyce-Setup-arm64.exe` (artifact `desktop-windows-11-arm-arm64`). It then runs `node scripts/release/prepare-update-manifest.mjs <assets-directory> <manifest.json>` and `node scripts/release/add-arm64-to-manifest.mjs <assets-directory> <manifest.json>`, which write `web/public/downloads/latest.json` (served at `noyce.dev/downloads/latest.json`). It holds the real stable `version`, the relay URL from `web/branding.json`, a `platforms` entry for the Windows x64 (`win32-x64`) and Windows on ARM (`win32-arm64`) setups, because those are the only installers the desktop installs itself, and the `android-console` bundle. Never add a macOS or Linux archive. `add-arm64-to-manifest.mjs` removes any old signatures, so the manifest cannot ship half-signed. Each entry names an actual installer using `url`, `sha256` and optionally `file_name`. Do not publish a manifest with fabricated hashes or placeholder signatures.
3. With the private source injected securely and the matching public variable set, run:

   ```powershell
   node scripts/release/sign-update-manifest.mjs <manifest.json> <assets-directory>
   ```

   The two paths are explicit release inputs. The script reads the corresponding local files, rejects checksum mismatches, writes `version_signature` (over `noyce-update-version:<version>`), each asset's 128-character hexadecimal `signature` (over the raw asset bytes), and each asset's 128-character hexadecimal `asset_signature` (over `noyce-update-asset:v1\n<version>\n<platform>\n<sha256>` with lowercase hex `sha256`), then atomically replaces the manifest only after all assets pass. A stale `.signed-part` file prevents overwrite; inspect it before removing it.
4. Independently review the final manifest and verify the signatures with the embedded-key candidate. `signature` covers the raw asset bytes, `version_signature` binds `manifest.version`, and `asset_signature` binds `version`, `platform`, and `sha256` together to prevent cross-version or cross-platform downgrade replay; the remaining envelope fields (`pub_date`, `notes_url`, `remote_relay_url`) are unsigned. HTTPS origin checks and monotonic version selection remain required. This is update authenticity, not Windows Authenticode, macOS notarization or approval to publish.
5. A reviewer checks hashes, signatures, packaged smoke results and caveats, and the release owner signs off before any tag, manifest, installer or GitHub release is uploaded. The order is: merge, prepare (CI build), smoke test, sign, tag, finish, so a failed build or smoke test never uses up a version tag. No command here publishes anything. After sign-off, `scripts/release/finish-cross-platform-release.mjs` refuses to run unless `latest.json` is signed for the version being released, and it stops before publishing unless the CI runs it is given built the commit the tag points at and the manifest's Windows installers are the ones from that run.

## Rotation and recovery

Keep a dated inventory of public-key fingerprints, release versions and owner approval; never include private material. For planned rotation, ship a bridge update signed with the old private key whose new binary embeds the new public key. Keep the old key available securely until the supported old-client upgrade path is resolved. Old clients cannot authenticate a new-key-only artifact automatically. Test both old-to-bridge and bridge-to-new updates before retiring the old signer. A single pinned key does not support simultaneous trusted keys.

If the old private key is lost or compromised, stop publication and obtain an independently trusted manual installer and update procedure from the release owner. Do not disable signature checking or distribute a replacement key through an unauthenticated manifest. Existing application use continues while automatic installation is blocked.

## Regression commands

`node --test scripts/release/sign-update-manifest.test.mjs scripts/release/prepare-update-manifest.test.mjs` checks that absent/conflicting sources cannot alter the manifest or print a supplied sentinel. A valid owner-key signing roundtrip remains a release-time check; no private test key is generated or committed.

For the Rust embedded-key regression, compile daemon library tests with `NOYCE_UPDATE_PUBLIC_KEY=d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a` (RFC 8032 test vector public key only), using `cargo test -p noyce-daemon --lib --no-run --message-format=json`. Find the `noyce_daemon` test executable in Cargo's compiler-artifact output. Unset the variable **before running that executable**, then run it with `embedded_key_requires_signature_despite_runtime_override --ignored --nocapture`. Repeat with a different runtime public value. Both runs must reject unsigned, invalid-signature and tampered bytes while accepting the RFC signature. No private key is needed. Do not ship that test public key. Rebuild the actual candidate with the reviewed release public key afterward.
