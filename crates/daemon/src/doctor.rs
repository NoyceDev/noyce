//! Environment and runtime diagnostics for `noyce doctor` and `GET /api/v1/doctor`.

use chrono::{DateTime, Utc};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt as _;

#[path = "doctor_network.rs"]
pub mod network;

const FIVE_GIB: u64 = 5 * 1024 * 1024 * 1024;
const HUNDRED_MIB: u64 = 100 * 1024 * 1024;
const CLAUDE_REFRESH_WARN_MS: i64 = 30 * 60 * 1000;
const READING_STALE_SECS: i64 = 15 * 60;
const CLI_PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const CLI_OUTPUT_CAP: u64 = 4096;

/// Diagnostic severity for a single check or the overall report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    /// Check passed with no action needed.
    Ok,
    /// Non-fatal issue or unconfigured optional capability.
    Warn,
    /// Actionable failure; `noyce doctor` exits non-zero.
    Fail,
}

/// One diagnostic check result with an optional one-line remediation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorCheck {
    /// Stable machine identifier (e.g. `agent_clis`, `claude_signin`).
    pub id: String,
    /// Human-readable check name.
    pub label: String,
    /// Result status (`ok`, `warn`, or `fail`).
    pub status: CheckStatus,
    /// One-line summary of the observed state.
    pub summary: String,
    /// One-line fix instruction when action is needed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// Structured metadata for JSON consumers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

/// Complete diagnostic report returned by `GET /api/v1/doctor` and `noyce doctor --json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    /// Worst status across all checks.
    pub status: CheckStatus,
    /// `true` when no check has status `fail`.
    pub ok: bool,
    /// UTC timestamp when diagnostics ran.
    pub checked_at: String,
    /// Resolved Noyce data directory.
    pub noyce_home: String,
    /// Resolved SQLite database path.
    pub db_path: String,
    /// Ordered list of diagnostic checks.
    pub checks: Vec<DoctorCheck>,
}

/// Detected binary and version for one supported agent CLI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentCliStatus {
    /// Agent CLI binary name (`claude`, `codex`, `agy`).
    pub agent: String,
    /// Whether the executable was found on PATH or standard install locations.
    pub detected: bool,
    /// Resolved executable path or launcher command when detected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<String>,
    /// Reported `--version` line when available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Error summary if execution failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Found, but it cannot work: what is wrong and what to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// Headless/BYOVM tool and system probes collected for `noyce doctor --headless`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HeadlessProbes {
    /// Whether `git` executed cleanly.
    pub git_ok: bool,
    /// First version line printed by `git --version`, when available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_version: Option<String>,
    /// Whether an `ssh` client executable is available on PATH.
    pub ssh_ok: bool,
    /// Total system RAM in bytes.
    pub memory_total_bytes: u64,
    /// Available system RAM in bytes.
    pub memory_available_bytes: u64,
    /// Active secret-storage backend label.
    pub secret_backend: String,
}

/// Inputs for deterministic evaluation in tests and live execution.
pub struct DoctorInputs<'a> {
    /// Resolved `NOYCE_HOME` directory.
    pub noyce_home: PathBuf,
    /// Resolved Claude configuration directory (`CLAUDE_CONFIG_DIR` or `~/.claude`).
    pub claude_config_dir: PathBuf,
    /// Target SQLite database path.
    pub db_path: PathBuf,
    /// Target repository or working directory for repo drive free space.
    pub repo_dir: Option<PathBuf>,
    /// Optional open database handle for quota snapshot ages.
    pub db: Option<&'a Database>,
    /// Error message if opening the database failed.
    pub db_error: Option<String>,
    /// Current UTC timestamp.
    pub now: DateTime<Utc>,
    /// Whether diagnostics are running inside the live daemon process.
    pub in_daemon: bool,
    /// Live daemon reachability override when running from CLI (`None` = absent/not running).
    pub daemon_reachable: Option<Result<String, String>>,
    /// Whether keep-awake is enabled (`NOYCE_KEEP_AWAKE != "0"`).
    pub keep_awake_enabled: bool,
    /// Whether the platform supports keep-awake.
    pub keep_awake_supported: bool,
    /// Number of active keep-awake holds when known.
    pub keep_awake_holds: Option<usize>,
    /// Probed agent CLIs.
    pub agent_clis: Vec<AgentCliStatus>,
    /// In-memory provider limit issues (e.g. from `vendor_limits::issue`).
    pub provider_issues: Vec<(String, String)>,
    /// Whether headless BYOVM diagnostics (`>= 2 GiB` disk + git/ssh/RAM/secret backend) are active.
    pub headless: bool,
    /// Headless probes collected when `headless` is true.
    pub headless_probes: Option<HeadlessProbes>,
    /// Claude settings folders of running WSL distros, with each distro's name.
    pub wsl_claude_dirs: Vec<(String, PathBuf)>,
}

/// Classifies free disk bytes (`fail` < 100 MiB, `warn` < 5 GiB, `ok` >= 5 GiB).
#[must_use]
pub fn classify_disk_bytes(bytes: u64) -> CheckStatus {
    classify_disk_bytes_with(bytes, HUNDRED_MIB)
}

fn classify_disk_bytes_with(bytes: u64, fail_below: u64) -> CheckStatus {
    if bytes < fail_below {
        CheckStatus::Fail
    } else if bytes < FIVE_GIB {
        CheckStatus::Warn
    } else {
        CheckStatus::Ok
    }
}

/// Evaluates all doctor checks from `inputs`.
#[must_use]
pub fn evaluate(inputs: &DoctorInputs<'_>) -> DoctorReport {
    let fail_below = if inputs.headless {
        noyce_core::byovm::MIN_FREE_DISK_BYTES
    } else {
        HUNDRED_MIB
    };
    let mut checks = vec![
        check_agent_clis(&inputs.agent_clis),
        check_claude_signin(&inputs.claude_config_dir, inputs.now),
        check_limit_sources(inputs),
        check_claude_integration(&inputs.claude_config_dir, None),
        check_daemon(inputs),
        check_disk_space_with(&inputs.noyce_home, inputs.repo_dir.as_deref(), fail_below),
        check_keep_awake(
            inputs.keep_awake_enabled,
            inputs.keep_awake_supported,
            inputs.keep_awake_holds,
        ),
    ];
    if inputs.headless
        && let Some(probes) = &inputs.headless_probes
    {
        checks.extend(check_headless_probes(probes));
    }
    checks.extend(check_legacy_data_folder(&inputs.noyce_home));
    checks.extend(check_wsl_claude_integrations(&inputs.wsl_claude_dirs));
    let status = checks
        .iter()
        .map(|c| c.status)
        .max()
        .unwrap_or(CheckStatus::Ok);
    DoctorReport {
        status,
        ok: status != CheckStatus::Fail,
        checked_at: inputs.now.to_rfc3339(),
        noyce_home: inputs.noyce_home.display().to_string(),
        db_path: inputs.db_path.display().to_string(),
        checks,
    }
}

