//! Pure read-only domain types and CLI JSON parsers for Docker and Kubernetes monitors.
//!
//! All values parsed from external `docker ps --format json` and `kubectl get pods -o json`
//! output pass through [`crate::redact::redact_summary`] where user-supplied text appears.
//! Environment variables, secrets, and raw container logs are never parsed or persisted.

use crate::redact::redact_summary;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Maximum containers kept in a single read-only Docker snapshot.
pub const MAX_CONTAINERS: usize = 256;

/// Maximum pods kept in a single read-only Kubernetes snapshot.
pub const MAX_PODS: usize = 256;

/// Read-only summary of one local Docker container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DockerContainer {
    /// Shortened container identifier (up to 12 characters).
    pub id: String,
    /// Container display name with any leading `'/'` removed and redacted.
    pub name: String,
    /// Container image reference passed through redaction.
    pub image: String,
    /// Normalized lifecycle state (`running`, `paused`, `restarting`, `exited`, `created`, `dead`, `unknown`).
    pub state: String,
    /// Human-readable Docker status string passed through redaction.
    pub status: String,
    /// Extracted health check state (`healthy`, `unhealthy`, `starting`) when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<String>,
    /// Redacted published or exposed port mappings.
    #[serde(default)]
    pub ports: Vec<String>,
    /// Compose project label (`com.docker.compose.project`) when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// When the engine created the container, RFC 3339 UTC, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    /// Whole seconds from `created_at` to the snapshot, when both are known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age_seconds: Option<u64>,
    /// Which engine reported it: empty for this computer's `docker`, `wsl:<distro>` for a distro's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub engine: String,
    /// Whether Noyce may stop it; see [`stop_refusal`].
    #[serde(default)]
    pub stoppable: bool,
    /// The folder it was started from (Compose, Dev Containers or Supabase CLI label). Used by the
    /// stop rule and never sent to a console.
    #[serde(skip)]
    pub workdir: Option<String>,
    /// Labels or name mark it as Kubernetes or Docker Desktop machinery. Never sent.
    #[serde(skip)]
    pub system: bool,
    /// Declared trust level (`"exact"` from Docker CLI output).
    pub trust: &'static str,
}

/// Read-only snapshot of local Docker containers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DockerSnapshot {
    /// Whether `docker` responded cleanly during this inspection.
    pub available: bool,
    /// Observed containers capped at [`MAX_CONTAINERS`].
    pub containers: Vec<DockerContainer>,
    /// Plain-English notice when unavailable or degraded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    /// Declared trust level (`"exact"` when available, `"unknown"` otherwise).
    pub trust: &'static str,
}

impl DockerSnapshot {
    /// Builds an unavailable Docker snapshot with explicit `"unknown"` trust.
    #[must_use]
    pub fn unavailable(notice: impl Into<String>) -> Self {
        Self {
            available: false,
            containers: Vec::new(),
            notice: Some(notice.into()),
            trust: "unknown",
        }
    }
}

/// Read-only summary of one Kubernetes pod.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct K8sPod {
    /// Pod name.
    pub name: String,
    /// Pod namespace.
    pub namespace: String,
    /// Normalized Kubernetes pod phase (`Pending`, `Running`, `Succeeded`, `Failed`, `Unknown`).
    pub phase: String,
    /// Count of containers currently reporting `ready = true`.
    pub ready_containers: u32,
    /// Total non-init containers configured or observed in the pod.
    pub total_containers: u32,
    /// Sum of container and init-container restart counts.
    pub restarts: u32,
    /// Effective status or container failure reason (e.g. `CrashLoopBackOff`), redacted.
    pub status_text: String,
    /// Assigned cluster node name, when scheduled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Pod start time or creation timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    /// Whole seconds from `started_at` to the snapshot, when both are known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age_seconds: Option<u64>,
    /// Declared trust level (`"exact"` from Kubernetes API/CLI output).
    pub trust: &'static str,
}

/// Read-only snapshot of Kubernetes pods in kubectl's current context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct K8sSnapshot {
    /// Whether `kubectl` responded cleanly during this inspection.
    pub available: bool,
    /// The kubectl context read (redacted), when kubectl reported one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Observed pods capped at [`MAX_PODS`].
    pub pods: Vec<K8sPod>,
    /// Plain-English notice when unavailable or degraded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    /// Declared trust level (`"exact"` when available, `"unknown"` otherwise).
    pub trust: &'static str,
}

impl K8sSnapshot {
    /// Builds an unavailable Kubernetes snapshot with explicit `"unknown"` trust.
    #[must_use]
    pub fn unavailable(context: Option<String>, notice: impl Into<String>) -> Self {
        Self {
            available: false,
            context,
            pods: Vec::new(),
            notice: Some(notice.into()),
            trust: "unknown",
        }
    }
}

fn non_empty_redacted(raw: Option<&str>) -> Option<String> {
    let trimmed = raw.map(str::trim).filter(|s| !s.is_empty())?;
    let cleaned = redact_summary("", trimmed);
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn normalize_docker_state(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "running" | "up" => "running",
        "paused" => "paused",
        "restarting" => "restarting",
        "exited" | "stopped" => "exited",
        "created" => "created",
        "dead" => "dead",
        _ => "unknown",
    }
}

fn extract_docker_health(raw_health: Option<&str>, status: &str) -> Option<String> {
    if let Some(health) = raw_health.map(str::trim).filter(|s| !s.is_empty()) {
        let lower = health.to_ascii_lowercase();
        if matches!(lower.as_str(), "healthy" | "unhealthy" | "starting") {
            return Some(lower);
        }
    }
    let lower_status = status.to_ascii_lowercase();
    if lower_status.contains("(unhealthy)") {
        Some("unhealthy".to_owned())
    } else if lower_status.contains("(healthy)") {
        Some("healthy".to_owned())
    } else if lower_status.contains("(health: starting)") || lower_status.contains("(starting)") {
        Some("starting".to_owned())
    } else {
        None
    }
}

