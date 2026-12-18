//! Environment variables after the Gnomcode to Noyce rename.
//!
//! Every setting is read as `NOYCE_<NAME>` first. When only the pre-rename
//! `GNOMCODE_<NAME>` is set, that value is used and a deprecation warning is logged once per
//! variable per process, so existing setups keep working while users switch over.

use std::collections::BTreeSet;
use std::env::VarError;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Prefix of every current Noyce environment variable.
pub const PREFIX: &str = "NOYCE_";
/// Prefix used before the rename, still honoured as a fallback.
pub const LEGACY_PREFIX: &str = "GNOMCODE_";

/// Where a looked-up value came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// `NOYCE_<NAME>` was set.
    Current(OsString),
    /// Only the deprecated `GNOMCODE_<NAME>` was set.
    Legacy(OsString),
}

/// Looks up `name` (without prefix) through `get`, preferring the current prefix. An empty
/// `NOYCE_<NAME>` does not hide a non-empty `GNOMCODE_<NAME>` (installers and shells often
/// export new variables blank).
pub fn lookup(name: &str, get: impl Fn(&str) -> Option<OsString>) -> Option<Source> {
    let current = get(&format!("{PREFIX}{name}"));
    if let Some(value) = current.as_ref().filter(|value| !value.is_empty()) {
        return Some(Source::Current(value.clone()));
    }
    match get(&format!("{LEGACY_PREFIX}{name}")) {
        Some(legacy) if !legacy.is_empty() => Some(Source::Legacy(legacy)),
        legacy => current.map(Source::Current).or(legacy.map(Source::Legacy)),
    }
}

/// Reads `NOYCE_<name>`, falling back to the deprecated `GNOMCODE_<name>`.
pub fn var_os(name: &str) -> Option<OsString> {
    match lookup(name, |key| std::env::var_os(key))? {
        Source::Current(value) => Some(value),
        Source::Legacy(value) => {
            warn_legacy_once(name);
            Some(value)
        }
    }
}

/// Like [`std::env::var`] for `NOYCE_<name>`, with the `GNOMCODE_<name>` fallback.
pub fn var(name: &str) -> Result<String, VarError> {
    var_os(name)
        .ok_or(VarError::NotPresent)?
        .into_string()
        .map_err(VarError::NotUnicode)
}

/// Reads a variable that names one of the person's own folders (`HOME`, `USERPROFILE`,
/// `APPDATA`, `CODEX_HOME`, `NOYCE_HOME`, ...): `None` when unset or blank. Every such read goes
/// through here (a test checks the source) so that tests can never reach the real folders: see
/// [`user_path`].
#[must_use]
pub fn user_dir(name: &str) -> Option<PathBuf> {
    user_path(PathBuf::from(std::env::var_os(name)?))
}

/// `path` as one of the person's own folders, trimmed; `None` when blank. In a cargo test binary
/// (unit or integration) a folder outside the system temp folder counts as unset, so a test
/// reads and writes only folders it made, or the shared [`home_dir`] stand-in, never the real
/// home, data folder or agent folders.
#[must_use]
pub fn user_path(path: PathBuf) -> Option<PathBuf> {
    let path = match path.to_str() {
        Some(text) => PathBuf::from(text.trim()),
        None => path,
    };
    let temp = std::env::temp_dir();
    (!path.as_os_str().is_empty() && allowed(&path, in_test_binary(), &temp)).then_some(path)
}

fn allowed(path: &Path, in_test: bool, temp: &Path) -> bool {
    !in_test || path.starts_with(temp)
}

