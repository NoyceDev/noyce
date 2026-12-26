//! One-button always-on headless Remote setup over SSH (#765).
//!
//! Orchestrates pure plans and scripts from [`noyce_core::always_on`] over the person's own SSH
//! connection (`crate::ssh` / `crate::ssh_remote`). Never copies the desktop's session token:
//! the remote daemon starts its own out-of-band PKCE OAuth flow (#736) on `127.0.0.1` and
//! receives only the one-time code over SSH stdin.

use crate::ssh::{
    SSH_MISSING, SshTarget, build_ssh_args, classify, hide_window, label, load_targets, ssh_program,
};
use crate::ssh_remote::{Ran, RunError, run_piped, run_raw};
use noyce_core::always_on::{
    AlwaysOnRunState, DEFAULT_DOWNLOADS_BASE_URL, HostProbe, InstallMethod, OAuthStartOutcome,
    RemoteAlwaysOnStatus, RemotePlatform, ServiceKind, build_plan, checksums_manifest_url,
    enroll_script, install_unix_script, install_windows_script, oauth_finish_script,
    oauth_start_script, parse_oauth_start_output, parse_probe_output, parse_sha256sums,
    parse_status_output, probe_unix_script, probe_windows_script, release_asset_name,
    service_setup_script, status_script, teardown_script, validate_oauth_code,
    validate_oauth_provider,
};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex as AsyncMutex;

type Db = Arc<AsyncMutex<Database>>;

const ALWAYS_ON_PREF_KEY: &str = "ssh_always_on";
const PROBE_TIMEOUT: Duration = Duration::from_secs(30);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(180);
const ACTION_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_STDOUT: usize = 256 * 1024;
const MAX_STDERR: usize = 64 * 1024;

/// Persisted always-on Remote status for one SSH machine (never holds secrets or tokens).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AlwaysOnRecord {
    pub state: AlwaysOnRunState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<RemotePlatform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_kind: Option<ServiceKind>,
    #[serde(default)]
    pub service_active: bool,
    #[serde(default)]
    pub daemon_running: bool,
    #[serde(default)]
    pub signed_in: bool,
    #[serde(default)]
    pub enrolled: bool,
    #[serde(default)]
    pub linger_enabled: bool,
    #[serde(default)]
    pub installed_by_noyce: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_method: Option<InstallMethod>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl AlwaysOnRecord {
    fn from_status(
        status: RemoteAlwaysOnStatus,
        platform: Option<RemotePlatform>,
        previous: Option<&Self>,
    ) -> Self {
        let sign_in_url = if status.state == AlwaysOnRunState::AwaitingSignIn {
            previous.and_then(|p| p.sign_in_url.clone())
        } else {
            None
        };
        let last_seen = status
            .last_seen
            .or_else(|| previous.and_then(|p| p.last_seen.clone()));
        Self {
            state: status.state,
            platform: platform.or_else(|| previous.and_then(|p| p.platform)),
            version: status
                .version
                .or_else(|| previous.and_then(|p| p.version.clone())),
            desktop_id: status
                .desktop_id
                .or_else(|| previous.and_then(|p| p.desktop_id.clone())),
            service_kind: status
                .service_kind
                .or_else(|| previous.and_then(|p| p.service_kind)),
            service_active: status.service_active,
            daemon_running: status.daemon_running,
            signed_in: status.signed_in,
            enrolled: status.enrolled,
            linger_enabled: status.linger_enabled,
            installed_by_noyce: status.installed_by_noyce
                || previous.is_some_and(|p| p.installed_by_noyce),
            install_method: status
                .install_method
                .or_else(|| previous.and_then(|p| p.install_method)),
            install_path: status
                .install_path
                .or_else(|| previous.and_then(|p| p.install_path.clone())),
            last_seen,
            checked_at: status.checked_at,
            sign_in_url,
            note: previous.and_then(|p| p.note.clone()),
            error: None,
        }
    }
}