/// Labels from `docker ps` JSON: an object, or the CLI's `k=v,k=v` string, where a value may
/// itself hold commas (Compose lists several config files that way).
fn parse_labels(value: Option<&Value>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    match value {
        Some(Value::Object(map)) => {
            for (k, v) in map {
                if let Some(v) = v.as_str() {
                    out.push((k.clone(), v.to_owned()));
                }
            }
        }
        Some(Value::String(raw)) => {
            for part in raw.split(',') {
                match part.split_once('=') {
                    Some((k, v))
                        if !k.is_empty()
                            && k.chars().all(|c| {
                                c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '/')
                            }) =>
                    {
                        out.push((k.to_owned(), v.to_owned()));
                    }
                    _ => {
                        if let Some(last) = out.last_mut() {
                            last.1.push(',');
                            last.1.push_str(part);
                        }
                    }
                }
            }
        }
        _ => {}
    }
    out
}

fn label<'a>(labels: &'a [(String, String)], key: &str) -> Option<&'a str> {
    labels
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty())
}

/// Labels that record the folder a container was started from.
const WORKDIR_LABELS: [&str; 3] = [
    "com.docker.compose.project.working_dir",
    "devcontainer.local_folder",
    "com.supabase.cli.workdir",
];

/// Label prefixes of Kubernetes nodes and pods (Docker Desktop, kind, minikube, k3d) and of
/// Docker Desktop's own containers.
const SYSTEM_LABEL_PREFIXES: [&str; 6] = [
    "io.kubernetes.",
    "io.x-k8s.",
    "name.minikube.sigs.k8s.io",
    "k3d.",
    "com.docker.desktop.",
    "desktop.docker.io",
];

fn parse_docker_ports(value: Option<&Value>) -> Vec<String> {
    let ports: Vec<String> = match value {
        Some(Value::String(raw)) => raw
            .split(',')
            .filter_map(|p| non_empty_redacted(Some(p)))
            .collect(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| {
                if let Some(s) = item.as_str() {
                    return non_empty_redacted(Some(s));
                }
                // Docker's API names (PrivatePort) or Podman's (container_port).
                let field =
                    |docker: &str, podman: &str| item.get(docker).or_else(|| item.get(podman));
                let private = field("PrivatePort", "container_port").and_then(Value::as_u64)?;
                let kind = field("Type", "protocol")
                    .and_then(Value::as_str)
                    .unwrap_or("tcp");
                if let Some(public) = field("PublicPort", "host_port").and_then(Value::as_u64) {
                    let ip = field("IP", "host_ip")
                        .and_then(Value::as_str)
                        .filter(|ip| !ip.is_empty())
                        .unwrap_or("0.0.0.0");
                    non_empty_redacted(Some(&format!("{ip}:{public}->{private}/{kind}")))
                } else {
                    non_empty_redacted(Some(&format!("{private}/{kind}")))
                }
            })
            .collect(),
        _ => Vec::new(),
    };
    // Docker lists an IPv6 twin of every published port; one line per mapping is enough.
    ports
        .iter()
        .filter(|p| {
            let twin = p
                .strip_prefix("[::]:")
                .or_else(|| p.strip_prefix(":::"))
                .map(|rest| format!("0.0.0.0:{rest}"));
            twin.is_none_or(|v4| !ports.contains(&v4))
        })
        .take(32)
        .cloned()
        .collect()
}

