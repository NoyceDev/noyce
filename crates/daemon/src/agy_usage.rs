//! Verified, bounded native usage fallback; never an inference request.

use noyce_core::QuotaSnapshot;
use std::{process::Command, time::Duration};

fn at_least(version: &str, wanted: (u64, u64, u64)) -> bool {
    let parts: Vec<_> = version.trim().split('.').map(str::parse::<u64>).collect();
    matches!(parts.as_slice(), [Ok(major), Ok(minor), Ok(patch)] if (*major, *minor, *patch) >= wanted)
}

/// The one log every reading of the CLI at `gemini` (`~/.gemini`) writes over. The CLI starts a new
/// log of up to 0.5 MB each time it runs, and Noyce asks it every minute. The name sorts before the
/// dated ones, so [`cli_email`] reads the account from it first.
fn reading_log(gemini: &std::path::Path) -> std::path::PathBuf {
    gemini
        .join("antigravity-cli")
        .join("log")
        .join("cli-noyce.log")
}

/// Keeps the running-server source authoritative, with the verified CLI as fallback.
pub(crate) async fn fallback(
    current: Result<Vec<QuotaSnapshot>, String>,
) -> Result<Vec<QuotaSnapshot>, String> {
    fallback_with(
        current,
        || noyce_platform::executables::background_agent_command("agy"),
        reading_log(&crate::vendor_limits::gemini_home()).to_str(),
        Duration::from_secs(8),
    )
    .await
}

async fn output(
    mut command: Command,
    args: &[&str],
    cwd: &std::path::Path,
) -> Result<Vec<u8>, &'static str> {
    use tokio::io::AsyncReadExt as _;
    command
        .args(args)
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let mut command = tokio::process::Command::from(command);
    command.kill_on_drop(true);
    let mut child = command
        .spawn()
        .map_err(|_| "Antigravity CLI is unavailable")?;
    let stdout = child
        .stdout
        .take()
        .ok_or("Antigravity CLI output is unavailable")?;
    let mut bytes = Vec::new();
    stdout
        .take(64 * 1024 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| "Cannot read Antigravity usage")?;
    if bytes.len() > 64 * 1024 {
        return Err("Antigravity usage output is too large");
    }
    if !child
        .wait()
        .await
        .map_err(|_| "Antigravity usage did not finish")?
        .success()
    {
        return Err("Antigravity usage command failed");
    }
    Ok(bytes)
}

async fn fallback_with(
    current: Result<Vec<QuotaSnapshot>, String>,
    command: impl Fn() -> Command,
    log: Option<&str>,
    deadline: Duration,
) -> Result<Vec<QuotaSnapshot>, String> {
    if current.as_ref().is_ok_and(|rows| !rows.is_empty()) {
        return current;
    }
    probe(command, log, deadline).await
}

/// Files an Antigravity at `gemini` (`~/.gemini`) changes as it is used.
pub(crate) fn activity(gemini: &std::path::Path) -> Vec<std::path::PathBuf> {
    ["antigravity-cli", "antigravity"]
        .into_iter()
        .map(|surface| gemini.join(surface).join("conversations"))
        .collect()
}

/// Set while this computer's reading comes from the Antigravity app: the email the app named, if
/// any. `None` when the reading comes from the CLI.
static APP_READING: std::sync::Mutex<Option<Option<String>>> = std::sync::Mutex::new(None);

pub(crate) fn note_app_reading(app: Option<Option<String>>) {
    if let Ok(mut reading) = APP_READING.lock() {
        *reading = app;
    }
}

/// The account behind this computer's reading.
pub(crate) fn host_email(gemini: &std::path::Path) -> Option<String> {
    match APP_READING.lock().ok()?.clone() {
        Some(app) => app,
        None => cli_email(gemini),
    }
}