/// Returns whether this module handles `kind`.
pub(crate) fn handles(kind: &str) -> bool {
    matches!(
        kind,
        "ssh_always_on_plan"
            | "ssh_always_on_setup"
            | "ssh_always_on_finish_signin"
            | "ssh_always_on_status"
            | "ssh_always_on_teardown"
    )
}

pub(crate) fn load_records(db: &Database) -> BTreeMap<String, AlwaysOnRecord> {
    db.conn_query_pref(ALWAYS_ON_PREF_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<BTreeMap<String, AlwaysOnRecord>>(&raw).ok())
        .unwrap_or_default()
}

fn save_record(db: &Database, target_id: &str, record: &AlwaysOnRecord) {
    let mut all = load_records(db);
    all.insert(target_id.to_owned(), record.clone());
    if let Ok(encoded) = serde_json::to_string(&all) {
        let _ = db.conn_execute_pref(ALWAYS_ON_PREF_KEY, &encoded);
    }
}

pub(crate) fn forget_record(db: &Database, target_id: &str) {
    let mut all = load_records(db);
    if all.remove(target_id).is_some()
        && let Ok(encoded) = serde_json::to_string(&all)
    {
        let _ = db.conn_execute_pref(ALWAYS_ON_PREF_KEY, &encoded);
    }
}

fn err_reply(message: impl Into<String>) -> Value {
    json!({"type": "error", "message": message.into()})
}

fn no_target() -> Value {
    err_reply("SSH target not found.")
}

async fn target_from(db: &Db, request: &Value) -> Option<SshTarget> {
    let id = request.get("target_id").and_then(Value::as_str)?;
    let guard = db.lock().await;
    load_targets(&guard).into_iter().find(|t| t.id == id)
}

/// Encodes a PowerShell script as UTF-16LE Base64 for `powershell -EncodedCommand`.
fn encode_powershell_command(script: &str) -> String {
    let utf16_bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    noyce_core::file_preview::encode_base64(&utf16_bytes)
}

