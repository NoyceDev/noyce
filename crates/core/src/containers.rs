//! Pure read-only domain types and CLI JSON parsers for Docker and Kubernetes monitors.
//!
//! All values parsed from external `docker ps --format json` and `kubectl get pods -o json`
//! output pass through [`crate::redact::redact_summary`] where user-supplied text appears.
//! Environment variables, secrets, and raw container logs are never parsed or persisted.

use crate::redact::redact_summary;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Profile-scoped SQLite preference key for optional Kubernetes monitor settings.
pub const K8S_MONITOR_CONFIG_PREF_KEY: &str = "k8s_monitor_config";

/// Maximum containers kept in a single read-only Docker snapshot.
pub const MAX_CONTAINERS: usize = 256;

/// Maximum pods kept in a single read-only Kubernetes snapshot.
pub const MAX_PODS: usize = 256;

/// Profile-scoped read-only Kubernetes inspection configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct K8sMonitorConfig {
    /// Optional explicit path to a profile-specific `kubeconfig` file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kubeconfig: Option<String>,
    /// Optional explicit `kubectl` context name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Optional Kubernetes namespace (defaults to all namespaces when unset).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
}

impl K8sMonitorConfig {
    /// Returns a copy with empty or whitespace-only optional fields normalized to `None`.
    #[must_use]
    pub fn normalized(&self) -> Self {
        let clean = |opt: &Option<String>| {
            opt.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        Self {
            kubeconfig: clean(&self.kubeconfig),
            context: clean(&self.context),
            namespace: clean(&self.namespace),
        }
    }

    /// Validates configuration fields against flag injection, control bytes, and invalid spaces.
    ///
    /// # Errors
    /// Returns an explanation when `kubeconfig`, `context`, or `namespace` contains unsafe characters
    /// or starts with `'-'`.
    pub fn validate(&self) -> Result<(), String> {
        let normalized = self.normalized();
        if let Some(path) = &normalized.kubeconfig {
            validate_no_flag_or_control("kubeconfig", path, false)?;
        }
        if let Some(ctx) = &normalized.context {
            validate_no_flag_or_control("context", ctx, true)?;
        }
        if let Some(ns) = &normalized.namespace {
            validate_no_flag_or_control("namespace", ns, true)?;
        }
        Ok(())
    }
}

fn validate_no_flag_or_control(
    field: &str,
    value: &str,
    reject_whitespace: bool,
) -> Result<(), String> {
    if value.starts_with('-') {
        return Err(format!(
            "Invalid Kubernetes {field}: cannot start with '-'."
        ));
    }
    if value.chars().any(char::is_control) {
        return Err(format!(
            "Invalid Kubernetes {field}: control characters are not allowed."
        ));
    }
    if reject_whitespace && value.chars().any(char::is_whitespace) {
        return Err(format!(
            "Invalid Kubernetes {field}: whitespace is not allowed."
        ));
    }
    Ok(())
}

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
    /// Redacted container command line when reported (`None` if empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Docker creation timestamp when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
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
    /// Declared trust level (`"exact"` from Kubernetes API/CLI output).
    pub trust: &'static str,
}

/// Read-only snapshot of Kubernetes pods for a resolved profile context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct K8sSnapshot {
    /// Whether `kubectl` responded cleanly during this inspection.
    pub available: bool,
    /// Explicit context queried, if configured.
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

fn extract_compose_project(labels: Option<&Value>) -> Option<String> {
    let value = labels?;
    match value {
        Value::Object(map) => non_empty_redacted(
            map.get("com.docker.compose.project")
                .and_then(Value::as_str),
        ),
        Value::String(raw) => {
            for pair in raw.split(',') {
                if let Some((k, v)) = pair.split_once('=')
                    && k.trim() == "com.docker.compose.project"
                {
                    return non_empty_redacted(Some(v));
                }
            }
            None
        }
        _ => None,
    }
}