/// The account the Antigravity CLI at `gemini` (`~/.gemini`) runs as: the one its newest logs
/// say it signed in with (the sign-in itself may be in the system keyring), else the email in its
/// token file. `cli.log` is not used: in WSL it is a link Windows cannot follow.
pub(crate) fn cli_email(gemini: &std::path::Path) -> Option<String> {
    use std::io::Read as _;
    let cli = gemini.join("antigravity-cli");
    // Names carry the start time, so they sort by age.
    let mut logs: Vec<_> = std::fs::read_dir(cli.join("log"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name())
        .filter(|name| {
            let name = name.to_string_lossy();
            name.starts_with("cli-") && name.ends_with(".log")
        })
        .collect();
    logs.sort_unstable_by(|a, b| b.cmp(a));
    logs.iter()
        .take(5)
        .find_map(|name| {
            let mut head = Vec::new();
            std::fs::File::open(cli.join("log").join(name))
                .ok()?
                .take(256 * 1024)
                .read_to_end(&mut head)
                .ok()?;
            logged_email(&String::from_utf8_lossy(&head))
        })
        .or_else(|| {
            let file = std::fs::read(cli.join("antigravity-oauth-token-unified")).ok()?;
            let file: serde_json::Value = serde_json::from_slice(&file).ok()?;
            Some(file.get("id_token_email")?.as_str()?.to_owned())
        })
}

pub(crate) fn logged_email(log: &str) -> Option<String> {
    let (_, rest) = log.rsplit_once("applyAuthResult: email=")?;
    let email = rest.split([',', ' ', '\r', '\n']).next()?;
    email.contains('@').then(|| email.to_owned())
}

/// Each running WSL distro's Antigravity usage through its own `agy`, tagged `wsl:<distro>`.
/// A distro without a working agy is skipped quietly; each probe is bounded like the host's.
/// `(origin, used lately, reading)` per distro.
pub(crate) async fn wsl() -> Vec<(String, bool, Result<Vec<QuotaSnapshot>, String>)> {
    // wsl.exe, registry and WSL file reads: off the async workers, which answer /health.
    let commands = tokio::task::spawn_blocking(|| {
        noyce_platform::wsl::running_distros()
            .into_iter()
            .filter_map(|distro| {
                let geminis: Vec<_> =
                    noyce_platform::wsl::distro_homes(&noyce_platform::wsl::distro_share(&distro))
                        .iter()
                        .map(|home| home.join(".gemini"))
                        .filter(|gemini| gemini.is_dir())
                        .collect();
                if geminis.is_empty() {
                    return None;
                }
                let inner = noyce_pty::LaunchCommand {
                    executable: "agy".into(),
                    arguments: Vec::new(),
                };
                let wrapped = noyce_pty::wsl::wrap_with_env(&distro, "/tmp", &inner, &[]).ok()?;
                let used = geminis
                    .iter()
                    .any(|gemini| crate::vendor_limits::used_lately(&activity(gemini)));
                // Several homes: which one the CLI runs in is not known, so it names its own logs.
                let log = match geminis.as_slice() {
                    [gemini] => reading_log(gemini)
                        .to_str()
                        .and_then(noyce_core::wsl::unc_to_linux)
                        .map(|(_, path)| path),
                    _ => None,
                };
                Some((format!("wsl:{distro}"), used, wrapped, log))
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    let mut out = Vec::new();
    for (origin, used, wrapped, log) in commands {
        let command = || {
            let mut command = Command::new(&wrapped.executable);
            command.args(&wrapped.arguments);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt as _;
                command.creation_flags(0x0800_0000);
            }
            command
        };
        let reading = probe(command, log.as_deref(), Duration::from_secs(8)).await;
        out.push((origin, used, reading));
    }
    out
}

/// The host's reading with each distro's added under its origin. A distro that fails is left
/// out; the host's failure is the answer only when no distro had a reading either.
pub(crate) fn merge_origins(
    host: Result<Vec<QuotaSnapshot>, String>,
    distros: Vec<(String, Result<Vec<QuotaSnapshot>, String>)>,
) -> Result<Vec<QuotaSnapshot>, String> {
    let mut wsl = Vec::new();
    for (origin, rows) in distros {
        match rows {
            Ok(rows) => wsl.extend(rows.into_iter().map(|mut row| {
                row.origin.clone_from(&origin);
                row
            })),
            Err(error) => tracing::debug!("{origin} Antigravity limits skipped: {error}"),
        }
    }
    match host {
        Ok(mut rows) => {
            rows.extend(wsl);
            Ok(rows)
        }
        Err(error) if !wsl.is_empty() => {
            tracing::debug!("Antigravity limits on this computer unavailable: {error}");
            Ok(wsl)
        }
        Err(error) => Err(error),
    }
}

async fn probe(
    command: impl Fn() -> Command,
    log: Option<&str>,
    deadline: Duration,
) -> Result<Vec<QuotaSnapshot>, String> {
    tokio::time::timeout(deadline, async {
        let cwd = crate::commit_writer::quiet_folder()
            .map_err(|_| "Cannot create isolated Antigravity probe workspace")?;
        let version = output(command(), &["--version"], &cwd).await?;
        let version = String::from_utf8_lossy(&version);
        if !at_least(&version, (1, 5, 7)) {
            return Err("Antigravity usage fallback requires agy >= 1.5.7");
        }
        // 1.6.4 is the oldest release the option was tried on; an unknown one would fail the reading.
        let mut args = match log.filter(|_| at_least(&version, (1, 6, 4))) {
            Some(log) => vec!["--log-file", log],
            None => Vec::new(),
        };
        args.extend(["--output-format", "text", "-p=/usage"]);
        let bytes = output(command(), &args, &cwd).await?;
        let text =
            std::str::from_utf8(&bytes).map_err(|_| "Antigravity usage is not valid UTF-8")?;
        let rows = noyce_adapters::antigravity::parse_cli_usage(text, chrono::Utc::now());
        if rows.is_empty() {
            return Err("Antigravity returned no recognized usage windows");
        }
        Ok(rows)
    })
    .await
    .map_err(|_| "Antigravity usage probe timed out".to_owned())?
    .map_err(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn usage_probe_prefers_server_and_is_bounded_and_version_gated() {
        let dir = tempfile::tempdir().expect("test directory");
        let exe = dir
            .path()
            .join(format!("fake-agy{}", std::env::consts::EXE_SUFFIX));
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("workspace")
            .join("fixtures")
            .join("antigravity")
            .join("cli-1.5.7")
            .join("fake_usage_cli.rs");
        let compiled = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .arg("--edition=2024")
            .arg(source)
            .arg("-o")
            .arg(&exe)
            .output()
            .expect("compile fixture");
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let marker = dir.path().join("calls.txt");
        let command = |mode: &str, version: &str| {
            let mut command = Command::new(&exe);
            command
                .env("NOYCE_FAKE_USAGE_MODE", mode)
                .env("NOYCE_FAKE_USAGE_VERSION", version)
                .env("NOYCE_FAKE_USAGE_MARKER", &marker);
            command
        };
        let existing = QuotaSnapshot {
            provider: "antigravity".into(),
            limit_id: "existing".into(),
            window: noyce_core::QuotaWindow::Weekly,
            used_pct: 20.0,
            resets_at: None,
            plan: None,
            basis: noyce_core::TrustLevel::Api,
            observed_at: chrono::Utc::now(),
            origin: String::new(),
        };
        assert_eq!(
            fallback_with(
                Ok(vec![existing.clone()]),
                || command("", "1.5.7"),
                None,
                Duration::from_secs(8)
            )
            .await
            .expect("server reading"),
            vec![existing]
        );
        assert!(
            !marker.exists(),
            "good server reading must not start any CLI"
        );
        let rows = fallback_with(
            Err("no server".into()),
            || command("", "1.5.7"),
            None,
            Duration::from_secs(8),
        )
        .await
        .expect("native usage");
        assert_eq!(rows.len(), 5);
        let calls = std::fs::read_to_string(&marker).expect("calls");
        assert!(
            calls
                .lines()
                .next()
                .expect("version call")
                .ends_with("|--version")
        );
        assert!(
            calls
                .lines()
                .nth(1)
                .expect("usage call")
                .ends_with("|--output-format|text|-p=/usage")
        );
        // In one folder that stays, never a new temp folder for each reading.
        let folder = std::fs::read_to_string(dir.path().join("calls.txt.folder")).expect("folder");
        let quiet = noyce_ingest::agent_writer_folder();
        assert_eq!(
            std::path::PathBuf::from(folder),
            quiet.canonicalize().expect("kept")
        );
        // One that can name its log writes every reading to the same file, which also says who is
        // signed in: a reading a minute left a log of up to 0.5 MB each.
        let gemini = dir.path().join(".gemini");
        let logs = gemini.join("antigravity-cli").join("log");
        std::fs::create_dir_all(&logs).expect("logs");
        let log = reading_log(&gemini).display().to_string();
        for _ in 0..2 {
            let rows = probe(|| command("", "1.6.4"), Some(&log), Duration::from_secs(8)).await;
            assert_eq!(rows.expect("reading").len(), 5);
        }
        assert_eq!(std::fs::read_dir(&logs).expect("logs").count(), 1);
        std::fs::write(
            logs.join("cli-20261222_080000.log"),
            "x applyAuthResult: email=before@x.com, authMethod=consumer\n",
        )
        .expect("older log");
        assert_eq!(cli_email(&gemini).as_deref(), Some("dev@x.com"));
        std::fs::remove_file(&marker).expect("reset marker");
        assert!(
            fallback_with(
                Err("no server".into()),
                || command("", "1.5.6"),
                None,
                Duration::from_secs(8)
            )
            .await
            .is_err()
        );
        let calls = std::fs::read_to_string(&marker).expect("version only");
        assert_eq!(
            calls.lines().count(),
            1,
            "older versions must never receive /usage"
        );
        for mode in ["fail", "malformed", "large"] {
            assert!(
                fallback_with(
                    Err("no server".into()),
                    || command(mode, "1.5.7"),
                    None,
                    Duration::from_secs(8)
                )
                .await
                .is_err(),
                "{mode}"
            );
        }
        std::fs::remove_file(&marker).expect("reset timeout marker");
        let started = std::time::Instant::now();
        assert!(
            fallback_with(
                Err("no server".into()),
                || command("hang", "1.5.7"),
                None,
                Duration::from_secs(3)
            )
            .await
            .is_err()
        );
        assert!(started.elapsed() < Duration::from_secs(6));
        let calls = std::fs::read_to_string(&marker).expect("hung CLI calls");
        let last = calls.lines().last().expect("usage process");
        assert!(last.ends_with("|--output-format|text|-p=/usage"));
        let pid: u32 = last
            .split('|')
            .next()
            .expect("pid")
            .parse()
            .expect("process ID");
        for _ in 0..20 {
            if !noyce_platform::process_is_alive(pid) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(
            !noyce_platform::process_is_alive(pid),
            "timed-out owned probe must exit"
        );
    }
}

#[cfg(test)]
mod merge_tests {
    use super::*;

    fn row(limit: &str) -> QuotaSnapshot {
        QuotaSnapshot {
            provider: "antigravity".into(),
            limit_id: limit.into(),
            window: noyce_core::QuotaWindow::Weekly,
            used_pct: 10.0,
            resets_at: None,
            plan: None,
            basis: noyce_core::TrustLevel::Api,
            observed_at: chrono::Utc::now(),
            origin: String::new(),
        }
    }

    #[test]
    fn distro_readings_carry_their_origin_beside_the_host() {
        let rows = merge_origins(
            Ok(vec![row("host")]),
            vec![
                ("wsl:Ubuntu".into(), Ok(vec![row("distro")])),
                ("wsl:Debian".into(), Err("no agy".into())),
            ],
        )
        .expect("rows");
        let origins: Vec<_> = rows
            .iter()
            .map(|q| (q.limit_id.as_str(), q.origin.as_str()))
            .collect();
        assert_eq!(origins, [("host", ""), ("distro", "wsl:Ubuntu")]);
    }

    #[test]
    fn a_distro_reading_stands_when_the_host_has_none() {
        let rows = merge_origins(
            Err("not running".into()),
            vec![("wsl:Ubuntu".into(), Ok(vec![row("distro")]))],
        )
        .expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].origin, "wsl:Ubuntu");
        assert_eq!(
            merge_origins(
                Err("not running".into()),
                vec![("wsl:Ubuntu".into(), Err("no agy".into()))]
            ),
            Err("not running".to_owned())
        );
    }
}

#[cfg(test)]
mod email_tests {
    use super::cli_email;

    #[test]
    fn the_cli_account_is_the_newest_logged_sign_in_else_the_token_files() {
        let dir = tempfile::tempdir().expect("dir");
        let cli = dir.path().join("antigravity-cli");
        std::fs::create_dir_all(cli.join("log")).expect("log dir");
        assert_eq!(cli_email(dir.path()), None);
        std::fs::write(
            cli.join("antigravity-oauth-token-unified"),
            r#"{"token":{"access_token":"SECRET"},"id_token_email":"file@x.com"}"#,
        )
        .expect("token file");
        assert_eq!(cli_email(dir.path()).as_deref(), Some("file@x.com"));
        let log = |name: &str, body: &str| {
            std::fs::write(cli.join("log").join(name), body).expect("log");
        };
        let line = |email: &str| {
            format!(
                "I1222 08:09:31.049518 1 server_oauth.go:385] applyAuthResult: email={email}, authMethod=consumer, quotaProject=\r\n"
            )
        };
        log("cli-20261221_080000.log", &line("old@x.com"));
        log(
            "cli-20261222_080000.log",
            &(line("before@x.com") + &line("now@x.com")),
        );
        // Just started: not signed in yet, so the run before it decides.
        log("cli-20261222_090000.log", "starting\n");
        assert_eq!(cli_email(dir.path()).as_deref(), Some("now@x.com"));
    }
}

#[cfg(test)]
mod version_tests {
    #[test]
    fn usage_versions_accept_supported_releases() {
        assert!(super::at_least("1.5.7", (1, 5, 7)));
        assert!(super::at_least("1.5.27", (1, 5, 7)));
        assert!(super::at_least("2.0.0", (1, 5, 7)));
        assert!(!super::at_least("1.5.6", (1, 5, 7)));
        assert!(!super::at_least("invalid", (1, 5, 7)));
        assert!(!super::at_least("1.5.7-beta", (1, 5, 7)));
    }
}