/// Runs a PowerShell script on a Windows OpenSSH target without cmd/shell quoting hazards.
async fn run_powershell(
    target: &SshTarget,
    script: &str,
    stdin: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<Ran, RunError> {
    let Some(program) = ssh_program() else {
        return Err(RunError::Missing);
    };
    let encoded = encode_powershell_command(script);
    let mut ssh_args = build_ssh_args(target);
    ssh_args.push(format!(
        "powershell -NoProfile -NonInteractive -EncodedCommand {encoded}"
    ));
    let mut command = std::process::Command::new(program);
    command.args(&ssh_args);
    hide_window(&mut command);
    let command = tokio::process::Command::from(command);
    let output = match tokio::time::timeout(
        timeout,
        run_piped(command, stdin, MAX_STDOUT, MAX_STDERR),
    )
    .await
    {
        Ok(Ok(output)) => output,
        Ok(Err(err)) => {
            return Err(RunError::Connection(
                "ssh_failed",
                format!("Could not run remote PowerShell over SSH ({err:?})."),
            ));
        }
        Err(_) => {
            return Err(RunError::Connection(
                "unreachable",
                format!(
                    "{} did not answer within {} seconds.",
                    label(target),
                    timeout.as_secs()
                ),
            ));
        }
    };
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    match output.status.code() {
        Some(255) | None => {
            let (code, msg) = classify(target, &stderr);
            Err(RunError::Connection(code, msg))
        }
        Some(code) => Ok(Ran {
            code,
            stdout: output.stdout,
            stderr,
        }),
    }
}

pub(crate) async fn run_for_platform(
    target: &SshTarget,
    platform: RemotePlatform,
    script: &str,
    stdin: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<Ran, Value> {
    let res = match platform {
        RemotePlatform::Windows => run_powershell(target, script, stdin, timeout).await,
        RemotePlatform::Linux | RemotePlatform::Macos => {
            run_raw(target, script, &[], stdin, timeout).await
        }
    };
    res.map_err(|err| err.reply())
}

/// Probes the SSH target, trying POSIX `sh` first and falling back to PowerShell for Windows OpenSSH.
async fn probe_host(target: &SshTarget) -> Result<HostProbe, Value> {
    let unix_attempt = run_raw(target, probe_unix_script(), &[], None, PROBE_TIMEOUT).await;
    match unix_attempt {
        Ok(ran) => {
            let stdout = String::from_utf8_lossy(&ran.stdout);
            if let Ok(probe) = parse_probe_output(&stdout) {
                return Ok(probe);
            }
            // Windows OpenSSH with cmd.exe or PowerShell default shell rejects `sh -lc`.
            if let Ok(win_ran) =
                run_powershell(target, probe_windows_script(), None, PROBE_TIMEOUT).await
            {
                let win_out = String::from_utf8_lossy(&win_ran.stdout);
                if let Ok(probe) = parse_probe_output(&win_out) {
                    return Ok(probe);
                }
            }
            let detail = first_error_line(&ran.stderr);
            Err(err_reply(format!(
                "Could not inspect {} for always-on setup{detail}.",
                label(target)
            )))
        }
        Err(RunError::Missing) => Err(err_reply(SSH_MISSING)),
        Err(err) => Err(err.reply()),
    }
}

fn first_error_line(stderr: &str) -> String {
    let redacted = noyce_core::redact::redact_summary("", stderr);
    let line = redacted
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("");
    if line.is_empty() {
        String::new()
    } else {
        format!(": {}", line.chars().take(240).collect::<String>())
    }
}

/// Downloads `SHA256SUMS-v<version>.txt` on the desktop to pin the expected asset digest.
///
/// If the desktop is offline or blocked from reaching `noyce.dev`, returns `Ok(None)` so the
/// remote machine still downloads and verifies `SHA256SUMS-v<version>.txt` directly.
/// If the manifest IS fetched but lacks a valid checksum for the target asset, returns `Err`.
fn downloads_base_url() -> String {
    noyce_core::branding::branding().map_or_else(
        || DEFAULT_DOWNLOADS_BASE_URL.to_owned(),
        |b| format!("{}/downloads", b.base_url.trim_end_matches('/')),
    )
}

async fn fetch_pinned_checksum(
    base_url: &str,
    version: &str,
    platform: RemotePlatform,
    arch: noyce_core::always_on::RemoteArch,
) -> Result<Option<String>, String> {
    let asset = release_asset_name(version, platform, arch)?;
    let url = checksums_manifest_url(base_url, version)?;
    let Ok(client) = crate::loopback_http::client_builder()
        .timeout(Duration::from_secs(10))
        .build()
    else {
        return Ok(None);
    };
    let Ok(resp) = client.get(&url).send().await else {
        return Ok(None);
    };
    if !resp.status().is_success() {
        return Ok(None);
    }
    let Ok(manifest) = resp.text().await else {
        return Ok(None);
    };
    parse_sha256sums(&manifest, &asset).map(Some)
}

/// Optionally reads `last_seen_at` for `desktop_id` from the signed-in account's `spawnt_desktops`
/// directory (read-only; fails open to `None` when signed out or offline).
async fn account_last_seen(desktop_id: &str) -> Option<String> {
    if !crate::account_devices::is_hex(desktop_id, 32) {
        return None;
    }
    let client = crate::loopback_http::client_builder()
        .timeout(Duration::from_secs(5))
        .build()
        .ok()?;
    let session_path = noyce_platform::noyce_home().join("session.json");
    let auth = crate::sync::read_cloud_auth(&client, &session_path)
        .await
        .ok()??;
    let url = format!(
        "{}/rest/v1/spawnt_desktops?user_id=eq.{}&id=eq.{desktop_id}&select=last_seen_at",
        auth.base_url, auth.user_id
    );
    let rows = client
        .get(url)
        .header("apikey", &auth.public_key)
        .bearer_auth(&auth.access_token)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json::<Vec<Value>>()
        .await
        .ok()?;
    rows.first()
        .and_then(|r| r["last_seen_at"].as_str())
        .map(str::to_owned)
}

async fn refresh_remote_status(
    target: &SshTarget,
    platform: RemotePlatform,
    previous: Option<&AlwaysOnRecord>,
) -> Result<AlwaysOnRecord, Value> {
    let script = status_script(platform);
    let ran = run_for_platform(target, platform, &script, None, PROBE_TIMEOUT).await?;
    let now = chrono::Utc::now().to_rfc3339();
    let stdout = String::from_utf8_lossy(&ran.stdout);
    let parsed = parse_status_output(&stdout, &now).map_err(err_reply)?;
    let mut record = AlwaysOnRecord::from_status(parsed, Some(platform), previous);
    if let Some(ref desktop_id) = record.desktop_id
        && let Some(seen) = account_last_seen(desktop_id).await
    {
        record.last_seen = Some(seen);
    }
    Ok(record)
}

fn parse_installed_path(stdout: &str) -> Option<String> {
    stdout.lines().find_map(|line| {
        line.trim_end_matches('\r')
            .strip_prefix("installed_path=")
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
    })
}

fn parse_linger_enabled(stdout: &str) -> bool {
    stdout
        .lines()
        .any(|line| line.trim_end_matches('\r').trim() == "linger=yes")
}

/// Handles `ssh_always_on_*` commands routed through `ssh::remote_command`.
pub(crate) async fn remote_command(
    db: &Db,
    request: &Value,
    read_only_credential_sync: bool,
) -> Value {
    let kind = request.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "ssh_always_on_plan" => cmd_plan(db, request, read_only_credential_sync).await,
        "ssh_always_on_setup" => cmd_setup(db, request, read_only_credential_sync).await,
        "ssh_always_on_finish_signin" => cmd_finish_signin(db, request).await,
        "ssh_always_on_status" => cmd_status(db, request).await,
        "ssh_always_on_teardown" => cmd_teardown(db, request).await,
        _ => err_reply("Unsupported always-on command."),
    }
}

async fn cmd_plan(db: &Db, request: &Value, read_only_credential_sync: bool) -> Value {
    let Some(target) = target_from(db, request).await else {
        return no_target();
    };
    let include_sync = request["sync_sign_ins"].as_bool().unwrap_or(false);
    let probe = match probe_host(&target).await {
        Ok(p) => p,
        Err(reply) => return reply,
    };
    let version = env!("CARGO_PKG_VERSION");
    let plan = match build_plan(&probe, version, include_sync) {
        Ok(plan) => plan,
        Err(msg) => return err_reply(msg),
    };
    let sync_view = crate::credential_sync::command(
        db,
        &json!({"type": "credential_sync"}),
        read_only_credential_sync,
    )
    .await;
    let machine_synced = sync_view["machines"].as_array().is_some_and(|list| {
        list.iter()
            .any(|m| m["target_id"].as_str() == Some(target.id.as_str()) && m["on"] != false)
    });
    let saved = load_records(&*db.lock().await).remove(&target.id);
    json!({
        "type": "ssh_always_on_plan",
        "target_id": target.id,
        "plan": plan,
        "status": saved,
        "sign_in_sync": {
            "enabled": sync_view["enabled"].as_bool().unwrap_or(false),
            "read_only": sync_view["read_only"].as_bool().unwrap_or(read_only_credential_sync),
            "machine_on": machine_synced,
            "agents": sync_view["agents"],
        }
    })
}

async fn cmd_setup(db: &Db, request: &Value, read_only_credential_sync: bool) -> Value {
    let Some(target) = target_from(db, request).await else {
        return no_target();
    };
    if request["confirmed"] != Value::Bool(true) {
        return err_reply(
            "Always-on setup requires explicit confirmation after reviewing the steps.",
        );
    }
    let provider = match validate_oauth_provider(request["provider"].as_str().unwrap_or("github")) {
        Ok(p) => p,
        Err(msg) => return err_reply(msg),
    };
    let sync_sign_ins = request["sync_sign_ins"].as_bool().unwrap_or(false);
    let sync_agents: Option<Vec<String>> = request["sync_agents"].as_array().map(|arr| {
        arr.iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    });

    let probe = match probe_host(&target).await {
        Ok(p) => p,
        Err(reply) => return reply,
    };
    let version = env!("CARGO_PKG_VERSION");
    let plan = match build_plan(&probe, version, sync_sign_ins) {
        Ok(p) => p,
        Err(msg) => return err_reply(msg),
    };

    // Step 1: Install matching Noyce binary (verified against SHA256SUMS) unless already matching.
    let (noyce_bin, installed_by_noyce) = if plan.already_installed {
        let bin = probe
            .existing_noyce_path
            .clone()
            .unwrap_or_else(|| "noyce".to_owned());
        (bin, false)
    } else {
        let base_url = downloads_base_url();
        let pinned_sha = if plan.install_method == InstallMethod::ReleaseArchive {
            match fetch_pinned_checksum(&base_url, &plan.version, plan.platform, plan.arch).await {
                Ok(sha) => sha,
                Err(msg) => return err_reply(msg),
            }
        } else {
            None
        };
        let install_script = match plan.platform {
            RemotePlatform::Windows => install_windows_script(
                &plan.version,
                plan.arch,
                &base_url,
                pinned_sha.as_deref(),
                plan.install_method,
            ),
            RemotePlatform::Linux | RemotePlatform::Macos => install_unix_script(
                &plan.version,
                plan.platform,
                plan.arch,
                &base_url,
                pinned_sha.as_deref(),
                plan.install_method,
            ),
        };
        let install_script = match install_script {
            Ok(s) => s,
            Err(msg) => return err_reply(msg),
        };
        let ran = match run_for_platform(
            &target,
            plan.platform,
            &install_script,
            None,
            INSTALL_TIMEOUT,
        )
        .await
        {
            Ok(r) => r,
            Err(reply) => return reply,
        };
        if ran.code != 0 {
            let detail = first_error_line(&ran.stderr);
            return err_reply(format!(
                "Could not install Noyce v{} on {}{detail}.",
                plan.version,
                label(&target)
            ));
        }
        let stdout = String::from_utf8_lossy(&ran.stdout);
        let default_path = if plan.platform == RemotePlatform::Windows {
            "noyce.exe".to_owned()
        } else {
            "$HOME/.local/bin/noyce".to_owned()
        };
        let path = parse_installed_path(&stdout).unwrap_or(default_path);
        (path, true)
    };

    // Step 2: Configure persistent headless service (systemd + linger / launchd / scheduled task / tmux).
    let svc_script = match service_setup_script(
        plan.service_kind,
        plan.platform,
        &noyce_bin,
        &plan.version,
        installed_by_noyce,
        plan.install_method,
    ) {
        Ok(s) => s,
        Err(msg) => return err_reply(msg),
    };
    let svc_ran =
        match run_for_platform(&target, plan.platform, &svc_script, None, ACTION_TIMEOUT).await {
            Ok(r) => r,
            Err(reply) => return reply,
        };
    if svc_ran.code != 0 {
        let detail = first_error_line(&svc_ran.stderr);
        return err_reply(format!(
            "Installed Noyce v{}, but could not start the {} on {}{detail}.",
            plan.version,
            plan.service_kind.label(),
            label(&target)
        ));
    }
    let linger_enabled = parse_linger_enabled(&String::from_utf8_lossy(&svc_ran.stdout));

    // Step 3 (optional): Enable sign-in sync for this SSH machine using existing credential_sync helpers.
    let mut sync_note: Option<String> = None;
    if sync_sign_ins {
        if read_only_credential_sync {
            sync_note = Some(crate::remote_scope::SIGN_IN_SYNC_FROM_REMOTE.to_owned());
        } else {
            let mut set_req = json!({"type": "credential_sync", "action": "set", "enabled": true});
            if let Some(items) = sync_agents
                && !items.is_empty()
            {
                set_req["items"] = json!(items);
            }
            let set_res = crate::credential_sync::command(db, &set_req, false).await;
            if set_res["type"] == "error" {
                sync_note = set_res["message"].as_str().map(str::to_owned);
            } else {
                let mach_res = crate::credential_sync::command(
                    db,
                    &json!({"type": "credential_sync", "action": "machine", "target_id": target.id, "on": true}),
                    false,
                )
                .await;
                if mach_res["type"] == "error" {
                    sync_note = mach_res["message"].as_str().map(str::to_owned);
                }
            }
        }
    }

    // Step 4: Start out-of-band PKCE OAuth sign-in on the remote daemon (never copying desktop session token).
    let oauth_script = match oauth_start_script(plan.platform, provider) {
        Ok(s) => s,
        Err(msg) => return err_reply(msg),
    };
    let oauth_ran =
        match run_for_platform(&target, plan.platform, &oauth_script, None, ACTION_TIMEOUT).await {
            Ok(r) => r,
            Err(reply) => return reply,
        };
    if oauth_ran.code != 0 {
        let detail = first_error_line(&oauth_ran.stderr);
        return err_reply(format!(
            "The headless daemon started on {}, but sign-in could not start{detail}.",
            label(&target)
        ));
    }
    let oauth_outcome = match parse_oauth_start_output(&String::from_utf8_lossy(&oauth_ran.stdout))
    {
        Ok(o) => o,
        Err(msg) => return err_reply(msg),
    };

    let service_note = match (plan.service_kind, linger_enabled, plan.service_note) {
        (ServiceKind::SystemdUser, false, None) => Some(
            "systemd service is running, but loginctl enable-linger was not permitted. Ask an administrator to run `loginctl enable-linger` so it stays running after logout."
                .to_owned(),
        ),
        (_, _, note) => note,
    };
    let combined_note = match (service_note, sync_note) {
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    let record = match oauth_outcome {
        OAuthStartOutcome::AlreadySignedIn => {
            // Already signed in on that machine: enroll explicitly right away.
            let enroll_ran = match run_for_platform(
                &target,
                plan.platform,
                &enroll_script(plan.platform),
                None,
                ACTION_TIMEOUT,
            )
            .await
            {
                Ok(r) => r,
                Err(reply) => return reply,
            };
            if enroll_ran.code != 0 {
                let detail = first_error_line(&enroll_ran.stderr);
                return err_reply(format!(
                    "Could not enroll {} for Remote{detail}.",
                    label(&target)
                ));
            }
            let mut rec = match refresh_remote_status(&target, plan.platform, None).await {
                Ok(r) => r,
                Err(_) => AlwaysOnRecord {
                    state: AlwaysOnRunState::Running,
                    platform: Some(plan.platform),
                    version: Some(plan.version.clone()),
                    service_kind: Some(plan.service_kind),
                    service_active: true,
                    daemon_running: true,
                    signed_in: true,
                    enrolled: true,
                    linger_enabled,
                    installed_by_noyce,
                    install_method: Some(plan.install_method),
                    install_path: Some(noyce_bin),
                    last_seen: Some(chrono::Utc::now().to_rfc3339()),
                    checked_at: Some(chrono::Utc::now().to_rfc3339()),
                    ..AlwaysOnRecord::default()
                },
            };
            rec.installed_by_noyce = installed_by_noyce;
            rec.note = combined_note;
            rec
        }
        OAuthStartOutcome::AuthorizeUrl(url) => AlwaysOnRecord {
            state: AlwaysOnRunState::AwaitingSignIn,
            platform: Some(plan.platform),
            version: Some(plan.version.clone()),
            desktop_id: None,
            service_kind: Some(plan.service_kind),
            service_active: true,
            daemon_running: true,
            signed_in: false,
            enrolled: false,
            linger_enabled,
            installed_by_noyce,
            install_method: Some(plan.install_method),
            install_path: Some(noyce_bin),
            last_seen: None,
            checked_at: Some(chrono::Utc::now().to_rfc3339()),
            sign_in_url: Some(url),
            note: combined_note,
            error: None,
        },
    };

    save_record(&*db.lock().await, &target.id, &record);
    json!({
        "type": "ssh_always_on_setup",
        "target_id": target.id,
        "status": record,
    })
}

async fn cmd_finish_signin(db: &Db, request: &Value) -> Value {
    let Some(target) = target_from(db, request).await else {
        return no_target();
    };
    let code = match validate_oauth_code(request["code"].as_str().unwrap_or("")) {
        Ok(c) => c,
        Err(msg) => return err_reply(msg),
    };
    let prev = load_records(&*db.lock().await).remove(&target.id);
    let platform = match prev.as_ref().and_then(|r| r.platform) {
        Some(p) => p,
        None => match probe_host(&target).await {
            Ok(p) => p.platform,
            Err(reply) => return reply,
        },
    };

    // Pass ONLY the one-time code via stdin, never in argv, and never any desktop token.
    let finish_script = oauth_finish_script(platform);
    let stdin = Some(format!("{code}\n").into_bytes());
    let ran = match run_for_platform(&target, platform, &finish_script, stdin, ACTION_TIMEOUT).await
    {
        Ok(r) => r,
        Err(reply) => return reply,
    };
    if ran.code != 0 {
        let server_error = serde_json::from_str::<Value>(ran.stderr.trim())
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_owned));
        let msg = server_error.unwrap_or_else(|| {
            let detail = first_error_line(&ran.stderr);
            format!(
                "Could not finish sign-in on {}{detail}. Make sure the code is pasted within 5 minutes of opening the link.",
                label(&target)
            )
        });
        return err_reply(msg);
    }

    let mut record = match refresh_remote_status(&target, platform, prev.as_ref()).await {
        Ok(r) => r,
        Err(_) => AlwaysOnRecord {
            state: AlwaysOnRunState::Running,
            platform: Some(platform),
            signed_in: true,
            enrolled: true,
            daemon_running: true,
            service_active: true,
            last_seen: Some(chrono::Utc::now().to_rfc3339()),
            checked_at: Some(chrono::Utc::now().to_rfc3339()),
            sign_in_url: None,
            ..prev.unwrap_or_default()
        },
    };
    record.sign_in_url = None;
    save_record(&*db.lock().await, &target.id, &record);
    // The person set Noyce up there and signed it in: it reads Jake as this computer does.
    crate::jake::devices::after_ssh_setup(db, &target.id);
    json!({
        "type": "ssh_always_on_finish_signin",
        "target_id": target.id,
        "status": record,
    })
}