fn check_agent_clis(clis: &[AgentCliStatus]) -> DoctorCheck {
    let detected: Vec<&AgentCliStatus> = clis.iter().filter(|c| c.detected).collect();
    let failed: Vec<&AgentCliStatus> = detected
        .iter()
        .copied()
        .filter(|c| c.error.is_some())
        .collect();
    let details = serde_json::json!({ "clis": clis });
    let problems: Vec<&str> = detected
        .iter()
        .filter_map(|c| c.problem.as_deref())
        .collect();
    if !problems.is_empty() {
        let os = noyce_platform::executables::current_os();
        let fixes: Vec<&str> = detected
            .iter()
            .filter(|c| c.problem.is_some())
            .filter_map(|c| Some(noyce_core::agent_cli::find(&c.agent)?.repair_command(os)))
            .collect();
        return DoctorCheck {
            id: "agent_clis".into(),
            label: "Agent CLIs".into(),
            status: CheckStatus::Warn,
            summary: problems.join(" "),
            fix: Some(format!("Run: {}", fixes.join("  then: "))),
            details: Some(details),
        };
    }
    if !failed.is_empty() {
        let names = failed
            .iter()
            .map(|c| c.agent.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return DoctorCheck {
            id: "agent_clis".into(),
            label: "Agent CLIs".into(),
            status: CheckStatus::Warn,
            summary: format!(
                "{} CLI(s) detected, but version check failed for {names}",
                detected.len()
            ),
            fix: Some(format!(
                "Verify executable permissions and PATH for {names}."
            )),
            details: Some(details),
        };
    }
    if detected.is_empty() {
        return DoctorCheck {
            id: "agent_clis".into(),
            label: "Agent CLIs".into(),
            status: CheckStatus::Warn,
            summary: "No supported agent CLIs detected".into(),
            fix: Some(
                "Install an official CLI (claude, codex, or agy) and ensure it is on PATH.".into(),
            ),
            details: Some(details),
        };
    }
    let summary_items = detected
        .iter()
        .map(|c| match &c.version {
            Some(ver) => format!("{} ({ver})", c.agent),
            None => c.agent.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ");
    DoctorCheck {
        id: "agent_clis".into(),
        label: "Agent CLIs".into(),
        status: CheckStatus::Ok,
        summary: format!("{} detected: {summary_items}", detected.len()),
        fix: None,
        details: Some(details),
    }
}

fn check_claude_signin(claude_dir: &Path, now: DateTime<Utc>) -> DoctorCheck {
    let creds_path = claude_dir.join(".credentials.json");
    let Ok(chunk) = noyce_platform::read_from_offset(&creds_path, 0) else {
        return DoctorCheck {
            id: "claude_signin".into(),
            label: "Claude sign-in".into(),
            status: CheckStatus::Warn,
            summary: "Claude sign-in file not found".into(),
            fix: Some("Run `claude` in a terminal to sign in.".into()),
            details: None,
        };
    };
    let Ok(parsed) = serde_json::from_slice::<serde_json::Value>(&chunk.bytes) else {
        return DoctorCheck {
            id: "claude_signin".into(),
            label: "Claude sign-in".into(),
            status: CheckStatus::Fail,
            summary: "Claude credentials file contains invalid JSON".into(),
            fix: Some("Re-authenticate by running `claude auth login` in a terminal.".into()),
            details: None,
        };
    };
    let expires_ms = parsed
        .get("claudeAiOauth")
        .and_then(|oauth| oauth.get("expiresAt"))
        .and_then(serde_json::Value::as_i64)
        // 0 means the CLI did not record an expiry, not that it expired in 1970.
        .filter(|ms| *ms > 0);
    let Some(expires_ms) = expires_ms else {
        // A token with no recorded expiry still works (Agents shows it signed in), so it is not
        // an error; only a file with no token at all needs attention.
        let has_token = ["accessToken", "refreshToken"].iter().any(|key| {
            parsed
                .get("claudeAiOauth")
                .and_then(|oauth| oauth.get(*key))
                .and_then(serde_json::Value::as_str)
                .is_some_and(|token| !token.is_empty())
        });
        if has_token {
            return DoctorCheck {
                id: "claude_signin".into(),
                label: "Claude sign-in".into(),
                status: CheckStatus::Ok,
                summary: "Claude sign-in found (no expiry recorded)".into(),
                fix: None,
                details: None,
            };
        }
        return DoctorCheck {
            id: "claude_signin".into(),
            label: "Claude sign-in".into(),
            status: CheckStatus::Warn,
            summary: "Claude OAuth expiry metadata not found".into(),
            fix: Some("Run `claude auth login` for OAuth sign-in if using plan limits.".into()),
            details: None,
        };
    };
    let expires_at = DateTime::from_timestamp_millis(expires_ms).map(|dt| dt.to_rfc3339());
    let delta_ms = expires_ms - now.timestamp_millis();
    let expires_in_seconds = delta_ms / 1000;
    let details = Some(serde_json::json!({
        "expires_at": expires_at,
        "expires_in_seconds": expires_in_seconds,
    }));
    let renewable = parsed
        .get("claudeAiOauth")
        .and_then(|oauth| oauth.get("refreshToken"))
        .and_then(serde_json::Value::as_str)
        .is_some_and(|token| !token.is_empty());
    if delta_ms <= 0 && !renewable {
        return DoctorCheck {
            id: "claude_signin".into(),
            label: "Claude sign-in".into(),
            status: CheckStatus::Fail,
            summary: format!(
                "Claude sign-in expired {} ago and cannot renew itself, so Claude Code is signed out",
                format_duration(-expires_in_seconds)
            ),
            fix: Some("Run `claude auth login` in a terminal to sign in again.".into()),
            details,
        };
    }
    if delta_ms <= 0 {
        return DoctorCheck {
            id: "claude_signin".into(),
            label: "Claude sign-in".into(),
            status: CheckStatus::Warn,
            summary: format!(
                "Claude's saved access token expired {} ago; Claude Code renews it the next time it runs",
                format_duration(-expires_in_seconds)
            ),
            fix: Some(
                "If Claude Code asks you to sign in, run `claude auth login` in a terminal.".into(),
            ),
            details,
        };
    }
    if delta_ms <= CLAUDE_REFRESH_WARN_MS {
        return DoctorCheck {
            id: "claude_signin".into(),
            label: "Claude sign-in".into(),
            status: CheckStatus::Warn,
            summary: format!(
                "Claude sign-in expires in {}",
                format_duration(expires_in_seconds)
            ),
            fix: Some("Run `claude auth status` to refresh the sign-in.".into()),
            details,
        };
    }
    DoctorCheck {
        id: "claude_signin".into(),
        label: "Claude sign-in".into(),
        status: CheckStatus::Ok,
        summary: format!(
            "Claude sign-in valid (expires in {})",
            format_duration(expires_in_seconds)
        ),
        fix: None,
        details,
    }
}

fn check_limit_sources(inputs: &DoctorInputs<'_>) -> DoctorCheck {
    if let Some(error) = &inputs.db_error {
        return DoctorCheck {
            id: "limit_sources".into(),
            label: "Limit sources".into(),
            status: CheckStatus::Fail,
            summary: format!("Could not open database: {error}"),
            fix: Some("Check NOYCE_HOME directory permissions and database integrity.".into()),
            details: None,
        };
    }
    let snapshots = inputs
        .db
        .and_then(|db| db.get_latest_quota_snapshots().ok())
        .unwrap_or_default();
    let consent_path = inputs.noyce_home.join("vendor-limits.json");
    let claude_api = crate::vendor_limits::enabled_in(&consent_path, "claude");
    let claude_statusline = inputs
        .noyce_home
        .join(noyce_ingest::CLAUDE_LIMITS_FILE)
        .is_file();
    let antigravity_api = crate::vendor_limits::enabled_in(&consent_path, "antigravity");

    let latest_for = |provider: &str| {
        snapshots
            .iter()
            .filter(|snap| snap.provider == provider)
            .map(|snap| snap.observed_at)
            .max()
    };
    let issue_for = |key: &str| {
        inputs
            .provider_issues
            .iter()
            .find(|(provider, _)| provider == key)
            .map(|(_, msg)| msg.clone())
    };

    let providers_cfg = [
        (
            "claude-code",
            "claude",
            claude_api || claude_statusline,
            if claude_api {
                "provider_api"
            } else if claude_statusline {
                "statusline"
            } else {
                "off"
            },
        ),
        ("codex", "codex", true, "local_logs"),
        (
            "antigravity",
            "antigravity",
            antigravity_api,
            if antigravity_api {
                "language_server"
            } else {
                "off"
            },
        ),
    ];

    let mut entries = Vec::new();
    let mut parts = Vec::new();
    let mut issues = Vec::new();
    let mut stale_opt_in = false;
    let mut any_opt_in_or_reading = claude_api || claude_statusline || antigravity_api;

    for (slug, issue_key, enabled, source) in providers_cfg {
        let last_at = latest_for(slug);
        if last_at.is_some() {
            any_opt_in_or_reading = true;
        }
        let age_seconds =
            last_at.map(|ts| inputs.now.signed_duration_since(ts).num_seconds().max(0));
        let issue = issue_for(issue_key);
        if let Some(ref msg) = issue {
            issues.push(format!("{slug}: {msg}"));
        }
        if enabled && slug != "codex" && age_seconds.is_none_or(|age| age > READING_STALE_SECS) {
            stale_opt_in = true;
        }
        let age_label = age_seconds.map_or_else(|| "none".to_owned(), format_duration);
        parts.push(format!("{slug}: {source} (age {age_label})"));
        entries.push(serde_json::json!({
            "provider": slug,
            "enabled": enabled,
            "source": source,
            "last_reading_at": last_at.map(|ts| ts.to_rfc3339()),
            "age_seconds": age_seconds,
            "issue": issue,
        }));
    }

    let details = Some(serde_json::json!({ "providers": entries }));
    if !issues.is_empty() {
        return DoctorCheck {
            id: "limit_sources".into(),
            label: "Limit sources".into(),
            status: CheckStatus::Warn,
            summary: issues.join("; "),
            fix: Some("Run `noyce limits check <provider>` or verify sign-in/running IDE.".into()),
            details,
        };
    }
    if !any_opt_in_or_reading {
        return DoctorCheck {
            id: "limit_sources".into(),
            label: "Limit sources".into(),
            status: CheckStatus::Warn,
            summary: "No opt-in limit sources enabled and no quota readings recorded".into(),
            fix: Some(
                "Run `noyce limits enable claude`, `codex` or `antigravity` (Noyce then uses that agent's sign-in, which the provider may not allow).".into(),
            ),
            details,
        };
    }
    if stale_opt_in {
        return DoctorCheck {
            id: "limit_sources".into(),
            label: "Limit sources".into(),
            status: CheckStatus::Warn,
            summary: parts.join(" | "),
            fix: Some(
                "Run `noyce limits check claude` or start the daemon to refresh limits.".into(),
            ),
            details,
        };
    }
    DoctorCheck {
        id: "limit_sources".into(),
        label: "Limit sources".into(),
        status: CheckStatus::Ok,
        summary: parts.join(" | "),
        fix: None,
        details,
    }
}

/// Where a program path from Claude settings is on this computer: inside `distro` when the
/// settings belong to one (`/mnt/c/x` is `C:\x`), else the path itself. `None` for a bare
/// program name found on PATH, which cannot be checked.
fn program_location(program: &str, distro: Option<&str>) -> Option<PathBuf> {
    match distro {
        Some(distro) => noyce_platform::wsl::distro_program_path(
            &noyce_platform::wsl::distro_share(distro),
            program,
        ),
        None => Some(PathBuf::from(program)).filter(|path| path.is_absolute()),
    }
}

/// Claude Code settings folders of every running WSL distro, with the distro's name.
/// Empty off Windows; never starts a distro.
fn wsl_claude_dirs() -> Vec<(String, PathBuf)> {
    noyce_platform::wsl::running_distros()
        .into_iter()
        .flat_map(|distro| {
            noyce_platform::wsl::claude_hook_states(&distro)
                .into_iter()
                .map(move |(dir, _)| (distro.clone(), dir))
        })
        .collect()
}

/// Claude integration checks for WSL distros whose Noyce entries run a program that moved.
/// A distro that was never set up adds nothing here; Settings offers to set it up.
fn check_wsl_claude_integrations(dirs: &[(String, PathBuf)]) -> Vec<DoctorCheck> {
    dirs.iter()
        .map(|(distro, dir)| (distro, check_claude_integration(dir, Some(distro))))
        .filter(|(_, check)| check_moved(check))
        .map(|(distro, check)| DoctorCheck {
            id: format!("claude_integration_wsl:{distro}"),
            label: format!("Claude integration in {distro}"),
            fix: Some(format!(
                "Open Settings, then set up {distro} again under WSL."
            )),
            ..check
        })
        .collect()
}

/// Whether a Claude integration check found Noyce entries that run a program that moved.
pub(crate) fn check_moved(check: &DoctorCheck) -> bool {
    check
        .details
        .as_ref()
        .and_then(|d| d.get("moved"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

/// Claude integration in `claude_dir`, which belongs to `distro` when it is a WSL distro's.
pub(crate) fn check_claude_integration(claude_dir: &Path, distro: Option<&str>) -> DoctorCheck {
    let path = claude_dir.join("settings.json");
    if !path.exists() {
        return DoctorCheck {
            id: "claude_integration".into(),
            label: "Claude integration".into(),
            status: CheckStatus::Warn,
            summary: "Claude settings.json not found; hook and status line not installed".into(),
            fix: Some("Run `noyce integrate claude` to install hooks and status line.".into()),
            details: Some(serde_json::json!({
                "hook_installed": false,
                "status_line_installed": false,
            })),
        };
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return DoctorCheck {
            id: "claude_integration".into(),
            label: "Claude integration".into(),
            status: CheckStatus::Fail,
            summary: "Claude settings.json could not be read".into(),
            fix: Some("Check file permissions on Claude settings.json.".into()),
            details: None,
        };
    };
    let Ok(settings) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return DoctorCheck {
            id: "claude_integration".into(),
            label: "Claude integration".into(),
            status: CheckStatus::Fail,
            summary: "Claude settings.json contains invalid JSON".into(),
            fix: Some(
                "Fix JSON syntax in Claude settings.json and re-run `noyce integrate claude`."
                    .into(),
            ),
            details: None,
        };
    };
    if !settings.is_object() {
        return DoctorCheck {
            id: "claude_integration".into(),
            label: "Claude integration".into(),
            status: CheckStatus::Fail,
            summary: "Claude settings.json must be a JSON object".into(),
            fix: Some(
                "Fix Claude settings.json structure and re-run `noyce integrate claude`.".into(),
            ),
            details: None,
        };
    }
    let hook_installed = settings
        .pointer("/hooks/PreToolUse")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|entries| {
            entries.iter().any(|entry| {
                entry
                    .get("hooks")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|handlers| {
                        handlers
                            .iter()
                            .any(noyce_core::integration::is_own_hook_handler)
                    })
            })
        });
    let status_line_cmd = settings
        .pointer("/statusLine/command")
        .and_then(serde_json::Value::as_str);
    let status_line_installed = status_line_cmd.is_some_and(|cmd| {
        noyce_core::integration::is_own_status_line(cmd) && cmd.ends_with(" statusline")
    });
    let custom_status_line = status_line_cmd.is_some() && !status_line_installed;
    // A Noyce entry whose program is gone fails every call (open, so Claude keeps working) and
    // Noyce silently gets no limits, approvals or activity from it.
    let moved = noyce_core::integration::own_program_paths(&settings)
        .into_iter()
        .filter_map(|program| program_location(program, distro))
        .any(|path| !path.is_file());
    let details = Some(serde_json::json!({
        "hook_installed": hook_installed,
        "status_line_installed": status_line_installed,
        "custom_status_line": custom_status_line,
        "moved": moved,
    }));
    if moved {
        return DoctorCheck {
            id: "claude_integration".into(),
            label: "Claude integration".into(),
            status: CheckStatus::Warn,
            summary:
                "Noyce moved since this was set up. Set it up again to get limits and approvals."
                    .into(),
            fix: Some("Run `noyce integrate claude` to point it at this Noyce.".into()),
            details,
        };
    }

    match (hook_installed, status_line_installed) {
        (true, true) => DoctorCheck {
            id: "claude_integration".into(),
            label: "Claude integration".into(),
            status: CheckStatus::Ok,
            summary: "Claude guardrail hook and limits status line installed".into(),
            fix: None,
            details,
        },
        (true, false) if custom_status_line => DoctorCheck {
            id: "claude_integration".into(),
            label: "Claude integration".into(),
            status: CheckStatus::Warn,
            summary: "Claude guardrail hook installed; custom status line preserved".into(),
            fix: Some("Run `noyce limits enable claude` to read Claude limits without replacing your status line.".into()),
            details,
        },
        (true, false) => DoctorCheck {
            id: "claude_integration".into(),
            label: "Claude integration".into(),
            status: CheckStatus::Warn,
            summary: "Claude guardrail hook installed; limits status line missing".into(),
            fix: Some("Run `noyce integrate claude` to install the limits status line.".into()),
            details,
        },
        (false, true) => DoctorCheck {
            id: "claude_integration".into(),
            label: "Claude integration".into(),
            status: CheckStatus::Warn,
            summary: "Claude limits status line installed; guardrail hook missing".into(),
            fix: Some("Run `noyce integrate claude` to install the guardrail hook.".into()),
            details,
        },
        (false, false) => DoctorCheck {
            id: "claude_integration".into(),
            label: "Claude integration".into(),
            status: CheckStatus::Warn,
            summary: "Claude guardrail hook and status line not installed".into(),
            fix: Some("Run `noyce integrate claude` to install them.".into()),
            details,
        },
    }
}

fn check_daemon(inputs: &DoctorInputs<'_>) -> DoctorCheck {
    if inputs.in_daemon {
        return DoctorCheck {
            id: "daemon".into(),
            label: "Daemon".into(),
            status: CheckStatus::Ok,
            summary: format!(
                "Daemon reachable (v{}, PID {})",
                env!("CARGO_PKG_VERSION"),
                std::process::id()
            ),
            fix: None,
            details: Some(serde_json::json!({
                "reachable": true,
                "pid": std::process::id(),
                "version": env!("CARGO_PKG_VERSION"),
            })),
        };
    }
    match &inputs.daemon_reachable {
        Some(Ok(summary)) => DoctorCheck {
            id: "daemon".into(),
            label: "Daemon".into(),
            status: CheckStatus::Ok,
            summary: summary.clone(),
            fix: None,
            details: Some(serde_json::json!({ "reachable": true })),
        },
        Some(Err(reason)) => DoctorCheck {
            id: "daemon".into(),
            label: "Daemon".into(),
            status: CheckStatus::Fail,
            summary: reason.clone(),
            fix: Some("Restart the daemon with `noyce daemon`.".into()),
            details: Some(serde_json::json!({ "reachable": false })),
        },
        None => DoctorCheck {
            id: "daemon".into(),
            label: "Daemon".into(),
            status: CheckStatus::Warn,
            summary: "Daemon is not running".into(),
            fix: Some("Start the daemon with `noyce daemon`.".into()),
            details: Some(serde_json::json!({ "reachable": false })),
        },
    }
}

fn check_disk_space_with(
    noyce_home: &Path,
    repo_dir: Option<&Path>,
    fail_below: u64,
) -> DoctorCheck {
    let mut targets = vec![("noyce_home", noyce_home.to_path_buf())];
    if let Some(repo) = repo_dir {
        targets.push(("repo", repo.to_path_buf()));
    }
    let mut worst = CheckStatus::Ok;
    let mut summaries = Vec::new();
    let mut details_rows = Vec::new();

    for (name, path) in targets {
        let free = noyce_platform::disk_free_bytes(&path);
        match free {
            Some(bytes) => {
                let status = classify_disk_bytes_with(bytes, fail_below);
                if status > worst {
                    worst = status;
                }
                summaries.push(format!("{name}: {} free", format_bytes(bytes)));
                details_rows.push(serde_json::json!({
                    "target": name,
                    "path": path.display().to_string(),
                    "free_bytes": bytes,
                    "status": status,
                }));
            }
            None => {
                if CheckStatus::Warn > worst {
                    worst = CheckStatus::Warn;
                }
                summaries.push(format!("{name}: unknown free space"));
                details_rows.push(serde_json::json!({
                    "target": name,
                    "path": path.display().to_string(),
                    "free_bytes": serde_json::Value::Null,
                    "status": CheckStatus::Warn,
                }));
            }
        }
    }

    let fix = match worst {
        CheckStatus::Ok => None,
        CheckStatus::Warn => Some("Free up disk space so at least 5 GB remains available.".into()),
        CheckStatus::Fail => Some(format!(
            "Free up disk space immediately (under {} remaining).",
            format_bytes(fail_below)
        )),
    };
    DoctorCheck {
        id: "disk_space".into(),
        label: "Disk space".into(),
        status: worst,
        summary: summaries.join(" | "),
        fix,
        details: Some(serde_json::json!({ "targets": details_rows })),
    }
}

fn check_headless_probes(probes: &HeadlessProbes) -> Vec<DoctorCheck> {
    const LOW_MEM_BYTES: u64 = 512 * 1024 * 1024;
    let git_check = if probes.git_ok {
        DoctorCheck {
            id: "git_cli".into(),
            label: "Git CLI".into(),
            status: CheckStatus::Ok,
            summary: probes
                .git_version
                .clone()
                .unwrap_or_else(|| "git detected".to_owned()),
            fix: None,
            details: None,
        }
    } else {
        DoctorCheck {
            id: "git_cli".into(),
            label: "Git CLI".into(),
            status: CheckStatus::Fail,
            summary: "git executable not found on PATH".into(),
            fix: Some("Install git so repositories and worktrees can run cleanly.".into()),
            details: None,
        }
    };
    let ssh_check = if probes.ssh_ok {
        DoctorCheck {
            id: "ssh_cli".into(),
            label: "SSH client".into(),
            status: CheckStatus::Ok,
            summary: "ssh detected on PATH".into(),
            fix: None,
            details: None,
        }
    } else {
        DoctorCheck {
            id: "ssh_cli".into(),
            label: "SSH client".into(),
            status: CheckStatus::Warn,
            summary: "ssh executable not found on PATH".into(),
            fix: Some("Install openssh-client if cloning SSH remotes.".into()),
            details: None,
        }
    };
    let secret_check = DoctorCheck {
        id: "secret_store".into(),
        label: "Secret storage".into(),
        status: CheckStatus::Ok,
        summary: format!("Using {}", probes.secret_backend),
        fix: None,
        details: Some(serde_json::json!({ "backend": probes.secret_backend })),
    };
    let mem_check = if probes.memory_total_bytes == 0 {
        DoctorCheck {
            id: "system_memory".into(),
            label: "System memory".into(),
            status: CheckStatus::Warn,
            summary: "Available RAM unknown".into(),
            fix: None,
            details: None,
        }
    } else {
        let low = probes.memory_available_bytes < LOW_MEM_BYTES;
        DoctorCheck {
            id: "system_memory".into(),
            label: "System memory".into(),
            status: if low {
                CheckStatus::Warn
            } else {
                CheckStatus::Ok
            },
            summary: format!(
                "{} available of {}",
                format_bytes(probes.memory_available_bytes),
                format_bytes(probes.memory_total_bytes)
            ),
            fix: low
                .then(|| "At least 512 MB available RAM is recommended for agent sessions.".into()),
            details: Some(serde_json::json!({
                "total_bytes": probes.memory_total_bytes,
                "available_bytes": probes.memory_available_bytes,
            })),
        }
    };
    vec![git_check, ssh_check, secret_check, mem_check]
}

/// Warns while data still lives in the pre-rename `.gnomcode` folder (the move failed or is pending).
fn check_legacy_data_folder(home: &Path) -> Option<DoctorCheck> {
    if home.file_name()? != noyce_platform::home_migration::LEGACY_DIR_NAME {
        return None;
    }
    Some(DoctorCheck {
        id: "data_folder".into(),
        label: "Data folder".into(),
        status: CheckStatus::Warn,
        summary: format!(
            "Data is still in the older folder {} because it could not be moved to .noyce yet",
            home.display()
        ),
        fix: Some(
            "Close every Noyce window, tray icon and terminal session, then start Noyce again to finish the move. Nothing is lost meanwhile."
                .into(),
        ),
        details: None,
    })
}

fn check_keep_awake(enabled: bool, supported: bool, holds: Option<usize>) -> DoctorCheck {
    let details = Some(serde_json::json!({
        "enabled": enabled,
        "supported": supported,
        "holds": holds,
    }));
    if !enabled {
        return DoctorCheck {
            id: "keep_awake".into(),
            label: "Keep-awake".into(),
            status: CheckStatus::Warn,
            summary: "Keep-awake disabled (NOYCE_KEEP_AWAKE=0)".into(),
            fix: Some(
                "Unset NOYCE_KEEP_AWAKE to prevent sleep during active or scheduled work.".into(),
            ),
            details,
        };
    }
    if !supported {
        return DoctorCheck {
            id: "keep_awake".into(),
            label: "Keep-awake".into(),
            status: CheckStatus::Warn,
            summary: "Keep-awake unavailable (systemd-inhibit not found)".into(),
            fix: Some("Install systemd to enable sleep inhibition on Linux.".into()),
            details,
        };
    }
    let summary = match holds {
        Some(n) if n > 0 => format!("Keep-awake active ({n} hold)"),
        Some(_) => "Keep-awake ready (idle)".into(),
        None => "Keep-awake ready (daemon stopped)".into(),
    };
    DoctorCheck {
        id: "keep_awake".into(),
        label: "Keep-awake".into(),
        status: CheckStatus::Ok,
        summary,
        fix: None,
        details,
    }
}

fn format_duration(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86400 {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h {m}m")
        }
    } else {
        let d = secs / 86400;
        let h = (secs % 86400) / 3600;
        if h == 0 {
            format!("{d}d")
        } else {
            format!("{d}d {h}h")
        }
    }
}

fn format_bytes(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / GIB)
    } else {
        format!("{:.0} MB", bytes as f64 / MIB)
    }
}

