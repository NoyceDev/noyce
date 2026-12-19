//! Verified, bounded native usage fallback; never an inference request.

use noyce_core::QuotaSnapshot;
use std::{process::Command, time::Duration};

fn supported_version(version: &str) -> bool {
    let parts: Vec<_> = version.trim().split('.').map(str::parse::<u64>).collect();
    matches!(parts.as_slice(), [Ok(major), Ok(minor), Ok(patch)] if (*major, *minor, *patch) >= (1, 5, 7))
}

/// Keeps the running-server source authoritative, with the verified CLI as fallback.
pub(crate) async fn fallback(
    current: Result<Vec<QuotaSnapshot>, String>,
) -> Result<Vec<QuotaSnapshot>, String> {
    fallback_with(
        current,
        || noyce_platform::executables::background_agent_command("agy"),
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
    deadline: Duration,
) -> Result<Vec<QuotaSnapshot>, String> {
    if current.as_ref().is_ok_and(|rows| !rows.is_empty()) {
        return current;
    }
    probe(command, deadline).await
}

/// Files an Antigravity at `gemini` (`~/.gemini`) changes as it is used.
pub(crate) fn activity(gemini: &std::path::Path) -> Vec<std::path::PathBuf> {
    ["antigravity-cli", "antigravity"]
        .into_iter()
        .map(|surface| gemini.join(surface).join("conversations"))
        .collect()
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
                Some((format!("wsl:{distro}"), used, wrapped))
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    let mut out = Vec::new();
    for (origin, used, wrapped) in commands {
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
        out.push((origin, used, probe(command, Duration::from_secs(8)).await));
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
    deadline: Duration,
) -> Result<Vec<QuotaSnapshot>, String> {
    tokio::time::timeout(deadline, async {
        let cwd = tempfile::tempdir()
            .map_err(|_| "Cannot create isolated Antigravity probe workspace")?;
        let version = output(command(), &["--version"], cwd.path()).await?;
        if !std::str::from_utf8(&version).is_ok_and(supported_version) {
            return Err("Antigravity usage fallback requires agy >= 1.5.7");
        }
        let bytes = output(
            command(),
            &["--output-format", "text", "-p=/usage"],
            cwd.path(),
        )
        .await?;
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
        std::fs::remove_file(&marker).expect("reset marker");
        assert!(
            fallback_with(
                Err("no server".into()),
                || command("", "1.5.6"),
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
mod version_tests {
    #[test]
    fn usage_versions_accept_supported_releases() {
        assert!(super::supported_version("1.5.7"));
        assert!(super::supported_version("1.5.27"));
        assert!(super::supported_version("2.0.0"));
        assert!(!super::supported_version("1.5.6"));
        assert!(!super::supported_version("invalid"));
        assert!(!super::supported_version("1.5.7-beta"));
    }
}