/// The person's home folder: `HOME`, else `USERPROFILE`. A cargo test binary without a home in
/// the temp folder gets its own `target/<profile>/noyce-test-home-<process id>` instead, so
/// nothing one test binary or run leaves (the file secret store, state files) reaches another.
/// It is not under the temp folder, which Noyce files as a scratch project.
#[must_use]
pub fn home_dir() -> PathBuf {
    user_dir("HOME")
        .or_else(|| user_dir("USERPROFILE"))
        .or_else(test_home)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// This test binary's own home, emptied when first used, since an earlier process may have had
/// the same id. Homes of earlier runs a day old or more are removed too (best effort).
fn test_home() -> Option<PathBuf> {
    static HOME: OnceLock<Option<PathBuf>> = OnceLock::new();
    HOME.get_or_init(|| {
        if !in_test_binary() {
            return None;
        }
        let exe = std::env::current_exe().ok()?;
        let profile = cargo_test_profile(&exe)?;
        for entry in std::fs::read_dir(profile).into_iter().flatten().flatten() {
            let stale = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|at| at.elapsed().ok())
                .is_some_and(|age| age.as_secs() >= 24 * 60 * 60);
            if stale && entry.file_name().to_string_lossy().starts_with(TEST_HOME) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
        let home = profile.join(format!("{TEST_HOME}{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        Some(home)
    })
    .clone()
}

const TEST_HOME: &str = "noyce-test-home-";

/// Whether this process is a cargo test binary: cargo builds unit and integration tests into
/// `target/<profile>/deps` as `<crate>-<16 hex digit hash>`, where no installed or `cargo run`
/// copy of Noyce lives. This holds for every crate's tests, unlike `cfg(test)`, which a
/// dependency is never built with. It reads the process's own path once and lives here, not in
/// `platform`, because `store` (which does not depend on `platform`) resolves folders through
/// [`user_dir`] too.
#[must_use]
pub fn in_test_binary() -> bool {
    static TEST: OnceLock<bool> = OnceLock::new();
    *TEST
        .get_or_init(|| std::env::current_exe().is_ok_and(|exe| cargo_test_profile(&exe).is_some()))
}

/// `target/<profile>` when `exe` is in one of cargo's test binary layouts, named
/// `<name>-<16 hex digits>[.exe]`:
/// - `<profile>/deps/<name>-<hash>`;
/// - `<profile>/build/<package>/<hash>/out/<name>-<hash>`, the build-dir layout newer cargo uses,
///   where the folder above `out` carries the same hash.
///
/// A program merely installed in a folder named `deps` or `out` has no such hash.
fn cargo_test_profile(exe: &Path) -> Option<&Path> {
    let (name, hash) = exe.file_stem()?.to_str()?.rsplit_once('-')?;
    let hashed = !name.is_empty()
        && hash.len() == 16
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !hashed {
        return None;
    }
    let parent = exe.parent()?;
    if parent.file_name()? == "deps" {
        return parent.parent();
    }
    let hashed_dir = parent.parent()?;
    let build = hashed_dir.parent()?.parent()?;
    (parent.file_name()? == "out"
        && hashed_dir.file_name()? == hash
        && build.file_name()? == "build")
        .then(|| build.parent())?
}

fn warn_legacy_once(name: &str) {
    static WARNED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let first = WARNED
        .lock()
        .map(|mut seen| seen.insert(name.to_owned()))
        .unwrap_or(false);
    if first {
        tracing::warn!(
            "{LEGACY_PREFIX}{name} is a deprecated name; it still works for now. Rename it to {PREFIX}{name}."
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_binary_keeps_only_folders_in_temp() {
        let temp = Path::new("/tmp");
        assert!(in_test_binary());
        assert!(allowed(Path::new("/tmp/x/.codex"), true, temp));
        assert!(!allowed(Path::new("/home/me/.codex"), true, temp));
        assert!(allowed(Path::new("/home/me/.codex"), false, temp));
        let home = home_dir();
        assert!(
            home.starts_with(std::env::temp_dir())
                || home
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(TEST_HOME)),
            "{}",
            home.display()
        );
        assert_eq!(user_path(PathBuf::from("  ")), None);
    }

    /// Only cargo's own test binary layout counts: a real install in a folder that happens to
    /// be named `deps` keeps the person's home and agent folders.
    #[test]
    fn only_cargos_test_binaries_count_as_tests() {
        for test in [
            "/w/target/debug/deps/noyce_core-71144725b8a8a44d",
            "/w/target/release/deps/approval_hook-0123456789abcdef",
        ] {
            assert_eq!(
                cargo_test_profile(Path::new(test)),
                Path::new(test).parent().and_then(Path::parent),
                "{test}"
            );
        }
        // Newer cargo's build-dir layout: the folder above `out` carries the binary's own hash.
        assert_eq!(
            cargo_test_profile(Path::new(
                "/w/target/debug/build/noyce-core/bc0b02e2ccbbc117/out/noyce_core-bc0b02e2ccbbc117"
            )),
            Some(Path::new("/w/target/debug"))
        );
        let windows = Path::new("C:").join("w").join("deps");
        assert_eq!(
            cargo_test_profile(&windows.join("noyce_daemon-0123456789abcdef.exe")),
            windows.parent()
        );
        for real in [
            "/opt/vendor/deps/noyce",
            "/opt/vendor/deps/noyce-hook",
            "/opt/vendor/deps/noyce.exe",
            "/w/target/debug/noyce",
            "/opt/vendor/deps/noyce-0123456789ABCDEF",
            "/opt/vendor/deps/-0123456789abcdef",
            "/w/target/debug/noyce-0123456789abcdef",
            "/opt/vendor/out/noyce-0123456789abcdef",
            "/w/target/debug/build/noyce/0000000000000000/out/noyce-0123456789abcdef",
            "/w/target/debug/elsewhere/noyce/0123456789abcdef/out/noyce-0123456789abcdef",
        ] {
            assert_eq!(cargo_test_profile(Path::new(real)), None, "{real}");
        }
    }

    /// Each test binary gets its own home beside the build, so files one leaves (a secret
    /// store, state files) never reach another binary or a later run.
    #[test]
    fn each_test_process_gets_its_own_home() {
        if user_dir("HOME").is_none() && user_dir("USERPROFILE").is_none() {
            let exe = std::env::current_exe().expect("exe");
            let profile = cargo_test_profile(&exe).expect("profile");
            assert_eq!(
                home_dir(),
                profile.join(format!("noyce-test-home-{}", std::process::id()))
            );
        }
    }

    /// Product code reads per-user folder variables only through [`user_dir`], so no test can
    /// reach the real ones. Test-only files and inline test modules may set or read them.
    #[test]
    fn per_user_folders_are_read_only_through_user_dir() {
        const NAMES: [&str; 16] = [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
            "XDG_CACHE_HOME",
            "CLAUDE_CONFIG_DIR",
            "CODEX_HOME",
            "GEMINI_HOME",
            "OPENCODE_HOME",
            "NOYCE_HOME",
            "GNOMCODE_HOME",
            "SPAWNT_HOME",
            "NVM_DIR",
        ];
        fn walk(dir: &Path, files: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, files);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    files.push(path);
                }
            }
        }
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        for krate in std::fs::read_dir(&crates).expect("crates").flatten() {
            walk(&krate.path().join("src"), &mut files);
        }
        assert!(files.len() > 50, "found only {} source files", files.len());
        let mut found = Vec::new();
        for file in files {
            let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name == "tests.rs"
                || name.ends_with("_tests.rs")
                || file.ends_with("core/src/env.rs")
            {
                continue;
            }
            let text = std::fs::read_to_string(&file).expect("source");
            let product = text.split("#[cfg(test)]\nmod ").next().unwrap_or("");
            for var in NAMES {
                for call in [format!("var(\"{var}\")"), format!("var_os(\"{var}\")")] {
                    for (at, _) in product.match_indices(&call) {
                        if !product[..at].ends_with("noyce_core::env::") {
                            found.push(format!("{}: {call}", file.display()));
                        }
                    }
                }
            }
        }
        assert!(
            found.is_empty(),
            "read these through noyce_core::env::user_dir: {found:#?}"
        );

        // A built binary is not a test binary: integration tests start it only through their
        // `tests/common` helper, which points every per-user folder into a temp home.
        let mut tests = Vec::new();
        for krate in std::fs::read_dir(&crates).expect("crates").flatten() {
            walk(&krate.path().join("tests"), &mut tests);
        }
        let direct: Vec<_> = tests
            .iter()
            .filter(|file| !file.components().any(|part| part.as_os_str() == "common"))
            .filter(|file| {
                std::fs::read_to_string(file).is_ok_and(|text| text.contains("CARGO_BIN_EXE_"))
            })
            .collect();
        assert!(
            direct.is_empty(),
            "start the binary through tests/common: {direct:#?}"
        );
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |key| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.into())
    }

    #[test]
    fn prefers_current_name() {
        let get = env(&[("NOYCE_HOME", "new"), ("GNOMCODE_HOME", "old")]);
        assert_eq!(lookup("HOME", get), Some(Source::Current("new".into())));
    }

    #[test]
    fn falls_back_to_legacy_name() {
        let get = env(&[("GNOMCODE_HOME", "old")]);
        assert_eq!(lookup("HOME", get), Some(Source::Legacy("old".into())));
    }

    #[test]
    fn missing_when_neither_is_set() {
        assert_eq!(lookup("HOME", env(&[("OTHER", "x")])), None);
    }

    #[test]
    fn real_lookup_reports_absent_variables() {
        assert_eq!(
            var("TEST_SURELY_UNSET_VARIABLE_5F2A"),
            Err(VarError::NotPresent)
        );
        warn_legacy_once("X");
        warn_legacy_once("X");
    }

    #[test]
    fn empty_current_value_does_not_hide_legacy_value() {
        let get = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| OsString::from(*v))
            }
        };
        assert_eq!(
            lookup("HOME", get(&[("NOYCE_HOME", ""), ("GNOMCODE_HOME", "/g")])),
            Some(Source::Legacy("/g".into()))
        );
        assert_eq!(
            lookup("HOME", get(&[("NOYCE_HOME", ""), ("GNOMCODE_HOME", "")])),
            Some(Source::Current("".into()))
        );
        assert_eq!(
            lookup(
                "HOME",
                get(&[("NOYCE_HOME", "/n"), ("GNOMCODE_HOME", "/g")])
            ),
            Some(Source::Current("/n".into()))
        );
    }
}