/// Docker's `2026-12-13 12:00:00 +0200 EET`, RFC 3339, or the API's Unix seconds, as RFC 3339 UTC.
fn docker_created_at(obj: &serde_json::Map<String, Value>) -> Option<String> {
    let at = if let Some(secs) = obj.get("Created").and_then(Value::as_i64) {
        chrono::DateTime::from_timestamp(secs, 0)
    } else {
        let raw = obj.get("CreatedAt").and_then(Value::as_str)?.trim();
        chrono::DateTime::parse_from_rfc3339(raw)
            .or_else(|_| {
                let fields: Vec<&str> = raw.split_whitespace().take(3).collect();
                chrono::DateTime::parse_from_str(&fields.join(" "), "%Y-%m-%d %H:%M:%S %z")
            })
            .ok()
            .map(|t| t.to_utc())
    }?;
    Some(at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

/// Seconds from an RFC 3339 time to `now`; `None` when unreadable or in the future.
#[must_use]
pub fn age_seconds(at: Option<&str>, now: chrono::DateTime<chrono::Utc>) -> Option<u64> {
    let at = chrono::DateTime::parse_from_rfc3339(at?).ok()?;
    u64::try_from((now - at.to_utc()).num_seconds()).ok()
}

fn parse_docker_entry(entry: &Value) -> Option<DockerContainer> {
    let obj = entry.as_object()?;
    let raw_id = obj
        .get("ID")
        .or_else(|| obj.get("Id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let id: String = raw_id.chars().take(12).collect();

    let raw_name = obj
        .get("Names")
        .and_then(|v| {
            v.as_str().map(str::to_owned).or_else(|| {
                v.as_array()
                    .and_then(|arr| arr.first())
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
        })
        .unwrap_or_default();
    let stripped_name = raw_name.trim().trim_start_matches('/');
    let name = non_empty_redacted(Some(stripped_name)).unwrap_or_else(|| id.clone());
    if id.is_empty() && name.is_empty() {
        return None;
    }

    let image = non_empty_redacted(obj.get("Image").and_then(Value::as_str)).unwrap_or_default();
    let status = non_empty_redacted(obj.get("Status").and_then(Value::as_str)).unwrap_or_default();
    let raw_state = obj
        .get("State")
        .and_then(Value::as_str)
        .unwrap_or_else(|| status.split_whitespace().next().unwrap_or_default());
    let state = normalize_docker_state(raw_state).to_owned();
    let health = extract_docker_health(
        obj.get("HealthStatus")
            .or_else(|| obj.get("Health"))
            .and_then(Value::as_str),
        &status,
    );
    let ports = parse_docker_ports(obj.get("Ports"));
    let labels = parse_labels(obj.get("Labels"));
    let project = non_empty_redacted(label(&labels, "com.docker.compose.project"));
    let workdir = WORKDIR_LABELS
        .iter()
        .find_map(|key| label(&labels, key))
        .map(str::to_owned);
    let system = stripped_name.starts_with("k8s_")
        || labels
            .iter()
            .any(|(k, _)| SYSTEM_LABEL_PREFIXES.iter().any(|p| k.starts_with(p)));

    Some(DockerContainer {
        id,
        name,
        image,
        state,
        status,
        health,
        ports,
        project,
        created_at: docker_created_at(obj),
        age_seconds: None,
        engine: String::new(),
        stoppable: false,
        workdir,
        system,
        trust: "exact",
    })
}

/// One comparable spelling of a folder, with the WSL distro it is in when that matters: a WSL
/// share is its distro and Linux path, and a Windows drive is lowercase `/mnt/<drive>/...` in no
/// distro (every distro, and Docker Desktop, sees it the same), so labels written on either side
/// of WSL match a project stored on the other, but a folder in one distro never matches the
/// same path in another.
fn folder_key(path: &str) -> (Option<String>, String) {
    let path = path.trim();
    let mnt = |path: &str| {
        path.len() > 6
            && path.starts_with("/mnt/")
            && path.as_bytes()[5].is_ascii_alphabetic()
            && path.as_bytes()[6] == b'/'
    };
    let (distro, key) = if let Some((distro, linux)) = crate::wsl::unc_to_linux(path) {
        if mnt(&linux) {
            (None, linux.to_ascii_lowercase())
        } else {
            (Some(distro.to_ascii_lowercase()), linux)
        }
    } else if let Some(drive) = crate::wsl::drive_to_mnt(path) {
        (None, drive.to_ascii_lowercase())
    } else if mnt(path) {
        (None, path.to_ascii_lowercase())
    } else {
        (None, path.to_owned())
    };
    (distro, key.trim_end_matches('/').to_owned())
}

/// Why Noyce will not stop this container, or `None` when it may.
///
/// Only a running container that a project of the user's started is stoppable: its Compose, Dev
/// Containers or Supabase CLI label names a folder inside one of `project_folders`. That keeps
/// everything else on the machine out of reach: Kubernetes nodes and pods, Docker Desktop's
/// own containers, and anything started by hand or by another tool.
#[must_use]
pub fn stop_refusal(
    container: &DockerContainer,
    project_folders: &[String],
) -> Option<&'static str> {
    if !matches!(
        container.state.as_str(),
        "running" | "paused" | "restarting"
    ) {
        return Some("This container is not running.");
    }
    if container.system {
        return Some(
            "This container belongs to Kubernetes or Docker Desktop, so Noyce leaves it alone.",
        );
    }
    let Some(workdir) = container.workdir.as_deref() else {
        return Some(
            "Noyce stops only containers started from one of your projects, and this one does not say where it was started.",
        );
    };
    let (mut place, child) = folder_key(workdir);
    // A distro's own engine ran it in that distro. This computer's engine (Docker Desktop on
    // Windows) does not say which distro a Linux folder is in, so any distro may match.
    if place.is_none() && !child.starts_with("/mnt/") {
        place = container
            .engine
            .strip_prefix("wsl:")
            .map(str::to_ascii_lowercase);
    }
    let inside = project_folders.iter().any(|root| {
        let (root_place, root) = folder_key(root);
        let same_place = match (&place, &root_place) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        !root.is_empty()
            && same_place
            && (child == root
                || child
                    .strip_prefix(&root)
                    .is_some_and(|rest| rest.starts_with('/')))
    });
    (!inside).then_some(
        "This container was started from a folder that is not one of your projects in Noyce.",
    )
}

/// Parses `docker ps --no-trunc --format json` NDJSON lines or a Docker API JSON array.
///
/// Tolerates blank lines and occasional malformed lines when at least one valid container row
/// parses; returns an error only if non-empty input yields zero valid entries due to parse errors.
///
/// # Errors
/// Returns an error if the output is malformed and produces no valid containers.
pub fn parse_docker_ps_json(raw: &str) -> Result<Vec<DockerContainer>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    if trimmed.starts_with('[') {
        let items: Vec<Value> = serde_json::from_str(trimmed)
            .map_err(|e| format!("Docker JSON array could not be parsed: {e}"))?;
        let containers: Vec<DockerContainer> = items
            .iter()
            .filter_map(parse_docker_entry)
            .take(MAX_CONTAINERS)
            .collect();
        return Ok(containers);
    }

    let mut containers = Vec::new();
    let mut bad_lines = 0usize;
    for line in trimmed.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(val) => {
                if let Some(c) = parse_docker_entry(&val) {
                    containers.push(c);
                    if containers.len() >= MAX_CONTAINERS {
                        break;
                    }
                } else {
                    bad_lines += 1;
                }
            }
            Err(_) => {
                bad_lines += 1;
            }
        }
    }
    if containers.is_empty() && bad_lines > 0 {
        return Err("Docker output contained no valid container JSON records.".to_owned());
    }
    Ok(containers)
}

fn normalize_pod_phase(raw: Option<&str>) -> &'static str {
    match raw.map(str::trim).unwrap_or_default() {
        "Pending" => "Pending",
        "Running" => "Running",
        "Succeeded" => "Succeeded",
        "Failed" => "Failed",
        _ => "Unknown",
    }
}

fn container_state_reason(status: &Value) -> Option<String> {
    let state = status.get("state")?.as_object()?;
    if let Some(reason) = state
        .get("waiting")
        .and_then(|w| w.get("reason"))
        .and_then(Value::as_str)
        .and_then(|s| non_empty_redacted(Some(s)))
    {
        return Some(reason);
    }
    if let Some(term) = state.get("terminated").and_then(Value::as_object) {
        let exit_code = term.get("exitCode").and_then(Value::as_i64).unwrap_or(0);
        if let Some(reason) = term
            .get("reason")
            .and_then(Value::as_str)
            .and_then(|s| non_empty_redacted(Some(s)))
            && (exit_code != 0 || reason != "Completed")
        {
            return Some(reason);
        }
        if exit_code != 0 {
            return Some("Error".to_owned());
        }
    }
    None
}

fn parse_pod_entry(entry: &Value) -> Option<K8sPod> {
    let obj = entry.as_object()?;
    let meta = obj.get("metadata").and_then(Value::as_object)?;
    let name = non_empty_redacted(meta.get("name").and_then(Value::as_str))?;
    let namespace = non_empty_redacted(meta.get("namespace").and_then(Value::as_str))
        .unwrap_or_else(|| "default".to_owned());

    let spec = obj.get("spec").and_then(Value::as_object);
    let node = spec
        .and_then(|s| s.get("nodeName"))
        .and_then(Value::as_str)
        .and_then(|n| non_empty_redacted(Some(n)));
    let spec_container_count = spec
        .and_then(|s| s.get("containers"))
        .and_then(Value::as_array)
        .map_or(0, |arr| u32::try_from(arr.len()).unwrap_or(u32::MAX));

    let status_obj = obj.get("status").and_then(Value::as_object);
    let phase = normalize_pod_phase(
        status_obj
            .and_then(|s| s.get("phase"))
            .and_then(Value::as_str),
    )
    .to_owned();

    let container_statuses = status_obj
        .and_then(|s| s.get("containerStatuses"))
        .and_then(Value::as_array);
    let init_statuses = status_obj
        .and_then(|s| s.get("initContainerStatuses"))
        .and_then(Value::as_array);

    let total_containers = container_statuses
        .map(|arr| u32::try_from(arr.len()).unwrap_or(u32::MAX))
        .filter(|&n| n > 0)
        .unwrap_or(spec_container_count);
    let ready_containers = container_statuses.map_or(0, |arr| {
        u32::try_from(
            arr.iter()
                .filter(|c| c.get("ready").and_then(Value::as_bool) == Some(true))
                .count(),
        )
        .unwrap_or(u32::MAX)
    });

    let sum_restarts = |arr: Option<&Vec<Value>>| -> u32 {
        arr.map_or(0, |items| {
            items
                .iter()
                .filter_map(|c| c.get("restartCount").and_then(Value::as_u64))
                .fold(0u32, |acc, n| {
                    acc.saturating_add(u32::try_from(n).unwrap_or(u32::MAX))
                })
        })
    };
    let restarts = sum_restarts(container_statuses).saturating_add(sum_restarts(init_statuses));

    let deletion_terminating = meta.contains_key("deletionTimestamp");
    let explicit_reason = init_statuses
        .into_iter()
        .flatten()
        .find_map(container_state_reason)
        .or_else(|| {
            container_statuses
                .into_iter()
                .flatten()
                .find_map(container_state_reason)
        })
        .or_else(|| {
            status_obj
                .and_then(|s| s.get("reason"))
                .and_then(Value::as_str)
                .and_then(|s| non_empty_redacted(Some(s)))
        });
    let status_text = if deletion_terminating {
        "Terminating".to_owned()
    } else {
        explicit_reason.unwrap_or_else(|| phase.clone())
    };

    let started_at = status_obj
        .and_then(|s| s.get("startTime"))
        .and_then(Value::as_str)
        .or_else(|| meta.get("creationTimestamp").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    Some(K8sPod {
        name,
        namespace,
        phase,
        ready_containers,
        total_containers,
        restarts,
        status_text,
        node,
        started_at,
        age_seconds: None,
        trust: "exact",
    })
}

/// Plain words for a `docker` call that failed, from the first line it printed.
#[must_use]
pub fn docker_failure_notice(detail: &str) -> String {
    let lower = detail.to_ascii_lowercase();
    if lower.contains("permission denied") {
        "Docker is running, but this account is not allowed to use it. On Linux, add your user to the docker group, then refresh.".to_owned()
    } else if [
        "cannot connect to the docker daemon",
        "is the docker daemon running",
        "error during connect",
        "docker_engine",
        "docker desktop is not running",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        "Docker is installed but not running. Start Docker Desktop or the Docker service, then refresh.".to_owned()
    } else {
        format!("Docker did not answer: {detail}")
    }
}

/// Plain words for a `kubectl get pods` call that failed, from the first line it printed.
#[must_use]
pub fn kubectl_failure_notice(detail: &str) -> String {
    let lower = detail.to_ascii_lowercase();
    if lower.contains("localhost:8080") || lower.contains("current-context") {
        // kubectl with no kubeconfig falls back to localhost:8080.
        "kubectl has no cluster set up, so there are no pods to show.".to_owned()
    } else if lower.contains("forbidden") {
        "Your Kubernetes account is not allowed to list pods in this context.".to_owned()
    } else if [
        "unable to connect",
        "connection refused",
        "actively refused",
        "no such host",
        "timeout",
        "dial tcp",
        "server api group list",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        "The Kubernetes cluster in kubectl's current context did not answer. Start it or switch context, then refresh.".to_owned()
    } else {
        // kubectl's own lines are log records, not words for people: never shown as they are.
        "kubectl could not list pods. Run kubectl get pods to see why.".to_owned()
    }
}

/// Parses `kubectl get pods -o json` (`PodList` or single `Pod`) output.
///
/// Only pod metadata, node assignment, and container status summaries are read; environment
/// variables, secrets, and logs are ignored.
///
/// # Errors
/// Returns an error if the output is malformed JSON or not a recognized Kubernetes object.
pub fn parse_kubectl_pods_json(raw: &str) -> Result<Vec<K8sPod>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let root: Value = serde_json::from_str(trimmed)
        .map_err(|e| format!("Kubernetes JSON output could not be parsed: {e}"))?;
    if let Some(items) = root.get("items").and_then(Value::as_array) {
        return Ok(items
            .iter()
            .filter_map(parse_pod_entry)
            .take(MAX_PODS)
            .collect());
    }
    if root.get("kind").and_then(Value::as_str) == Some("Pod")
        && let Some(pod) = parse_pod_entry(&root)
    {
        return Ok(vec![pod]);
    }
    if root.is_object()
        && root.get("kind").and_then(Value::as_str) == Some("List")
        && root.get("items").is_none()
    {
        return Ok(Vec::new());
    }
    Err("Kubernetes JSON output did not contain a PodList or Pod items array.".to_owned())
}

/// What the Running page says when kubectl has no current context.
pub const NO_KUBE_CONTEXT: &str = "kubectl has no current context, so there is no cluster to show. Pick one with kubectl config use-context.";

/// Most bytes of `docker ps` or `kubectl get pods` output read from one machine.
const MAX_MACHINE_OUTPUT: usize = 4 * 1024 * 1024;

/// Run over SSH, in `sh`, on a machine where chats run (and in a WSL distro's login shell for
/// this computer's distros): lists its containers with `docker`, or
/// `podman` when it has no `docker`, then (unless `$1` is `docker-only`) the pods in kubectl's
/// current context, each bounded by `timeout` when the machine has it. Read by
/// [`parse_machine_snapshot`]. Container command lines, environments and logs are never read.
pub const MACHINE_SNAPSHOT_SCRIPT: &str = r#"printf '\036NOYCE-RUNNING\036\n'
t=; command -v timeout >/dev/null 2>&1 && t="timeout 3"
d=; for c in docker podman; do command -v "$c" >/dev/null 2>&1 && { d=$c; break; }; done
printf '\036docker\036%s\n' "$d"
if [ -n "$d" ]; then
  { e=$( { $t "$d" ps --no-trunc --format json 2>&1 1>&3 3>&-; } ); r=$?; } 3>&1
  printf '\n\036docker-exit\036%s\n%s\n' "$r" "$e"
fi
[ "$1" = docker-only ] && exit 0
k=; command -v kubectl >/dev/null 2>&1 && k=kubectl
printf '\036kubectl\036%s\n' "$k"
if [ -n "$k" ]; then
  c=$($t kubectl config current-context 2>/dev/null)
  printf '\036context\036%s\n' "$c"
  if [ -n "$c" ]; then
    { e=$( { $t kubectl "--context=$c" get pods -A -o json --request-timeout=3s 2>&1 1>&3 3>&-; } ); r=$?; } 3>&1
    printf '\n\036kubectl-exit\036%s\n%s\n' "$r" "$e"
  fi
fi
exit 0"#;

/// Run over SSH: stops container `$1` with the tool [`MACHINE_SNAPSHOT_SCRIPT`] reads, giving it
/// 10 seconds to shut down. Exits 127 when the machine has neither `docker` nor `podman`.
pub const MACHINE_STOP_SCRIPT: &str = r#"for c in docker podman; do command -v "$c" >/dev/null 2>&1 && exec "$c" stop --time 10 "$1"; done; exit 127"#;

fn first_line_redacted(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| redact_summary("", line))
        .unwrap_or_default()
}