async fn cmd_status(db: &Db, request: &Value) -> Value {
    let Some(target) = target_from(db, request).await else {
        return no_target();
    };
    let prev = load_records(&*db.lock().await).remove(&target.id);
    let platform = match prev.as_ref().and_then(|r| r.platform) {
        Some(p) => p,
        None => match probe_host(&target).await {
            Ok(p) => p.platform,
            Err(reply) => return reply,
        },
    };
    let record = match refresh_remote_status(&target, platform, prev.as_ref()).await {
        Ok(r) => r,
        Err(reply) => return reply,
    };
    if record.state == AlwaysOnRunState::NotConfigured {
        forget_record(&*db.lock().await, &target.id);
    } else {
        save_record(&*db.lock().await, &target.id, &record);
    }
    json!({
        "type": "ssh_always_on_status",
        "target_id": target.id,
        "status": record,
    })
}

async fn cmd_teardown(db: &Db, request: &Value) -> Value {
    let Some(target) = target_from(db, request).await else {
        return no_target();
    };
    if request["confirmed"] != Value::Bool(true) {
        return err_reply("Turning off always-on Remote requires explicit confirmation.");
    }
    let prev = load_records(&*db.lock().await).remove(&target.id);
    let platform = match prev.as_ref().and_then(|r| r.platform) {
        Some(p) => p,
        None => match probe_host(&target).await {
            Ok(p) => p.platform,
            Err(reply) => return reply,
        },
    };
    // Probe live managed metadata first so we only remove a binary that Noyce installed.
    let live = refresh_remote_status(&target, platform, prev.as_ref())
        .await
        .ok();
    let effective = live.as_ref().or(prev.as_ref());
    let remove_binary = effective.is_some_and(|r| r.installed_by_noyce);
    let service_kind = effective.and_then(|r| r.service_kind);
    let install_method = effective.and_then(|r| r.install_method);
    let install_path = effective.and_then(|r| r.install_path.as_deref());

    let script = teardown_script(
        platform,
        service_kind,
        remove_binary,
        install_method,
        install_path,
    );
    let ran = match run_for_platform(&target, platform, &script, None, ACTION_TIMEOUT).await {
        Ok(r) => r,
        Err(reply) => return reply,
    };
    if ran.code != 0 {
        let detail = first_error_line(&ran.stderr);
        return err_reply(format!(
            "Could not turn off always-on Remote on {}{detail}.",
            label(&target)
        ));
    }

    forget_record(&*db.lock().await, &target.id);
    json!({
        "type": "ssh_always_on_teardown",
        "target_id": target.id,
        "removed_binary": remove_binary,
        "status": AlwaysOnRecord::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db_with_target() -> Db {
        let db = Database::open_in_memory().expect("in-memory db");
        let targets = vec![SshTarget {
            id: "t1".to_owned(),
            host: "devbox.example.com".to_owned(),
            user: Some("dev".to_owned()),
            port: Some(22),
            cwd: "~/app".to_owned(),
            name: Some("Dev Box".to_owned()),
        }];
        db.conn_execute_pref(
            "ssh_targets",
            &serde_json::to_string(&targets).expect("encode"),
        )
        .expect("save targets");
        Arc::new(AsyncMutex::new(db))
    }

    #[tokio::test]
    async fn setup_and_teardown_require_explicit_confirmation() {
        let db = db_with_target();
        let setup_refused = remote_command(
            &db,
            &json!({"type": "ssh_always_on_setup", "target_id": "t1"}),
            false,
        )
        .await;
        assert_eq!(setup_refused["type"], "error");
        assert!(
            setup_refused["message"]
                .as_str()
                .is_some_and(|m| m.contains("confirmation"))
        );

        let teardown_refused = remote_command(
            &db,
            &json!({"type": "ssh_always_on_teardown", "target_id": "t1", "confirmed": false}),
            false,
        )
        .await;
        assert_eq!(teardown_refused["type"], "error");
        assert!(
            teardown_refused["message"]
                .as_str()
                .is_some_and(|m| m.contains("confirmation"))
        );
    }

    #[tokio::test]
    async fn finish_signin_rejects_invalid_codes_before_ssh() {
        let db = db_with_target();
        for bad in ["", "   ", "code with spaces", "code;rm -rf /"] {
            let reply = remote_command(
                &db,
                &json!({"type": "ssh_always_on_finish_signin", "target_id": "t1", "code": bad}),
                false,
            )
            .await;
            assert_eq!(reply["type"], "error", "should reject {bad:?}");
            assert!(
                reply["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("not a valid sign-in code"))
            );
        }
    }

    #[test]
    fn record_round_trips_and_forgets_cleanly() {
        let db = Database::open_in_memory().expect("db");
        let rec = AlwaysOnRecord {
            state: AlwaysOnRunState::Running,
            platform: Some(RemotePlatform::Linux),
            version: Some("2.4.1".to_owned()),
            desktop_id: Some("0123456789abcdef0123456789abcdef".to_owned()),
            service_kind: Some(ServiceKind::SystemdUser),
            service_active: true,
            daemon_running: true,
            signed_in: true,
            enrolled: true,
            linger_enabled: true,
            installed_by_noyce: true,
            install_method: Some(InstallMethod::ReleaseArchive),
            install_path: Some("/home/dev/.local/bin/noyce".to_owned()),
            last_seen: Some("2026-12-20T12:00:00Z".to_owned()),
            checked_at: Some("2026-12-20T12:00:00Z".to_owned()),
            sign_in_url: None,
            note: None,
            error: None,
        };
        save_record(&db, "t1", &rec);
        assert_eq!(load_records(&db).get("t1"), Some(&rec));
        forget_record(&db, "t1");
        assert!(load_records(&db).is_empty());
    }

    #[test]
    fn encodes_powershell_command_as_utf16le_base64() {
        let encoded = encode_powershell_command("Write-Output ok");
        assert!(!encoded.is_empty());
        assert!(encoded.is_ascii());
    }
}