/// What is wrong with the agent program `cli` at `path`, in words.
pub(crate) fn problem_text(broken: noyce_core::agent_cli::Broken, cli: &str, path: &str) -> String {
    let name = noyce_core::agent_cli::find(cli).map_or(cli, |agent| agent.name);
    broken.message(name, cli, path)
}

pub(crate) async fn probe_one_cli(agent: &'static str) -> AgentCliStatus {
    let Some((program, args)) = noyce_platform::executables::resolve_agent_executable(agent) else {
        return AgentCliStatus {
            agent: agent.to_owned(),
            detected: false,
            binary: None,
            version: None,
            error: None,
            problem: None,
        };
    };
    let binary = if args.is_empty() {
        program
    } else {
        format!("{program} {}", args.join(" "))
    };
    let mut command =
        tokio::process::Command::from(noyce_platform::executables::background_agent_command(agent));
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // A file that cannot start (a broken or leftover install) is not an installed agent.
    let Ok(mut child) = command.spawn() else {
        return AgentCliStatus {
            agent: agent.to_owned(),
            detected: false,
            binary: Some(binary),
            version: None,
            error: Some("found, but it could not be started".to_owned()),
            problem: None,
        };
    };
    let mut out = Vec::new();
    let mut err = Vec::new();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let probe = tokio::time::timeout(CLI_PROBE_TIMEOUT, async {
        if let Some(s) = stdout {
            let _ = s.take(CLI_OUTPUT_CAP).read_to_end(&mut out).await;
        }
        if let Some(s) = stderr {
            let _ = s.take(CLI_OUTPUT_CAP).read_to_end(&mut err).await;
        }
        child.wait().await
    })
    .await;

    match probe {
        Ok(Ok(status)) if status.success() => {
            let text = String::from_utf8_lossy(&out);
            let line = text
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(|l| l.chars().take(120).collect::<String>());
            let path = std::path::PathBuf::from(&binary);
            let missing = tokio::task::spawn_blocking(move || {
                noyce_platform::executables::helper_missing(agent, &path)
            });
            let problem = missing
                .await
                .unwrap_or(false)
                .then(|| problem_text(noyce_core::agent_cli::Broken::Helper, agent, &binary));
            AgentCliStatus {
                agent: agent.to_owned(),
                detected: true,
                binary: Some(binary),
                version: line,
                error: None,
                problem,
            }
        }
        Ok(Ok(status)) => AgentCliStatus {
            agent: agent.to_owned(),
            // 126 and 127: the shell could not run it (its interpreter, such as node, is missing).
            detected: !matches!(status.code(), Some(126 | 127)),
            problem: Some(problem_text(
                noyce_core::agent_cli::Broken::Start,
                agent,
                &binary,
            )),
            binary: Some(binary),
            version: None,
            error: Some(format!("exited with status {status}")),
        },
        Ok(Err(_)) => AgentCliStatus {
            agent: agent.to_owned(),
            detected: true,
            binary: Some(binary),
            version: None,
            error: Some("version probe I/O error".to_owned()),
            problem: None,
        },
        Err(_) => {
            let _ = child.kill().await;
            AgentCliStatus {
                agent: agent.to_owned(),
                detected: true,
                binary: Some(binary),
                version: None,
                error: Some("version probe timed out".to_owned()),
                problem: None,
            }
        }
    }
}