fn parse_docker_ports(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(raw)) => raw
            .split(',')
            .filter_map(|p| non_empty_redacted(Some(p)))
            .take(32)
            .collect(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| {
                if let Some(s) = item.as_str() {
                    return non_empty_redacted(Some(s));
                }
                let private = item.get("PrivatePort").and_then(Value::as_u64)?;
                let kind = item.get("Type").and_then(Value::as_str).unwrap_or("tcp");
                if let Some(public) = item.get("PublicPort").and_then(Value::as_u64) {
                    let ip = item.get("IP").and_then(Value::as_str).unwrap_or("0.0.0.0");
                    non_empty_redacted(Some(&format!("{ip}:{public}->{private}/{kind}")))
                } else {
                    non_empty_redacted(Some(&format!("{private}/{kind}")))
                }
            })
            .take(32)
            .collect(),
        _ => Vec::new(),
    }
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
    let health = extract_docker_health(obj.get("Health").and_then(Value::as_str), &status);
    let ports = parse_docker_ports(obj.get("Ports"));
    let project = extract_compose_project(obj.get("Labels"));
    let command = non_empty_redacted(obj.get("Command").and_then(Value::as_str));
    let created_at = obj
        .get("CreatedAt")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    Some(DockerContainer {
        id,
        name,
        image,
        state,
        status,
        health,
        ports,
        project,
        command,
        created_at,
        trust: "exact",
    })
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
        trust: "exact",
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn k8s_config_normalizes_and_rejects_flag_injection_or_control_chars() {
        let blank = K8sMonitorConfig {
            kubeconfig: Some("   ".into()),
            context: Some(String::new()),
            namespace: Some("  dev ".into()),
        };
        assert_eq!(
            blank.normalized(),
            K8sMonitorConfig {
                kubeconfig: None,
                context: None,
                namespace: Some("dev".into()),
            }
        );
        assert!(blank.validate().is_ok());

        for bad in [
            K8sMonitorConfig {
                kubeconfig: Some("--kubeconfig=/etc/shadow".into()),
                ..Default::default()
            },
            K8sMonitorConfig {
                context: Some("-ctx".into()),
                ..Default::default()
            },
            K8sMonitorConfig {
                context: Some("bad ctx".into()),
                ..Default::default()
            },
            K8sMonitorConfig {
                namespace: Some("--all-namespaces".into()),
                ..Default::default()
            },
            K8sMonitorConfig {
                namespace: Some("bad ns".into()),
                ..Default::default()
            },
            K8sMonitorConfig {
                kubeconfig: Some("ok\nline".into()),
                ..Default::default()
            },
        ] {
            assert!(
                bad.validate().is_err(),
                "expected validation error for {bad:?}"
            );
        }
    }

    #[test]
    fn parses_docker_ndjson_with_health_compose_ports_and_secret_redaction() {
        let raw = concat!(
            r#"{"ID":"a1b2c3d4e5f600001111","Names":"/api-server","Image":"ghcr.io/acme/api:latest","State":"running","Status":"Up 2 hours (healthy)","Ports":"0.0.0.0:8080->8080/tcp, 9090/tcp","Labels":"com.docker.compose.project=noyce-stack,other=1","Command":"node server.js --token supersecret123 API_KEY=sk_live_abc123456","CreatedAt":"2026-12-13 10:00:00 +0000 UTC"}"#,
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
        let cmd = parsed[0].command.as_deref().expect("redacted command");
        assert!(!cmd.contains("supersecret123"), "{cmd}");
        assert!(!cmd.contains("sk_live_abc123456"), "{cmd}");
        assert!(cmd.contains("<REDACTED>"), "{cmd}");
        assert_eq!(parsed[0].trust, "exact");

        assert_eq!(parsed[1].state, "exited");
        assert_eq!(parsed[1].health.as_deref(), Some("unhealthy"));
        assert_eq!(parsed[1].command, None);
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

        assert!(parse_docker_ps_json("").expect("empty").is_empty());
        assert!(parse_docker_ps_json("garbage\nstill-bad").is_err());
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