/// Reads [`MACHINE_SNAPSHOT_SCRIPT`] output into the machine's Docker (or Podman) and Kubernetes
/// snapshots, each `unknown` with plain words when its tool is missing, failed or was slow.
/// `None` when the script did not run.
#[must_use]
pub fn parse_machine_snapshot(stdout: &str) -> Option<(DockerSnapshot, K8sSnapshot)> {
    let start = stdout.find("\u{1e}NOYCE-RUNNING\u{1e}")?;
    // (name, value, the lines after it): a JSON body never starts a line with \x1e.
    let mut sections: Vec<(&str, &str, String)> = Vec::new();
    for line in stdout[start..].lines().skip(1) {
        let line = line.trim_end_matches('\r');
        if let Some((name, value)) = line
            .strip_prefix('\u{1e}')
            .and_then(|rest| rest.split_once('\u{1e}'))
        {
            sections.push((name, value, String::new()));
        } else if let Some((_, _, body)) = sections.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    let get = |name: &str| {
        sections
            .iter()
            .find(|(n, _, _)| *n == name)
            .map(|(_, value, body)| (*value, body.as_str()))
    };
    let slow = "did not answer in time. Refresh to try again.";
    let docker = match (get("docker"), get("docker-exit")) {
        (Some(("", _)), _) | (None, _) => DockerSnapshot::unavailable(
            "Neither Docker nor Podman is installed on that machine, or Noyce cannot find them on its PATH.",
        ),
        (Some((_, body)), Some(("0", _))) if body.len() > MAX_MACHINE_OUTPUT => {
            DockerSnapshot::unavailable("Docker output exceeded size limit.")
        }
        (Some((_, body)), Some(("0", _))) => match parse_docker_ps_json(body) {
            Ok(containers) => DockerSnapshot {
                available: true,
                containers,
                notice: None,
                trust: "exact",
            },
            Err(err) => DockerSnapshot::unavailable(err),
        },
        (Some(_), Some(("124", _)) | None) => DockerSnapshot::unavailable(format!("Docker {slow}")),
        (Some(_), Some((_, stderr))) => {
            DockerSnapshot::unavailable(docker_failure_notice(&first_line_redacted(stderr)))
        }
    };
    let context = get("context")
        .map(|(context, _)| redact_summary("", context.trim()))
        .filter(|context| !context.is_empty());
    let kubernetes = match (get("kubectl"), get("context"), get("kubectl-exit")) {
        (None, ..) => K8sSnapshot::unavailable(None, "Kubernetes was not checked."),
        (Some(("", _)), ..) => K8sSnapshot::unavailable(
            None,
            "kubectl is not installed on that machine, or Noyce cannot find it on its PATH.",
        ),
        (_, None | Some(("", _)), _) => K8sSnapshot::unavailable(None, NO_KUBE_CONTEXT),
        (_, Some((_, body)), Some(("0", _))) if body.len() > MAX_MACHINE_OUTPUT => {
            K8sSnapshot::unavailable(context, "Kubernetes output exceeded size limit.")
        }
        (_, Some((_, body)), Some(("0", _))) => match parse_kubectl_pods_json(body) {
            Ok(pods) => K8sSnapshot {
                available: true,
                context,
                pods,
                notice: None,
                trust: "exact",
            },
            Err(err) => K8sSnapshot::unavailable(context, err),
        },
        (_, _, Some(("124", _)) | None) => {
            K8sSnapshot::unavailable(context, format!("The Kubernetes cluster {slow}"))
        }
        (_, _, Some((_, stderr))) => K8sSnapshot::unavailable(
            context,
            kubectl_failure_notice(&first_line_redacted(stderr)),
        ),
    };
    Some((docker, kubernetes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine's Running read: containers from docker (or podman), pods from kubectl's current
    /// context, and plain words, never zero, for each tool that is missing, failed or slow.
    #[test]
    fn machine_snapshots_read_each_tool_or_say_why_not() {
        let rs = '\u{1e}';
        let out = |body: &str| format!("motd noise\n{rs}NOYCE-RUNNING{rs}\n{body}");
        let pods = r#"{"kind":"List","items":[{"metadata":{"name":"api-1","namespace":"shop"},"status":{"phase":"Running"}}]}"#;
        let full = out(&format!(
            "{rs}docker{rs}podman\n{{\"ID\":\"abc123\",\"Names\":\"web\",\"Image\":\"nginx\",\"State\":\"running\",\"Status\":\"Up\"}}\n\n{rs}docker-exit{rs}0\nWARN cgroups\n{rs}kubectl{rs}kubectl\n{rs}context{rs}kind-dev\n{pods}\n\n{rs}kubectl-exit{rs}0\n\n"
        ));
        let (docker, kube) = parse_machine_snapshot(&full).expect("ran");
        assert!(docker.available && docker.trust == "exact");
        assert_eq!(docker.containers[0].name, "web");
        assert!(kube.available);
        assert_eq!(kube.context.as_deref(), Some("kind-dev"));
        assert_eq!(kube.pods[0].name, "api-1");

        let missing = out(&format!("{rs}docker{rs}\n{rs}kubectl{rs}\n"));
        let (docker, kube) = parse_machine_snapshot(&missing).expect("ran");
        assert!(!docker.available && docker.trust == "unknown" && docker.containers.is_empty());
        assert!(docker.notice.unwrap().contains("Neither Docker nor Podman"));
        assert!(kube.notice.unwrap().contains("kubectl is not installed"));

        let failed = out(&format!(
            "{rs}docker{rs}docker\n\n{rs}docker-exit{rs}1\npermission denied while trying to connect\n{rs}kubectl{rs}kubectl\n{rs}context{rs}\n"
        ));
        let (docker, kube) = parse_machine_snapshot(&failed).expect("ran");
        assert!(docker.notice.unwrap().contains("not allowed"));
        assert_eq!(kube.notice.as_deref(), Some(NO_KUBE_CONTEXT));

        let slow = out(&format!(
            "{rs}docker{rs}docker\n\n{rs}docker-exit{rs}124\n\n{rs}kubectl{rs}kubectl\n{rs}context{rs}prod\n\n{rs}kubectl-exit{rs}1\nUnable to connect to the server\n"
        ));
        let (docker, kube) = parse_machine_snapshot(&slow).expect("ran");
        assert!(docker.notice.unwrap().contains("did not answer in time"));
        assert_eq!(kube.context.as_deref(), Some("prod"));
        assert!(kube.notice.unwrap().contains("did not answer"));

        // A stop's docker-only read leaves Kubernetes out; output with no marker did not run.
        let docker_only = out(&format!("{rs}docker{rs}docker\n\n{rs}docker-exit{rs}0\n\n"));
        let (docker, kube) = parse_machine_snapshot(&docker_only).expect("ran");
        assert!(docker.available && docker.containers.is_empty() && !kube.available);
        assert!(parse_machine_snapshot("sh: not found").is_none());
    }

    #[test]
    fn parses_docker_ndjson_with_health_compose_ports_and_secret_redaction() {
        let raw = concat!(
            r#"{"ID":"a1b2c3d4e5f600001111","Names":"/api-server","Image":"ghcr.io/acme/api:latest","State":"running","Status":"Up 2 hours (healthy)","Ports":"0.0.0.0:8080->8080/tcp, 9090/tcp","Labels":"com.docker.compose.project=noyce-stack,other=1","Command":"node server.js --token supersecret123 API_KEY=sk_live_abc123456","CreatedAt":"2026-12-13 12:00:00 +0200 EET"}"#,
            "\n",
            "not valid json line\n",
            "\n",
            r#"{"ID":"f6e5d4c3b2a1","Names":"db","Image":"postgres:16","State":"exited","Status":"Exited (137) 5 minutes ago (unhealthy)","Ports":"","Labels":"","Command":""}"#,
        );
        let parsed = parse_docker_ps_json(raw).expect("docker ndjson");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].id, "a1b2c3d4e5f6");
        assert_eq!(parsed[0].name, "api-server");
        assert_eq!(parsed[0].state, "running");
        assert_eq!(parsed[0].health.as_deref(), Some("healthy"));
        assert_eq!(parsed[0].project.as_deref(), Some("noyce-stack"));
        assert_eq!(parsed[0].ports, vec!["0.0.0.0:8080->8080/tcp", "9090/tcp"]);
        // Command lines are never read, so their secrets cannot reach a console.
        let sent = serde_json::to_string(&parsed).expect("serialize");
        assert!(!sent.contains("supersecret123"), "{sent}");
        assert!(!sent.contains("sk_live_abc123456"), "{sent}");
        assert_eq!(
            parsed[0].created_at.as_deref(),
            Some("2026-12-13T10:00:00Z")
        );
        assert_eq!(parsed[0].trust, "exact");

        assert_eq!(parsed[1].state, "exited");
        assert_eq!(parsed[1].health.as_deref(), Some("unhealthy"));
        assert!(parsed[1].ports.is_empty());
    }

    #[test]
    fn parses_docker_array_and_rejects_completely_corrupt_input() {
        let array = r#"[{"Id":"1234567890abcdef","Names":["/web"],"Image":"nginx:alpine","State":"running","Status":"Up 3m (health: starting)","Ports":[{"PrivatePort":80,"PublicPort":3000,"Type":"tcp"}],"Labels":{"com.docker.compose.project":"frontend"}}]"#;
        let parsed = parse_docker_ps_json(array).expect("docker array");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "web");
        assert_eq!(parsed[0].health.as_deref(), Some("starting"));
        assert_eq!(parsed[0].project.as_deref(), Some("frontend"));
        assert_eq!(parsed[0].ports, vec!["0.0.0.0:3000->80/tcp"]);

        // Podman's docker-compatible command prints its own port objects and Unix creation time.
        let podman = r#"[{"Id":"5e6f7a8b9c0d1e2f","Names":["site_web_1"],"Image":"docker.io/library/node:22","State":"running","Status":"Up 2 minutes","Created":1797400800,"CreatedAt":"2 minutes ago","Ports":[{"host_ip":"","container_port":3000,"host_port":3000,"range":1,"protocol":"tcp"}],"Labels":{"com.docker.compose.project":"site","com.docker.compose.project.working_dir":"/Users/dev/code/site"}}]"#;
        let parsed = parse_docker_ps_json(podman).expect("podman array");
        assert_eq!(parsed[0].ports, ["0.0.0.0:3000->3000/tcp"]);
        assert_eq!(
            parsed[0].created_at.as_deref(),
            Some("2026-12-16T06:00:00Z")
        );
        assert_eq!(parsed[0].workdir.as_deref(), Some("/Users/dev/code/site"));

        assert!(parse_docker_ps_json("").expect("empty").is_empty());
        assert!(parse_docker_ps_json("garbage\nstill-bad").is_err());
    }

    fn fixture(name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/containers")
            .join(name);
        std::fs::read_to_string(path).expect("fixture")
    }

    /// Docker 29 `docker ps --no-trunc --format json` output, anonymized.
    #[test]
    fn parses_real_docker_ps_output() {
        let parsed = parse_docker_ps_json(&fixture("docker-29/ps.ndjson")).expect("docker 29");
        assert_eq!(parsed.len(), 7);
        let api = &parsed[0];
        assert_eq!(
            (api.id.as_str(), api.name.as_str()),
            ("b0e74ecf17b4", "shop-api-1")
        );
        assert_eq!(api.health.as_deref(), Some("healthy"));
        assert_eq!(api.project.as_deref(), Some("shop"));
        // The IPv6 twin of a published port is folded into its IPv4 line.
        assert_eq!(api.ports, ["0.0.0.0:8080->8080/tcp"]);
        assert_eq!(api.created_at.as_deref(), Some("2026-12-15T12:51:10Z"));
        assert_eq!(api.workdir.as_deref(), Some("/home/dev/code/shop"));
        assert!(!api.system);
        assert_eq!(parsed[1].health.as_deref(), Some("unhealthy"));
        assert_eq!(
            parsed[2].workdir.as_deref(),
            Some("/home/dev/code/notes/frontend")
        );
        assert_eq!(
            parsed[3].workdir.as_deref(),
            Some(r"C:\Users\dev\code\notes")
        );
        assert!(parsed[4].system, "Docker Desktop Kubernetes container");
        assert!(parsed[5].system, "kind node");
        assert_eq!(parsed[6].state, "paused");
        assert_eq!(parsed[6].ports, ["0.0.0.0:6379->6379/tcp"]);
        assert_eq!(parsed[6].workdir, None);
        let sent = serde_json::to_string(&parsed).expect("serialize");
        for private in [
            "sk_live_fixture_secret_123",
            "/home/dev/code",
            "\"workdir\"",
            "\"system\"",
        ] {
            assert!(!sent.contains(private), "{private} reached the console");
        }
    }

    #[test]
    fn only_running_project_containers_may_be_stopped() {
        let parsed = parse_docker_ps_json(&fixture("docker-29/ps.ndjson")).expect("docker 29");
        let projects = [
            r"\\wsl.localhost\Ubuntu\home\dev\code\shop".to_owned(),
            "/home/dev/code/notes".to_owned(),
            "/mnt/c/Users/Dev/Code/Notes/".to_owned(),
        ];
        let refusal = |i: usize| stop_refusal(&parsed[i], &projects);
        assert_eq!(refusal(0), None, "Compose project in a WSL project folder");
        assert_eq!(refusal(1), None);
        assert_eq!(refusal(2), None, "Supabase CLI run in a project subfolder");
        assert_eq!(
            refusal(3),
            None,
            "Dev Container on a Windows drive, project seen from WSL"
        );
        assert!(refusal(4).unwrap().contains("Kubernetes"));
        assert!(refusal(5).unwrap().contains("Kubernetes"));
        assert!(refusal(6).unwrap().contains("does not say"));
        // A distro's own engine names its distro: the same path in another distro is not the
        // project. This computer's engine (Docker Desktop) does not, so any distro matches.
        let in_distro = |engine: &str| {
            let mut container = parsed[0].clone();
            container.engine = engine.into();
            stop_refusal(&container, &projects[..1])
        };
        assert_eq!(in_distro("wsl:Ubuntu"), None);
        assert_eq!(in_distro("wsl:ubuntu"), None);
        assert!(
            in_distro("wsl:Debian")
                .unwrap()
                .contains("not one of your projects")
        );
        let mut on_drive = parsed[3].clone();
        on_drive.engine = "wsl:Debian".into();
        assert_eq!(
            stop_refusal(&on_drive, &projects),
            None,
            "a Windows drive is the same folder in every distro"
        );
        // A sibling folder that shares a prefix is not inside the project.
        assert!(stop_refusal(&parsed[0], &["/home/dev/code/sho".to_owned()]).is_some());
        assert!(
            stop_refusal(&parsed[0], &[])
                .unwrap()
                .contains("not one of your projects")
        );
        let mut exited = parsed[0].clone();
        exited.state = "exited".into();
        assert!(
            stop_refusal(&exited, &projects)
                .unwrap()
                .contains("not running")
        );
    }

    #[test]
    fn failures_are_said_in_plain_words_and_ages_are_never_guessed() {
        assert!(docker_failure_notice("Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?").contains("not running"));
        assert!(docker_failure_notice("error during connect: open //./pipe/docker_engine: The system cannot find the file specified.").contains("not running"));
        assert!(
            docker_failure_notice(
                "permission denied while trying to connect to the Docker daemon socket"
            )
            .contains("not allowed")
        );
        assert!(kubectl_failure_notice("The connection to the server localhost:8080 was refused - did you specify the right host or port?").contains("no cluster"));
        assert!(kubectl_failure_notice("Unable to connect to the server: dial tcp 127.0.0.1:41235: connect: connection refused").contains("did not answer"));
        // Windows kubectl with a stopped kind cluster: a log record, read as plain words.
        let windows = r#"E1219 21:41:28.620538 34604 memcache.go:265] "Unhandled Error" err="couldn't get current server API group list: Get \"https://127.0.0.1:4271/api?timeout=3s\": dial tcp 127.0.0.1:4271: connectex: No connection could be made because the target machine actively refused it.""#;
        assert!(kubectl_failure_notice(windows).contains("did not answer"));
        let odd =
            kubectl_failure_notice(r#"E1219 21:41:28.620538 memcache.go:265] "Unhandled Error""#);
        assert!(!odd.contains("memcache") && !odd.contains("E1219"), "{odd}");
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-18T02:00:00Z")
            .unwrap()
            .to_utc();
        assert_eq!(age_seconds(Some("2026-12-18T01:00:00Z"), now), Some(3600));
        assert_eq!(age_seconds(Some("2026-12-18T03:00:00Z"), now), None);
        assert_eq!(age_seconds(Some("2 minutes ago"), now), None);
        assert_eq!(age_seconds(None, now), None);
    }

    /// kubectl 1.31 `get pods -A -o json`, anonymized.
    #[test]
    fn parses_real_kubectl_output() {
        let pods = parse_kubectl_pods_json(&fixture("kubectl-1.31/pods.json")).expect("pods");
        assert_eq!(pods.len(), 5);
        assert_eq!(
            (pods[0].namespace.as_str(), pods[0].status_text.as_str()),
            ("shop", "Running")
        );
        assert_eq!((pods[0].ready_containers, pods[0].total_containers), (1, 1));
        assert_eq!(
            (pods[1].status_text.as_str(), pods[1].restarts),
            ("CrashLoopBackOff", 12)
        );
        assert_eq!(pods[2].phase, "Pending");
        assert_eq!(pods[2].started_at.as_deref(), Some("2026-12-18T01:30:00Z"));
        assert_eq!(pods[3].namespace, "kube-system");
        let sent = serde_json::to_string(&pods).expect("serialize");
        assert!(!sent.contains("fixture-password"));
    }

    #[test]
    fn parses_kubectl_pods_with_readiness_restarts_failure_reasons_and_no_env_leak() {
        let raw = r#"{
            "kind": "PodList",
            "items": [
                {
                    "metadata": {"name": "worker-1", "namespace": "prod", "creationTimestamp": "2026-12-13T09:00:00Z"},
                    "spec": {
                        "nodeName": "node-a",
                        "containers": [
                            {"name": "app", "env": [{"name": "SECRET_TOKEN", "value": "topsecret-never-leak"}]},
                            {"name": "sidecar"}
                        ]
                    },
                    "status": {
                        "phase": "Running",
                        "startTime": "2026-12-13T09:00:05Z",
                        "initContainerStatuses": [{"name": "init", "ready": true, "restartCount": 1}],
                        "containerStatuses": [
                            {"name": "app", "ready": true, "restartCount": 2, "state": {"running": {}}},
                            {"name": "sidecar", "ready": false, "restartCount": 4, "state": {"waiting": {"reason": "CrashLoopBackOff"}}}
                        ]
                    }
                },
                {
                    "metadata": {"name": "oom-pod", "namespace": "default"},
                    "spec": {"containers": [{"name": "job"}]},
                    "status": {
                        "phase": "Failed",
                        "containerStatuses": [
                            {"name": "job", "ready": false, "restartCount": 0, "state": {"terminated": {"exitCode": 137, "reason": "OOMKilled"}}}
                        ]
                    }
                }
            ]
        }"#;

        let pods = parse_kubectl_pods_json(raw).expect("pods");
        assert_eq!(pods.len(), 2);
        let serialized = serde_json::to_string(&pods).expect("serialize");
        assert!(!serialized.contains("topsecret-never-leak"));

        assert_eq!(pods[0].name, "worker-1");
        assert_eq!(pods[0].namespace, "prod");
        assert_eq!(pods[0].phase, "Running");
        assert_eq!(pods[0].ready_containers, 1);
        assert_eq!(pods[0].total_containers, 2);
        assert_eq!(pods[0].restarts, 7);
        assert_eq!(pods[0].status_text, "CrashLoopBackOff");
        assert_eq!(pods[0].node.as_deref(), Some("node-a"));
        assert_eq!(pods[0].started_at.as_deref(), Some("2026-12-13T09:00:05Z"));
        assert_eq!(pods[0].trust, "exact");

        assert_eq!(pods[1].status_text, "OOMKilled");
        assert_eq!(pods[1].phase, "Failed");
        assert_eq!(pods[1].ready_containers, 0);
        assert_eq!(pods[1].total_containers, 1);

        assert!(
            parse_kubectl_pods_json(r#"{"kind":"PodList","items":[]}"#)
                .expect("empty list")
                .is_empty()
        );
        assert!(parse_kubectl_pods_json("{bad").is_err());
    }
}