/// The Android line of the device check. Counts devices only from an adb server that is already
/// running: the doctor never starts one, as it would outlive the doctor.
async fn android_check(server_port: u16) -> String {
    use crate::device::android;
    match android::run_adb_timeout(&["version"], Duration::from_secs(2)).await {
        Ok((true, bytes, _)) => {
            let text = String::from_utf8_lossy(&bytes);
            let first = text.lines().next().unwrap_or("adb found").trim();
            match android::running_server_device_count(server_port).await {
                Some(count) => format!("{first} ({count} Android device(s))"),
                None => {
                    format!("{first} (adb server not running; open the Device pane to start it)")
                }
            }
        }
        _ => "adb not found".to_owned(),
    }
}

pub(crate) async fn probe_agent_clis() -> Vec<AgentCliStatus> {
    let (claude, codex, agy, opencode) = tokio::join!(
        probe_one_cli("claude"),
        probe_one_cli("codex"),
        probe_one_cli("agy"),
        probe_one_cli("opencode"),
    );
    vec![claude, codex, agy, opencode]
}

fn keep_awake_enabled_env() -> bool {
    noyce_core::env::var_os("KEEP_AWAKE").is_none_or(|v| v != "0")
}

async fn append_device_check(report: &mut DoctorReport) {
    let mut parts = Vec::new();
    parts.push(android_check(crate::device::android::adb_server_port()).await);
    #[cfg(target_os = "macos")]
    {
        let sims =
            crate::device::ios::remote_command(&serde_json::json!({"type": "ios_simulators"}))
                .await;
        let count = sims["simulators"].as_array().map_or(0, Vec::len);
        let idb_ok = tokio::process::Command::new("idb")
            .arg("--help")
            .output()
            .await
            .is_ok_and(|o| o.status.success());
        parts.push(format!(
            "iOS sims: {count}, idb: {}",
            if idb_ok { "found" } else { "missing" }
        ));
    }
    report.checks.push(DoctorCheck {
        id: "device_tools".into(),
        label: "Device tools (Android / iOS)".into(),
        status: CheckStatus::Ok,
        summary: parts.join("; "),
        fix: None,
        details: None,
    });
    report.checks.push(media_check());
}

