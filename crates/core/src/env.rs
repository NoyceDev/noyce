//! Environment variables after the Gnomcode to Noyce rename.
//!
//! Every setting is read as `NOYCE_<NAME>` first. When only the pre-rename
//! `GNOMCODE_<NAME>` is set, that value is used and a deprecation warning is logged once per
//! variable per process, so existing setups keep working while users switch over.

use std::collections::BTreeSet;
use std::env::VarError;
use std::ffi::OsString;
use std::sync::Mutex;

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

fn warn_legacy_once(name: &str) {
    static WARNED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let first = WARNED
        .lock()
        .map(|mut seen| seen.insert(name.to_owned()))
        .unwrap_or(false);
    if first {
        tracing::warn!(
            "{LEGACY_PREFIX}{name} is deprecated because Gnomcode is now Noyce; it still works for now. Rename it to {PREFIX}{name}."
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