/// The programs that read video and sound. Nothing is wrong without them.
fn media_check() -> DoctorCheck {
    use noyce_platform::media_tools as tools;
    let mut missing = Vec::new();
    let mut say = |name: &str, found: bool, install: Vec<String>| {
        if !found {
            missing.extend(install);
        }
        format!("{name}: {}", if found { "found" } else { "missing" })
    };
    let there = tools::ffmpeg("ffmpeg").is_some() && tools::ffmpeg("ffprobe").is_some();
    let model = matches!(tools::whisper_model(), Ok(Some(_)));
    let parts = [
        say("ffmpeg", there, vec![tools::ffmpeg_install()]),
        say(
            "whisper.cpp",
            tools::whisper().is_some(),
            vec![tools::whisper_install()],
        ),
        say("speech model", model, tools::model_install()),
    ];
    DoctorCheck {
        id: "media_tools".into(),
        label: "Video and sound (ffmpeg / whisper.cpp)".into(),
        status: CheckStatus::Ok,
        summary: parts.join("; "),
        fix: (!missing.is_empty())
            .then(|| format!("To read attached video and sound: {}", missing.join(" ; "))),
        details: None,
    }
}

async fn probe_headless_tools() -> HeadlessProbes {
    let git_out = tokio::time::timeout(
        CLI_PROBE_TIMEOUT,
        tokio::process::Command::from(noyce_platform::executables::background_command("git"))
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await;
    let (git_ok, git_version) = match git_out {
        Ok(Ok(out)) if out.status.success() => (
            true,
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(|l| l.chars().take(80).collect()),
        ),
        _ => (false, None),
    };
    let ssh_ok = noyce_platform::executables::executable_available("ssh");
    let (memory_total_bytes, memory_available_bytes) = noyce_platform::memory_stats_bytes();
    HeadlessProbes {
        git_ok,
        git_version,
        ssh_ok,
        memory_total_bytes,
        memory_available_bytes,
        secret_backend: noyce_platform::secrets::secret_backend_label().to_owned(),
    }
}

/// Runs diagnostics from inside the daemon process.
pub async fn run_for_daemon(
    db: &std::sync::Arc<tokio::sync::Mutex<Database>>,
    db_path: &Path,
    repo_dir: Option<PathBuf>,
) -> DoctorReport {
    run_for_daemon_with_options(db, db_path, repo_dir, crate::byovm::is_headless_mode()).await
}

/// Runs diagnostics from inside the daemon process with explicit `headless` mode.
pub async fn run_for_daemon_with_options(
    db: &std::sync::Arc<tokio::sync::Mutex<Database>>,
    db_path: &Path,
    repo_dir: Option<PathBuf>,
    headless: bool,
) -> DoctorReport {
    let agent_clis = probe_agent_clis().await;
    let headless_probes = if headless {
        Some(probe_headless_tools().await)
    } else {
        None
    };
    let wsl_claude_dirs = tokio::task::spawn_blocking(wsl_claude_dirs)
        .await
        .unwrap_or_default();
    let provider_issues: Vec<(String, String)> = crate::vendor_limits::PROVIDERS
        .iter()
        .filter_map(|p| crate::vendor_limits::issue(p).map(|msg| ((*p).to_owned(), msg)))
        .collect();
    let keep_awake_holds = Some(crate::automation::keep_awake_holds());
    let db_path = db_path.to_path_buf();
    let repo_dir = repo_dir.or_else(|| std::env::current_dir().ok());
    let check = move |db: Option<&Database>, db_error: Option<String>| {
        evaluate(&DoctorInputs {
            noyce_home: noyce_platform::noyce_home(),
            claude_config_dir: crate::vendor_limits::claude_config_dir(),
            db_path: db_path.clone(),
            repo_dir: repo_dir.clone(),
            db,
            db_error,
            now: Utc::now(),
            in_daemon: true,
            daemon_reachable: None,
            keep_awake_enabled: keep_awake_enabled_env(),
            keep_awake_supported: noyce_platform::keepawake::is_supported(),
            keep_awake_holds,
            agent_clis: agent_clis.clone(),
            provider_issues: provider_issues.clone(),
            headless,
            headless_probes: headless_probes.clone(),
            wsl_claude_dirs: wsl_claude_dirs.clone(),
        })
    };
    let without_database = check.clone();
    // The checks read files, also in WSL: never while holding the shared database lock.
    let mut report = crate::reads::read(db, move |db| check(Some(db), None))
        .await
        .unwrap_or_else(|| {
            without_database(None, Some("the check stopped before it ended".to_owned()))
        });
    if !headless {
        append_device_check(&mut report).await;
    }
    report
}

async fn query_running_daemon(
    home: &Path,
    repo_dir: Option<&Path>,
    headless: bool,
) -> (Option<DoctorReport>, Option<Result<String, String>>) {
    let info_path = home.join("daemon.json");
    if !info_path.exists() {
        return (None, None);
    }
    let Ok(bytes) = std::fs::read(&info_path) else {
        return (
            None,
            Some(Err("daemon.json exists but could not be read".to_owned())),
        );
    };
    let Ok(info) = serde_json::from_slice::<crate::DaemonInfo>(&bytes) else {
        return (
            None,
            Some(Err(
                "daemon.json exists but contains invalid JSON".to_owned()
            )),
        );
    };
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(1500))
        .build()
    else {
        return (
            None,
            Some(Err(
                "could not build HTTP client for daemon check".to_owned()
            )),
        );
    };
    let base = format!("http://127.0.0.1:{}/api/v1/doctor", info.port);
    let mut query_pairs: Vec<(&str, String)> = Vec::new();
    if let Some(repo) = repo_dir {
        query_pairs.push(("repo", repo.to_string_lossy().into_owned()));
    }
    if headless {
        query_pairs.push(("headless", "true".to_owned()));
    }
    let url = if query_pairs.is_empty() {
        base
    } else {
        reqwest::Url::parse_with_params(&base, &query_pairs).map_or(base, Into::into)
    };
    let request = client
        .get(&url)
        .header("Host", "127.0.0.1")
        .bearer_auth(&info.token);
    match request.send().await {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(report) = resp.json::<DoctorReport>().await {
                return (
                    Some(report),
                    Some(Ok(format!(
                        "Daemon reachable on 127.0.0.1:{} (PID {})",
                        info.port, info.pid
                    ))),
                );
            }
            (
                None,
                Some(Ok(format!(
                    "Daemon reachable on 127.0.0.1:{} (PID {})",
                    info.port, info.pid
                ))),
            )
        }
        _ => (
            None,
            Some(Err(format!(
                "Daemon metadata exists (PID {}, port {}) but daemon is unreachable",
                info.pid, info.port
            ))),
        ),
    }
}

/// Runs diagnostics for the CLI, querying the running daemon when reachable.
pub async fn run_for_cli(db_path: &Path, repo_dir: Option<PathBuf>) -> DoctorReport {
    run_for_cli_with_options(db_path, repo_dir, false).await
}

/// Runs diagnostics for the CLI with explicit `headless` mode.
pub async fn run_for_cli_with_options(
    db_path: &Path,
    repo_dir: Option<PathBuf>,
    headless: bool,
) -> DoctorReport {
    let home = noyce_platform::noyce_home();
    let effective_repo = repo_dir.or_else(|| std::env::current_dir().ok());
    let (live_report, daemon_reachable) =
        query_running_daemon(&home, effective_repo.as_deref(), headless).await;
    if let Some(report) = live_report {
        return report;
    }
    let agent_clis = probe_agent_clis().await;
    let headless_probes = if headless {
        Some(probe_headless_tools().await)
    } else {
        None
    };
    let wsl_claude_dirs = tokio::task::spawn_blocking(wsl_claude_dirs)
        .await
        .unwrap_or_default();
    let (db_handle, db_error) = if db_path.exists() {
        match Database::open(db_path) {
            Ok(db) => (Some(db), None),
            Err(err) => (None, Some(err.to_string())),
        }
    } else {
        (None, None)
    };
    let inputs = DoctorInputs {
        noyce_home: home,
        claude_config_dir: crate::vendor_limits::claude_config_dir(),
        db_path: db_path.to_path_buf(),
        repo_dir: effective_repo,
        db: db_handle.as_ref(),
        db_error,
        now: Utc::now(),
        in_daemon: false,
        daemon_reachable,
        keep_awake_enabled: keep_awake_enabled_env(),
        keep_awake_supported: noyce_platform::keepawake::is_supported(),
        keep_awake_holds: None,
        agent_clis,
        provider_issues: Vec::new(),
        headless,
        headless_probes,
        wsl_claude_dirs,
    };
    let mut report = evaluate(&inputs);
    drop(db_handle);
    if !headless {
        append_device_check(&mut report).await;
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::{QuotaSnapshot, QuotaWindow, TrustLevel};

    /// The doctor runs only `adb version` and never starts a server when none is listening.
    #[cfg(unix)]
    #[tokio::test]
    async fn doctor_does_not_start_an_adb_server() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let calls = dir.path().join("calls");
        let adb = dir.path().join("adb");
        std::fs::write(
            &adb,
            format!(
                "#!/bin/sh\necho \"$@\" >> '{}'\necho 'Android Debug Bridge version 1.0.41'\n",
                calls.display()
            ),
        )
        .expect("adb");
        std::fs::set_permissions(&adb, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = closed.local_addr().expect("addr").port();
        drop(closed);
        let line = crate::device::android::TEST_ADB_PATH
            .scope(adb, android_check(port))
            .await;
        assert_eq!(
            line,
            "Android Debug Bridge version 1.0.41 (adb server not running; open the Device pane to start it)"
        );
        assert_eq!(std::fs::read_to_string(calls).expect("calls"), "version\n");
    }

    fn base_inputs<'a>(home: &Path, claude: &Path, db: Option<&'a Database>) -> DoctorInputs<'a> {
        DoctorInputs {
            noyce_home: home.to_path_buf(),
            claude_config_dir: claude.to_path_buf(),
            db_path: home.join("state.db"),
            repo_dir: Some(home.to_path_buf()),
            db,
            db_error: None,
            now: Utc::now(),
            in_daemon: true,
            daemon_reachable: None,
            keep_awake_enabled: true,
            keep_awake_supported: true,
            keep_awake_holds: Some(0),
            agent_clis: vec![AgentCliStatus {
                agent: "claude".into(),
                detected: true,
                binary: Some("/usr/local/bin/claude".into()),
                version: Some("1.0.0".into()),
                error: None,
                problem: None,
            }],
            provider_issues: Vec::new(),
            headless: false,
            headless_probes: None,
            wsl_claude_dirs: Vec::new(),
        }
    }

    fn check<'a>(report: &'a DoctorReport, id: &str) -> &'a DoctorCheck {
        report
            .checks
            .iter()
            .find(|c| c.id == id)
            .expect("missing check")
    }

    #[test]
    fn legacy_data_folder_is_flagged_only_when_in_use() {
        assert!(check_legacy_data_folder(Path::new("/home/me/.noyce")).is_none());
        let check = check_legacy_data_folder(Path::new("/home/me/.gnomcode")).unwrap();
        assert_eq!(check.status, CheckStatus::Warn);
        assert!(check.fix.unwrap().contains("start Noyce again"));
    }

    #[test]
    fn claude_signin_without_expiry_is_ok_when_a_token_exists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let claude = dir.path().join("claude");
        std::fs::create_dir_all(&claude).expect("mkdir");
        let mut inputs = base_inputs(dir.path(), &claude, None);
        inputs.now = Utc::now();
        std::fs::write(
            claude.join(".credentials.json"),
            serde_json::json!({"claudeAiOauth": {"accessToken": "t", "expiresAt": 0}}).to_string(),
        )
        .expect("write");
        assert_eq!(
            check(&evaluate(&inputs), "claude_signin").status,
            CheckStatus::Ok
        );
        std::fs::write(
            claude.join(".credentials.json"),
            serde_json::json!({"claudeAiOauth": {}}).to_string(),
        )
        .expect("write");
        assert_eq!(
            check(&evaluate(&inputs), "claude_signin").status,
            CheckStatus::Warn
        );
    }

    #[test]
    fn claude_signin_reads_only_expiry_and_never_leaks_tokens() {
        let dir = tempfile::tempdir().expect("tempdir");
        let claude = dir.path().join("claude");
        std::fs::create_dir_all(&claude).expect("mkdir");
        let now = Utc::now();
        let valid_exp = (now + chrono::Duration::hours(4)).timestamp_millis();
        std::fs::write(
            claude.join(".credentials.json"),
            serde_json::json!({
                "claudeAiOauth": {
                    "accessToken": "secret-access-token-xyz",
                    "refreshToken": "secret-refresh-token-abc",
                    "expiresAt": valid_exp
                }
            })
            .to_string(),
        )
        .expect("write");

        let mut inputs = base_inputs(dir.path(), &claude, None);
        inputs.now = now;
        let report = evaluate(&inputs);
        let c = check(&report, "claude_signin");
        assert_eq!(c.status, CheckStatus::Ok);
        let serialized = serde_json::to_string(&report).expect("json");
        assert!(!serialized.contains("secret-access-token-xyz"));
        assert!(!serialized.contains("secret-refresh-token-abc"));

        let soon_exp = (now + chrono::Duration::minutes(10)).timestamp_millis();
        std::fs::write(
            claude.join(".credentials.json"),
            serde_json::json!({"claudeAiOauth": {"accessToken": "t", "expiresAt": soon_exp}})
                .to_string(),
        )
        .expect("write");
        assert_eq!(
            check(&evaluate(&inputs), "claude_signin").status,
            CheckStatus::Warn
        );

        let expired_exp = (now - chrono::Duration::minutes(5)).timestamp_millis();
        std::fs::write(
            claude.join(".credentials.json"),
            serde_json::json!({"claudeAiOauth": {"accessToken": "t", "refreshToken": "r", "expiresAt": expired_exp}})
                .to_string(),
        )
        .expect("write");
        // Claude Code renews an expired access token itself, so this warns rather than fails.
        assert_eq!(
            check(&evaluate(&inputs), "claude_signin").status,
            CheckStatus::Warn
        );
        std::fs::write(
            claude.join(".credentials.json"),
            serde_json::json!({"claudeAiOauth": {"accessToken": "t", "expiresAt": expired_exp}})
                .to_string(),
        )
        .expect("write");
        // With nothing to renew it from, the person is signed out.
        assert_eq!(
            check(&evaluate(&inputs), "claude_signin").status,
            CheckStatus::Fail
        );

        std::fs::write(
            claude.join(".credentials.json"),
            serde_json::json!({"claudeAiOauth": {"accessToken": "t", "expiresAt": 0}}).to_string(),
        )
        .expect("write");
        let report = evaluate(&inputs);
        let unknown = check(&report, "claude_signin");
        assert_eq!(unknown.status, CheckStatus::Ok);
        assert!(
            !unknown.summary.contains("expired"),
            "0 is an unknown expiry, not 1970"
        );
    }

    #[test]
    fn claude_integration_detects_hook_and_statusline() {
        let dir = tempfile::tempdir().expect("tempdir");
        let claude = dir.path().join("claude");
        std::fs::create_dir_all(&claude).expect("mkdir");
        let inputs = base_inputs(dir.path(), &claude, None);

        assert_eq!(
            check(&evaluate(&inputs), "claude_integration").status,
            CheckStatus::Warn
        );

        let program = dir.path().join("noyce");
        std::fs::write(&program, "").expect("write program");
        let settings = |program: &Path| {
            serde_json::json!({
                "hooks": {
                    "PreToolUse": [{
                        "hooks": [{"type": "command", "command": "noyce", "args": ["hook"]}]
                    }]
                },
                "statusLine": {"type": "command", "command": format!("\"{}\" statusline", program.display())}
            })
            .to_string()
        };
        std::fs::write(claude.join("settings.json"), settings(&program)).expect("write");
        let ok = evaluate(&inputs);
        assert_eq!(check(&ok, "claude_integration").status, CheckStatus::Ok);
        assert!(!check_moved(check(&ok, "claude_integration")));

        // An install that moved since setup: the status line's program is gone.
        let gone = dir.path().join("old-install").join("noyce");
        std::fs::write(claude.join("settings.json"), settings(&gone)).expect("write");
        let moved = evaluate(&inputs);
        let c = check(&moved, "claude_integration");
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(check_moved(c));
        assert!(c.summary.starts_with("Noyce moved"), "{}", c.summary);
        assert!(
            c.fix
                .as_deref()
                .is_some_and(|f| f.contains("noyce integrate claude"))
        );

        // A moved program in a WSL distro's settings is reported per distro.
        let wsl = check_wsl_claude_integrations(&[("Ubuntu".into(), claude.clone())]);
        assert_eq!(wsl.len(), 1);
        assert_eq!(wsl[0].id, "claude_integration_wsl:Ubuntu");
        assert_eq!(wsl[0].status, CheckStatus::Warn);

        std::fs::write(claude.join("settings.json"), "{bad json").expect("write");
        assert_eq!(
            check(&evaluate(&inputs), "claude_integration").status,
            CheckStatus::Fail
        );
    }

    #[test]
    fn limit_sources_reports_enabled_and_reading_ages() {
        let dir = tempfile::tempdir().expect("tempdir");
        let claude = dir.path().join("claude");
        std::fs::create_dir_all(&claude).expect("mkdir");
        let mut db = Database::open_in_memory().expect("db");
        let now = Utc::now();
        std::fs::write(
            dir.path().join("vendor-limits.json"),
            serde_json::json!({"claude": true}).to_string(),
        )
        .expect("write");
        let snap = QuotaSnapshot {
            provider: "claude-code".into(),
            limit_id: "five_hour".into(),
            window: QuotaWindow::FiveHour,
            used_pct: 25.0,
            resets_at: Some(now + chrono::Duration::hours(2)),
            plan: None,
            basis: TrustLevel::Exact,
            observed_at: now - chrono::Duration::seconds(45),
            origin: String::new(),
        };
        let cp = noyce_store::SourceCheckpoint {
            file_path: "vendor:claude".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "1".into(),
            last_ingested_at: now,
        };
        db.commit_batch(&[], &[], &[], &[], &[snap], &cp)
            .expect("commit");

        let mut inputs = base_inputs(dir.path(), &claude, Some(&db));
        inputs.now = now;
        let report = evaluate(&inputs);
        let c = check(&report, "limit_sources");
        assert_eq!(c.status, CheckStatus::Ok);
        let details = c.details.as_ref().expect("details");
        let providers = details["providers"].as_array().expect("providers");
        let claude_entry = providers
            .iter()
            .find(|p| p["provider"] == "claude-code")
            .expect("claude entry");
        assert_eq!(claude_entry["enabled"], true);
        assert_eq!(claude_entry["age_seconds"], 45);
    }

    #[test]
    fn disk_space_classifies_thresholds_correctly() {
        assert_eq!(classify_disk_bytes(6 * 1024 * 1024 * 1024), CheckStatus::Ok);
        assert_eq!(
            classify_disk_bytes(4 * 1024 * 1024 * 1024),
            CheckStatus::Warn
        );
        assert_eq!(classify_disk_bytes(50 * 1024 * 1024), CheckStatus::Fail);
    }

    #[test]
    fn keep_awake_and_daemon_and_clis_cover_warn_and_fail_states() {
        let dir = tempfile::tempdir().expect("tempdir");
        let claude = dir.path().join("claude");
        std::fs::create_dir_all(&claude).expect("mkdir");
        let mut inputs = base_inputs(dir.path(), &claude, None);
        inputs.in_daemon = false;
        inputs.daemon_reachable = Some(Err("connection refused".into()));
        inputs.keep_awake_enabled = false;
        inputs.agent_clis = Vec::new();

        let report = evaluate(&inputs);
        assert_eq!(check(&report, "daemon").status, CheckStatus::Fail);
        assert_eq!(check(&report, "keep_awake").status, CheckStatus::Warn);
        assert_eq!(check(&report, "agent_clis").status, CheckStatus::Warn);
        assert!(!report.ok);
    }

    #[test]
    fn headless_doctor_checks_git_ssh_secrets_memory_and_2gb_threshold() {
        assert_eq!(
            classify_disk_bytes_with(
                noyce_core::byovm::MIN_FREE_DISK_BYTES - 1,
                noyce_core::byovm::MIN_FREE_DISK_BYTES
            ),
            CheckStatus::Fail
        );
        assert_eq!(
            classify_disk_bytes_with(
                noyce_core::byovm::MIN_FREE_DISK_BYTES,
                noyce_core::byovm::MIN_FREE_DISK_BYTES
            ),
            CheckStatus::Warn
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let claude = dir.path().join("claude");
        std::fs::create_dir_all(&claude).expect("mkdir");
        let mut inputs = base_inputs(dir.path(), &claude, None);
        inputs.headless = true;
        inputs.headless_probes = Some(HeadlessProbes {
            git_ok: false,
            git_version: None,
            ssh_ok: false,
            memory_total_bytes: 1024 * 1024 * 1024,
            memory_available_bytes: 256 * 1024 * 1024,
            secret_backend: "Headless file store (0600)".into(),
        });
        let report = evaluate(&inputs);
        assert_eq!(check(&report, "git_cli").status, CheckStatus::Fail);
        assert_eq!(check(&report, "ssh_cli").status, CheckStatus::Warn);
        assert_eq!(check(&report, "secret_store").status, CheckStatus::Ok);
        assert_eq!(check(&report, "system_memory").status, CheckStatus::Warn);
        assert!(!report.ok);
    }
}
