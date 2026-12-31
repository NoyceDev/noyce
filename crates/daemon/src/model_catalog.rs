//! Bounded, on-demand model metadata from official CLI accounts. No inference requests.

use serde::Serialize;
use serde_json::Value;
#[cfg(windows)]
#[allow(unused_imports)]
use std::os::windows::process::CommandExt as _;
use std::process::Stdio;
use std::sync::{LazyLock, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

const LIMIT: u64 = 2 * 1024 * 1024;
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(20);
const CACHE_TTL: Duration = Duration::from_secs(300);

struct CachedCatalog {
    providers: Vec<ProviderCatalog>,
    refreshed_at: Instant,
}

/// Catalogs by host: `""` for this computer, the distro name for a WSL distro.
static CACHE: LazyLock<StdMutex<std::collections::HashMap<String, CachedCatalog>>> =
    LazyLock::new(|| StdMutex::new(std::collections::HashMap::new()));
static DISCOVER_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// One selectable model with its explicit host CLI.
#[derive(Clone, Debug, Serialize)]
pub struct ModelChoice {
    /// Official CLI used to run the model.
    pub agent: String,
    /// Exact model ID or native alias reported by that CLI.
    pub model: String,
    /// Native display label.
    pub display_name: String,
    /// Effort supported by the model, when reported by the CLI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<crate::api::ReasoningEffort>,
    /// Native catalog source, not a pricing registry or entitlement guarantee.
    pub availability_source: String,
    /// Full model IDs this choice stands for, such as `claude-opus-5-5` for the alias `opus`.
    /// A chat records the full ID, so it finds its entry (and its effort levels) through these.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
}

/// Account/catalog state, including unavailable providers so omissions are explained.
#[derive(Clone, Debug, Serialize)]
pub struct ProviderCatalog {
    /// Official CLI identity.
    pub agent: String,
    /// Human-readable provider/CLI name.
    pub name: String,
    /// authenticated, configured, signed_out, unavailable, or unknown.
    pub status: String,
    /// Explanation of the native account observation or missing catalog.
    pub message: String,
    /// Choices reported for this CLI account.
    pub models: Vec<ModelChoice>,
    /// Whether the CLI is installed (and starts) where the chat runs; `None` when Noyce could
    /// not check (a WSL distro that did not answer).
    pub installed: Option<bool>,
    /// Whether a chat can start: installed and not known to be signed out; `None` when unknown.
    pub can_start: Option<bool>,
    /// The official install command for that place.
    pub install_command: String,
}

impl ProviderCatalog {
    fn new(agent: &str, name: &str) -> Self {
        Self {
            agent: agent.into(),
            name: name.into(),
            status: "unavailable".into(),
            message: String::new(),
            models: Vec::new(),
            installed: None,
            can_start: None,
            install_command: String::new(),
        }
    }
}

pub(crate) fn valid_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 128
        && !model.starts_with('-')
        && model
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:/[]".contains(&byte))
}

/// Normalizes an optional model selection: empty or `@default` uses the agent's own default;
/// invalid model strings are rejected before launch.
pub(crate) fn parse_optional_model(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(trimmed) = raw
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "@default")
    else {
        return Ok(None);
    };
    if valid_model(trimmed) {
        Ok(Some(trimmed.to_owned()))
    } else {
        Err("Choose a valid model ID, or leave it on Default.".into())
    }
}

/// History may name a model by its native display label. Only its own provider's exact,
/// unambiguous catalog match can turn that label into a CLI argument; never guess a slug.
fn launch_model_in(
    providers: &[ProviderCatalog],
    agent: &str,
    raw: Option<&str>,
) -> Result<Option<String>, String> {
    let Some(model) = raw
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "@default")
    else {
        return Ok(None);
    };
    if model.len() > 128 || model.starts_with('-') || model.chars().any(char::is_control) {
        return Err("Choose a valid model from the model menu, then try again.".into());
    }
    let provider = noyce_core::agent_cli::find(agent).map_or(agent, |cli| cli.provider);
    let entries: Vec<_> = providers
        .iter()
        .filter(|p| p.agent == provider)
        .flat_map(|p| &p.models)
        .collect();
    // Preserve explicit version IDs and native aliases, even if another entry uses one as a label.
    if entries
        .iter()
        .any(|entry| entry.model == model || entry.aliases.iter().any(|a| a == model))
    {
        return parse_optional_model(Some(model));
    }
    let mut labels = entries.iter().filter(|entry| entry.display_name == model);
    if let Some(entry) = labels.next() {
        if labels.any(|other| other.model != entry.model) {
            return Err(
                "More than one model has that name on this machine. Choose the model again.".into(),
            );
        }
        return parse_optional_model(Some(&entry.model));
    }
    // A safe custom ID need not be in a cached catalog. A missing human label cannot be used
    // as an ID or silently replaced with a different model.
    parse_optional_model(Some(model)).map_err(|_| {
        "This model name could not be resolved on the agent's machine. Refresh the model menu, choose a model, then try again.".into()
    })
}

/// Resolves the model where its agent runs, including a WSL workspace or an SSH request scope.
pub(crate) async fn launch_model(
    agent: &str,
    raw: Option<&str>,
    repo: &str,
) -> Result<Option<String>, String> {
    let host = match crate::ssh_host::scoped() {
        Some(runner) => Host::Ssh(runner.target),
        None if repo.starts_with("ssh://") => {
            return Err(
                "The agent's SSH machine is not available. Reconnect it, then try again.".into(),
            );
        }
        None => Host::parse(Some(&noyce_core::wsl::origin_of(repo))),
    };
    launch_model_on(&host, agent, raw).await
}

/// An SSH launch has an explicit target before a chat (and its request scope) exists.
pub(crate) async fn ssh_launch_model(
    target: &crate::ssh::SshTarget,
    agent: &str,
    raw: Option<&str>,
) -> Result<Option<String>, String> {
    launch_model_on(&Host::Ssh(target.clone()), agent, raw).await
}

/// [`discover_on`] made here and not in the caller. Many commands resolve a model, and each would
/// otherwise keep room for the whole discovery on the stack.
#[inline(never)]
fn discover_on_heap(host: &Host) -> futures_util::future::BoxFuture<'_, Vec<ProviderCatalog>> {
    Box::pin(discover_on(host))
}

async fn launch_model_on(
    host: &Host,
    agent: &str,
    raw: Option<&str>,
) -> Result<Option<String>, String> {
    // Default needs no model metadata or connection at all.
    if raw.is_none_or(|m| m.trim().is_empty() || m.trim() == "@default") {
        return Ok(None);
    }
    // Reject option-like/control input before starting any discovery.
    if raw.is_some_and(|m| {
        m.len() > 128 || m.trim().starts_with('-') || m.chars().any(char::is_control)
    }) {
        return Err("Choose a valid model from the model menu, then try again.".into());
    }
    if let Some(providers) = cached_if_fresh(&host.key()) {
        return launch_model_in(&providers, agent, raw);
    }
    // An explicit ID does not require a catalog connection. Display labels that cannot be
    // CLI arguments need discovery; cached labels (including ID-shaped ones) are resolved above.
    if raw.is_some_and(|m| valid_model(m.trim())) {
        return parse_optional_model(raw);
    }
    let providers = discover_on_heap(host).await;
    launch_model_in(&providers, agent, raw)
}

fn choices(agent: &str, source: &str, models: &Value) -> Vec<ModelChoice> {
    let mut seen = std::collections::HashSet::new();
    models
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let id = row
                .get("value")
                .or_else(|| row.get("modelId"))
                .or_else(|| row.get("id"))?
                .as_str()?;
            if !valid_model(id) || !seen.insert(id) {
                return None;
            }
            let label = row
                .get("displayName")
                .or_else(|| row.get("name"))
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(id);
            Some(ModelChoice {
                agent: agent.into(),
                model: if id == "default" {
                    "@default".into()
                } else {
                    id.into()
                },
                display_name: noyce_core::redact::redact_chat_content(label)
                    .chars()
                    .take(256)
                    .collect(),
                reasoning_effort: claude_effort(agent, row),
                availability_source: source.into(),
                aliases: if agent == "claude" {
                    claude_full_id(id, label).into_iter().collect()
                } else {
                    Vec::new()
                },
            })
        })
        .collect()
}

/// The full model ID behind a Claude Code alias, from its display name: `opus` shown as
/// "Opus 5.5" is `claude-opus-5-5`. `None` for an entry that is already a full ID, or whose name
/// is not a family and a version ("Default (recommended)").
fn claude_full_id(id: &str, display_name: &str) -> Option<String> {
    if id.starts_with("claude-") {
        return None;
    }
    let (family, version) = display_name.trim().split_once(' ')?;
    let parts: Vec<&str> = version.split('.').collect();
    let valid = !family.is_empty()
        && family.chars().all(|c| c.is_ascii_alphabetic())
        && parts.len() <= 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    valid.then(|| format!("claude-{}-{}", family.to_ascii_lowercase(), parts.join("-")))
}

fn claude_effort(agent: &str, row: &Value) -> Option<crate::api::ReasoningEffort> {
    if agent != "claude" || row.get("supportsEffort").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let mut levels = Vec::new();
    for level in row.get("supportedEffortLevels")?.as_array()? {
        let Some(level) = level.as_str() else {
            continue;
        };
        if matches!(level, "low" | "medium" | "high" | "xhigh" | "max")
            && !levels.iter().any(|seen| seen == level)
        {
            levels.push(level.to_owned());
        }
    }
    (!levels.is_empty()).then_some(crate::api::ReasoningEffort {
        levels,
        default: None,
    })
}

/// Effort levels `providers` report for this agent's model (or a full ID one of its aliases
/// stands for), or `None` when the catalog does not list the model or says nothing of its effort.
pub(crate) fn effort_levels_in(
    providers: &[ProviderCatalog],
    agent: &str,
    model: &str,
) -> Option<Vec<String>> {
    let agent = if agent == "claude-code" {
        "claude"
    } else {
        agent
    };
    providers
        .iter()
        .find(|provider| provider.agent == agent)?
        .models
        .iter()
        .find(|entry| entry.model == model || entry.aliases.iter().any(|alias| alias == model))
        .and_then(|entry| entry.reasoning_effort.as_ref())
        .map(|choices| choices.levels.clone())
}

/// Where a catalog's CLIs run: this computer, a WSL distro, or a saved SSH machine.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Host {
    Local,
    Wsl(String),
    Ssh(crate::ssh::SshTarget),
}

// The template is spelled out: on a Mac `mktemp -d` alone does not look at TMPDIR.
fn ssh_metadata_script() -> String {
    format!(
        "{}\np=$(noyce_find \"$1\") || exit 127\nshift\nPATH=\"${{p%/*}}:$PATH\"; export PATH\nd=$(mktemp -d \"${{TMPDIR:-/tmp}}/noyce.XXXXXX\") || exit 1\ntrap 'rm -rf -- \"$d\"' EXIT\ncd \"$d\" || exit 1\n\"$p\" \"$@\"",
        noyce_core::agent_cli::unix_find_function(),
    )
}

impl Host {
    /// `wsl:<distro>` selects a distro; anything else is this computer.
    fn parse(origin: Option<&str>) -> Self {
        match origin.and_then(|o| o.strip_prefix("wsl:")).map(str::trim) {
            Some(distro) if !distro.is_empty() => Self::Wsl(distro.to_owned()),
            _ => Self::Local,
        }
    }

    fn key(&self) -> String {
        match self {
            Self::Local => String::new(),
            Self::Wsl(distro) => distro.clone(),
            Self::Ssh(target) => format!(
                "ssh:{}:{}",
                crate::ssh::destination(target),
                target.port.unwrap_or(22)
            ),
        }
    }

    /// The CLI started with `args`: directly here, or through `wsl.exe` in the distro by the
    /// path the shared scan found (as a WSL chat launch does), looked up off the async workers.
    async fn command(
        &self,
        agent: &str,
        args: &[&str],
        cwd: &std::path::Path,
    ) -> Option<tokio::process::Command> {
        match self {
            Self::Local => {
                let mut command = tokio::process::Command::from(
                    noyce_platform::executables::background_agent_command(agent),
                );
                command.args(args).current_dir(cwd);
                Some(command)
            }
            Self::Wsl(distro) => {
                let inner = noyce_pty::LaunchCommand {
                    executable: agent.to_owned(),
                    arguments: args.iter().map(|a| (*a).to_owned()).collect(),
                };
                let distro = distro.clone();
                let wrapped =
                    tokio::task::spawn_blocking(move || noyce_pty::wsl::wrap(&distro, "/", &inner))
                        .await
                        .ok()?
                        .ok()?;
                let mut command = tokio::process::Command::new(wrapped.executable);
                command.args(wrapped.arguments);
                #[cfg(windows)]
                command.creation_flags(0x0800_0000);
                Some(command)
            }
            Self::Ssh(target) => {
                let program = crate::ssh::ssh_program()?;
                // Metadata runs away from the project, without a PTY, prompts or host-key changes.
                let mut words = vec![agent];
                words.extend_from_slice(args);
                let remote = crate::ssh_remote::remote_sh(&ssh_metadata_script(), &words);
                let mut command = tokio::process::Command::new(program);
                command.args(crate::ssh::build_ssh_args(target)).arg(remote);
                #[cfg(windows)]
                command.creation_flags(0x0800_0000);
                Some(command)
            }
        }
    }

    /// Whether the CLI is installed (and, here, starts) where it would run; `None` when a
    /// distro could not be checked. A stopped distro is not started for a model list.
    async fn has(&self, executable: &'static str) -> Option<bool> {
        match self {
            Self::Local => crate::onboarding::probe_cli(executable, None, true)
                .await
                .map(|status| status.detected),
            Self::Wsl(distro) => {
                let distro = distro.clone();
                tokio::task::spawn_blocking(move || {
                    noyce_platform::wsl::agent_clis(&distro, false)
                        .map(|scan| scan.get(executable).is_some())
                })
                .await
                .ok()
                .flatten()
            }
            Self::Ssh(_) => {
                let script = format!(
                    "{}\nnoyce_find \"$1\" >/dev/null",
                    noyce_core::agent_cli::unix_find_function()
                );
                tokio::time::timeout(
                    DISCOVERY_TIMEOUT,
                    command_output(
                        self,
                        "sh",
                        &["-c", &script, "sh", executable],
                        std::path::Path::new("."),
                    ),
                )
                .await
                .ok()
                .flatten()
                .map(|(ok, _)| ok)
            }
        }
    }

    /// The OS family install commands are given for.
    fn os(&self) -> noyce_core::agent_cli::TargetOs {
        match self {
            Self::Local => noyce_platform::executables::current_os(),
            Self::Wsl(_) => noyce_core::agent_cli::TargetOs::Linux,
            Self::Ssh(_) => noyce_core::agent_cli::TargetOs::Linux,
        }
    }

    /// Where the CLI runs, in words.
    fn place(&self) -> String {
        match self {
            Self::Local => "on this computer".into(),
            Self::Wsl(distro) => format!("in {distro}"),
            Self::Ssh(target) => format!("on {}", crate::ssh::label(target)),
        }
    }
}

async fn command_output(
    host: &Host,
    agent: &str,
    args: &[&str],
    cwd: &std::path::Path,
) -> Option<(bool, Vec<u8>)> {
    let (success, bytes, _) = command_said(host, agent, args, cwd).await?;
    Some((success, bytes))
}

/// [`command_output`], with the start of what a command that failed said on its error output.
async fn command_said(
    host: &Host,
    agent: &str,
    args: &[&str],
    cwd: &std::path::Path,
) -> Option<(bool, Vec<u8>, String)> {
    const SAID: u64 = 16 * 1024;
    let mut command = host.command(agent, args, cwd).await?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().ok()?;
    let mut stderr = child.stderr.take()?;
    let (tell, told) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let mut said = Vec::new();
        let _ = (&mut stderr).take(SAID).read_to_end(&mut said).await;
        let _ = tell.send(said);
        // Read on, so a command that says more is not held up.
        let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
    });
    let mut bytes = Vec::new();
    child
        .stdout
        .take()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    if bytes.len() > LIMIT as usize {
        return None;
    }
    let success = child.wait().await.ok()?.success();
    // Something the command started may keep its error output open, so this does not wait for long.
    let said = if success {
        Vec::new()
    } else {
        tokio::time::timeout(Duration::from_secs(1), told)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default()
    };
    Some((success, bytes, String::from_utf8_lossy(&said).into_owned()))
}

/// What to say when Antigravity lists no models: that it asks for a sign-in, if it does.
fn agy_unlisted(said: &str, place: &str) -> Option<String> {
    said.to_ascii_lowercase().contains("sign in").then(|| {
        format!("Antigravity says it is not signed in {place}. Run agy in a terminal there and sign in, then refresh.")
    })
}

/// Shown when Antigravity lists no models from inside WSL, where that is not proof of a sign-out.
const AGY_WSL_UNLISTED: &str = "Antigravity did not list its models from WSL. This does not mean you are signed out: the Windows Antigravity CLI started from WSL often cannot read its sign-in. Antigravity checks your access when a chat starts.";

/// True for a Linux build running inside Windows Subsystem for Linux.
fn inside_wsl() -> bool {
    cfg!(target_os = "linux")
        && (std::env::var_os("WSL_DISTRO_NAME").is_some()
            || std::path::Path::new("/proc/sys/fs/binfmt_misc/WSLInterop").exists())
}

fn antigravity_models(bytes: &[u8]) -> Vec<ModelChoice> {
    let listing: Vec<Value> = String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|line| {
            let (id, label) = line.split_once('\t')?;
            Some(serde_json::json!({"id":id.trim(),"displayName":label.trim()}))
        })
        .collect();
    choices(
        "antigravity",
        "antigravity_cli_models",
        &Value::Array(listing),
    )
}

async fn claude_models(host: &Host, cwd: &std::path::Path) -> Option<Vec<ModelChoice>> {
    let mut command = host
        .command(
            "claude",
            &[
                "--print",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
                "--no-session-persistence",
                "--settings",
                r#"{"disableAllHooks":true}"#,
                "--strict-mcp-config",
                "--mcp-config",
                r#"{"mcpServers":{}}"#,
                "--tools",
                "",
            ],
            cwd,
        )
        .await?;
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn().ok()?;
    let mut input = child.stdin.take()?;
    input.write_all(b"{\"type\":\"control_request\",\"request_id\":\"noyce-models\",\"request\":{\"subtype\":\"initialize\",\"hooks\":{},\"agents\":{},\"skills\":[]}}\n").await.ok()?;
    let mut output = BufReader::new(child.stdout.take()?.take(LIMIT));
    let mut line = String::new();
    while output.read_line(&mut line).await.ok()? > 0 {
        if let Ok(value) = serde_json::from_str::<Value>(&line) {
            let response = &value["response"];
            if value["type"] == "control_response" && response["request_id"] == "noyce-models" {
                if response["subtype"] != "success" || !response["response"]["models"].is_array() {
                    return None;
                }
                let models = choices(
                    "claude",
                    "claude_cli_initialize",
                    &response["response"]["models"],
                );
                drop(input);
                let _ = child.start_kill();
                let _ = child.wait().await;
                return Some(models);
            }
        }
        line.clear();
    }
    None
}

async fn discover_provider(host: &Host, agent: &str, name: &str) -> ProviderCatalog {
    let mut result = ProviderCatalog::new(agent, name);
    let Some(cli) = noyce_core::agent_cli::find(agent) else {
        return result;
    };
    result.install_command = cli.install_command(host.os()).to_owned();
    result.installed = host.has(cli.binary).await;
    match result.installed {
        Some(false) => {
            result.can_start = Some(false);
            result.message = format!(
                "{name} is not installed {}. Install it with `{}`, then refresh.",
                host.place(),
                result.install_command
            );
            return result;
        }
        None => {
            result.message = format!(
                "Noyce could not check {} {}. Start it, then refresh.",
                cli.binary,
                host.place()
            );
            return result;
        }
        Some(true) => {}
    }
    result.status = "unknown".into();
    result.message = "This CLI version did not expose a usable account/model catalog. Open the CLI to sign in or update it, then refresh.".into();
    let Ok(cwd) = tempfile::tempdir() else {
        return result;
    };
    let discovery = async {
        match agent {
            "codex" => {
                let (signed_in, _) =
                    command_output(host, "codex", &["login", "status"], cwd.path()).await?;
                if !signed_in {
                    result.can_start = Some(false);
                    result.message = format!(
                        "Codex sign-in could not be confirmed. Check codex login status {}, then sign in with codex login if needed.",
                        host.place()
                    );
                    return Some(());
                }
                result.status = "authenticated".into();
                let models = if matches!(host, Host::Ssh(_)) {
                    let (true, bytes) = command_output(
                        host,
                        "sh",
                        &[
                            "-c",
                            "cat \"${CODEX_HOME:-$HOME/.codex}/models_cache.json\"",
                        ],
                        cwd.path(),
                    )
                    .await?
                    else {
                        return None;
                    };
                    crate::api::codex_models_from_cache(&bytes, chrono::Utc::now())
                } else {
                    let host_for_cache = host.clone();
                    tokio::task::spawn_blocking(move || match host_for_cache {
                        Host::Local => crate::api::available_models(),
                        Host::Wsl(distro) => crate::api::wsl_codex_models(&distro),
                        Host::Ssh(_) => Vec::new(),
                    })
                    .await
                    .ok()?
                };
                result.models = models
                    .into_iter()
                    .map(|model| ModelChoice {
                        agent: model.agent,
                        model: model.model,
                        display_name: model.display_name,
                        reasoning_effort: model.reasoning_effort,
                        availability_source: model.availability_source,
                        aliases: Vec::new(),
                    })
                    .collect();
                result.message=if result.models.is_empty() { "Signed in. Open Codex to refresh its model catalog, then try Refresh." } else { "Signed in to Codex. Models come from its fresh visible CLI catalog; access is checked by Codex when used." }.into();
            }
            "claude" => {
                let (success, bytes) =
                    command_output(host, "claude", &["auth", "status"], cwd.path()).await?;
                let auth: Value = serde_json::from_slice(&bytes).ok()?;
                if auth.get("loggedIn").and_then(Value::as_bool) == Some(false) {
                    result.status = "signed_out".into();
                    result.message = format!("Sign in {} with claude auth login.", host.place());
                    return Some(());
                }
                if !success || auth.get("loggedIn").and_then(Value::as_bool) != Some(true) {
                    return None;
                }
                result.models = claude_models(host, cwd.path()).await?;
                result.status = "authenticated".into();
                result.message="Signed in to Claude Code. Models and aliases come from its native model selector.".into();
            }
            "opencode" => {
                result.message = "OpenCode uses the model set in its own settings. Noyce cannot check its sign-in; if it asks you to connect a provider, run opencode auth login.".into();
            }
            _ => {
                let mut listed = command_said(host, "agy", &["models"], cwd.path()).await;
                // The Windows Antigravity CLI started from WSL finds its sign-in only from a
                // Windows folder, and otherwise says to sign in even when it is signed in.
                let wsl = !matches!(host, Host::Ssh(_)) && inside_wsl();
                if wsl && !listed.as_ref().is_some_and(|(ok, ..)| *ok) {
                    let windows = std::path::Path::new("/mnt/c");
                    if windows.is_dir() {
                        listed = command_said(host, "agy", &["models"], windows).await;
                    }
                }
                let bytes = match listed {
                    Some((true, bytes, _)) => bytes,
                    _ if wsl => {
                        result.message = AGY_WSL_UNLISTED.into();
                        return None;
                    }
                    other => {
                        let said = other.map(|(_, _, said)| said).unwrap_or_default();
                        if let Some(message) = agy_unlisted(&said, &host.place()) {
                            result.message = message;
                        }
                        return None;
                    }
                };
                result.models = antigravity_models(&bytes);
                if result.models.is_empty() {
                    return None;
                }
                result.status = "configured".into();
                result.message="Models reported by Antigravity CLI. Current access is checked by Antigravity when used.".into();
            }
        }
        Some(())
    };
    let _ = tokio::time::timeout(DISCOVERY_TIMEOUT, discovery).await;
    match result.status.as_str() {
        "authenticated" | "configured" => result.can_start = Some(true),
        "signed_out" => result.can_start = Some(false),
        _ => {}
    }
    if matches!(result.status.as_str(), "authenticated" | "configured")
        && !result.models.iter().any(|model| model.model == "@default")
    {
        result.models.insert(
            0,
            ModelChoice {
                agent: agent.into(),
                model: "@default".into(),
                display_name: "Use CLI default".into(),
                reasoning_effort: None,
                availability_source: "native_cli_default".into(),
                aliases: Vec::new(),
            },
        );
    }
    result
}

/// Preserves previously discovered models when a refresh fails transiently (`unknown`), while
/// still reflecting explicit sign-out or uninstall states.
fn merge_provider_catalog(
    previous: Option<ProviderCatalog>,
    next: ProviderCatalog,
) -> ProviderCatalog {
    match previous {
        Some(prev)
            if !prev.models.is_empty() && next.models.is_empty() && next.status == "unknown" =>
        {
            prev
        }
        _ => next,
    }
}

async fn discover_uncached(host: &Host) -> Vec<ProviderCatalog> {
    let (codex, claude, antigravity, opencode) = tokio::join!(
        discover_provider(host, "codex", "OpenAI Codex"),
        discover_provider(host, "claude", "Claude Code"),
        discover_provider(host, "antigravity", "Antigravity"),
        discover_provider(host, "opencode", "OpenCode")
    );
    vec![codex, claude, antigravity, opencode]
}

fn cached_if_fresh(key: &str) -> Option<Vec<ProviderCatalog>> {
    let guard = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    guard
        .get(key)
        .filter(|entry| entry.refreshed_at.elapsed() < CACHE_TTL)
        .map(|entry| entry.providers.clone())
}

/// Discovers this computer's CLI providers. See [`discover_for`].
pub async fn discover() -> Vec<ProviderCatalog> {
    discover_for(None).await
}

/// Discovers the supported CLI providers where a chat runs (`wsl:<distro>` for a WSL distro,
/// whose CLIs and sign-ins are separate from Windows), concurrently, without prompts or
/// credential-file reads, caching per host and coalescing concurrent refreshes.
pub async fn discover_for(origin: Option<&str>) -> Vec<ProviderCatalog> {
    let host = Host::parse(origin);
    discover_on(&host).await
}

async fn discover_on(host: &Host) -> Vec<ProviderCatalog> {
    let key = host.key();
    if let Some(cached) = cached_if_fresh(&key) {
        return cached;
    }
    let _singleflight = DISCOVER_LOCK.lock().await;
    if let Some(cached) = cached_if_fresh(&key) {
        return cached;
    }
    let fresh = discover_uncached(host).await;
    let mut guard = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let previous = guard
        .remove(&key)
        .map(|entry| entry.providers)
        .unwrap_or_default();
    let merged: Vec<ProviderCatalog> = fresh
        .into_iter()
        .map(|next| {
            let prev = previous
                .iter()
                .find(|item| item.agent == next.agent)
                .cloned();
            merge_provider_catalog(prev, next)
        })
        .collect();
    guard.insert(
        key,
        CachedCatalog {
            providers: merged.clone(),
            refreshed_at: Instant::now(),
        },
    );
    merged
}

/// Whether any agent can be started where a chat runs (`origin` as for [`discover_for`]): one of
/// `providers` (every one, before a profile filters them) installed there, a terminal agent CLI
/// there, or on this computer an agent from a plugin that is on. `Some(false)` only when every
/// check answered; `None` when one could not (a distro that did not answer), so the console
/// never says "no agent" on a guess.
pub async fn agent_found(origin: Option<&str>, providers: &[ProviderCatalog]) -> Option<bool> {
    let installed: Vec<Option<bool>> = providers.iter().map(|p| p.installed).collect();
    if installed.contains(&Some(true)) {
        return Some(true);
    }
    let host = Host::parse(origin);
    let terminal = tokio::task::spawn_blocking(move || match host {
        Host::Wsl(distro) => noyce_platform::wsl::agent_clis(&distro, false).map(|scan| {
            noyce_pty::discover_generic_clis_in(&scan)
                .iter()
                .any(|cli| cli.installed)
        }),
        Host::Local => Some(
            noyce_pty::discover_generic_clis()
                .iter()
                .any(|cli| cli.installed)
                || crate::plugins::any_agent_installed(),
        ),
        Host::Ssh(_) => None,
    })
    .await
    .ok()
    .flatten();
    found(&installed, terminal)
}

/// The answer of [`agent_found`] from what each check said.
fn found(installed: &[Option<bool>], terminal: Option<bool>) -> Option<bool> {
    if installed.contains(&Some(true)) || terminal == Some(true) {
        return Some(true);
    }
    (terminal.is_some() && !installed.contains(&None)).then_some(false)
}

/// Drops the cached catalog (and, for a distro, the cached agent scan) of `origin`, so the next
/// read looks again: the picker's Refresh after installing an agent.
pub fn forget(origin: Option<&str>) {
    let host = Host::parse(origin);
    if let Host::Wsl(distro) = &host {
        noyce_platform::wsl::forget_agent_clis(distro);
    }
    CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&host.key());
}

/// Warms the model catalog cache in the background at daemon startup so the first UI request
/// does not wait on CLI subprocesses.
pub fn warm() {
    tokio::spawn(async {
        let _ = discover().await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn ssh_metadata_uses_an_isolated_folder_and_passes_arguments_without_executing_them() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().expect("root");
        let root_dir = root.path().canonicalize().expect("canonical root");
        let fake = root_dir.join("metadata agent's command");
        std::fs::write(&fake, "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$1\" \"$2\"\nprintf 'temporary' > metadata-cache\n").expect("stand-in CLI");
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700))
            .expect("executable");
        let injected = root_dir.join("must-not-exist");
        let argument = format!("$(touch '{}')", injected.display());
        let output = std::process::Command::new("sh")
            .args([
                "-c",
                &ssh_metadata_script(),
                "sh",
                fake.to_str().expect("path"),
                "Model (Medium)",
                &argument,
            ])
            .env("TMPDIR", &root_dir)
            .output()
            .expect("metadata command");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).expect("text");
        let lines: Vec<_> = stdout.lines().collect();
        assert_eq!(lines.len(), 3);
        let folder = std::path::Path::new(lines[0]);
        assert!(
            folder.starts_with(&root_dir),
            "folder={} root={}",
            folder.display(),
            root_dir.display()
        );
        assert_ne!(folder, root_dir.as_path());
        assert!(
            !folder.exists(),
            "only the command's temporary folder is cleaned up"
        );
        assert_eq!(lines[1], "Model (Medium)");
        assert_eq!(lines[2], argument);
        assert!(!injected.exists());
        assert!(fake.exists());
    }

    fn provider(agent: &str, models: Value) -> ProviderCatalog {
        let mut provider = ProviderCatalog::new(agent, agent);
        provider.models = choices(agent, "test", &models);
        provider
    }

    #[test]
    fn launch_labels_are_provider_scoped_and_ambiguous_names_are_refused() {
        let providers: Vec<_> = [
            ("claude", "claude-test"),
            ("codex", "gpt-test"),
            ("antigravity", "gemini-test"),
            ("opencode", "provider/model"),
        ]
        .into_iter()
        .map(|(agent, id)| {
            provider(
                agent,
                serde_json::json!([
                    {"id": id, "displayName": "Shared Model"}
                ]),
            )
        })
        .collect();
        for (agent, want) in [
            ("claude-code", "claude-test"),
            ("codex", "gpt-test"),
            ("agy", "gemini-test"),
            ("opencode", "provider/model"),
        ] {
            assert_eq!(
                launch_model_in(&providers, agent, Some("Shared Model"))
                    .expect("label")
                    .as_deref(),
                Some(want)
            );
        }
        assert!(launch_model_in(&providers, "other-agent", Some("Shared Model")).is_err());
        let ambiguous = vec![provider(
            "antigravity",
            serde_json::json!([
                {"id":"model-a", "displayName":"Shared Model"},
                {"id":"model-b", "displayName":"Shared Model"}
            ]),
        )];
        assert!(launch_model_in(&ambiguous, "antigravity", Some("Shared Model")).is_err());
        assert_eq!(
            launch_model_in(&ambiguous, "antigravity", Some("model-b"))
                .expect("explicit ID")
                .as_deref(),
            Some("model-b")
        );
    }

    #[test]
    fn launch_models_preserve_versions_custom_ids_and_default_without_unsafe_arguments() {
        let providers = vec![provider(
            "claude",
            serde_json::json!([
                {"id":"opus", "displayName":"Opus 5.5"},
                {"id":"default", "displayName":"Use CLI default"}
            ]),
        )];
        for (raw, want) in [
            (Some("Opus 5.5"), Some("opus")),
            (Some("claude-opus-5-5"), Some("claude-opus-5-5")),
            (Some("private/model:latest"), Some("private/model:latest")),
            (Some("@default"), None),
            (Some("Use CLI default"), None),
            (Some(""), None),
            (None, None),
        ] {
            assert_eq!(
                launch_model_in(&providers, "claude-code", raw)
                    .expect("model")
                    .as_deref(),
                want,
                "{raw:?}"
            );
        }
        for raw in ["--yolo", "model --yolo", "model\n/exit", "not in catalog"] {
            assert!(
                launch_model_in(&providers, "claude-code", Some(raw)).is_err(),
                "{raw}"
            );
        }
        // A catalog label cannot take precedence over an explicit version ID.
        let collision = vec![provider(
            "claude",
            serde_json::json!([
                {"id":"opus", "displayName":"Opus 5.5"},
                {"id":"other-model", "displayName":"claude-opus-5-5"}
            ]),
        )];
        assert_eq!(
            launch_model_in(&collision, "claude", Some("claude-opus-5-5"))
                .expect("version")
                .as_deref(),
            Some("claude-opus-5-5")
        );
    }

    #[tokio::test]
    async fn launch_labels_use_the_agents_machine_and_never_fall_back_to_the_desktop() {
        if !crate::isolated_home(
            "model_catalog::tests::launch_labels_use_the_agents_machine_and_never_fall_back_to_the_desktop",
        ) {
            return;
        }
        let remote = crate::ssh::SshTarget {
            id: "same-id".into(),
            host: "buildbox".into(),
            user: Some("dev".into()),
            port: Some(22),
            cwd: "/work/project".into(),
            name: None,
        };
        let another = crate::ssh::SshTarget {
            port: Some(2222),
            ..remote.clone()
        };
        let cases = [
            (Host::Local, "local-model"),
            (Host::Wsl("ModelTest".into()), "wsl-model"),
            (Host::Ssh(remote.clone()), "remote-model"),
            (Host::Ssh(another.clone()), "another-model"),
        ];
        {
            let mut cache = CACHE.lock().expect("cache");
            for (host, id) in &cases {
                cache.insert(
                    host.key(),
                    CachedCatalog {
                        providers: vec![provider(
                            "antigravity",
                            serde_json::json!([
                                {"id":id, "displayName":"Shared Model"}
                            ]),
                        )],
                        refreshed_at: Instant::now(),
                    },
                );
            }
        }
        assert_eq!(
            launch_model("antigravity", Some("Shared Model"), "/work/project")
                .await
                .expect("local")
                .as_deref(),
            Some("local-model")
        );
        assert_eq!(
            launch_model(
                "antigravity",
                Some("Shared Model"),
                r"\\wsl.localhost\ModelTest\work\project"
            )
            .await
            .expect("WSL")
            .as_deref(),
            Some("wsl-model")
        );
        for (target, want) in [(&remote, "remote-model"), (&another, "another-model")] {
            assert_eq!(
                ssh_launch_model(target, "antigravity", Some("Shared Model"))
                    .await
                    .expect("SSH")
                    .as_deref(),
                Some(want)
            );
            let scoped = crate::ssh_host::in_scope(
                crate::ssh_host::HostRunner::on(target),
                launch_model("antigravity", Some("Shared Model"), "/work/project"),
            )
            .await
            .expect("scoped SSH");
            assert_eq!(scoped.as_deref(), Some(want));
            assert!(
                ssh_launch_model(target, "antigravity", Some("@default"))
                    .await
                    .expect("default")
                    .is_none()
            );
        }
        assert!(
            launch_model(
                "antigravity",
                Some("Shared Model"),
                "ssh://dev@missing/work"
            )
            .await
            .is_err()
        );
        assert!(
            launch_model_on(&Host::Wsl("uncached".into()), "codex", Some("custom-model"))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn model_changes_resolve_native_display_names_for_each_provider() {
        if !crate::isolated_home(
            "model_catalog::tests::model_changes_resolve_native_display_names_for_each_provider",
        ) {
            return;
        }
        let repo = tempfile::tempdir().expect("repo");
        let db = noyce_store::Database::open_in_memory().expect("database");
        db.save_conversation_launch(
            "antigravity:source",
            "antigravity",
            &repo.path().to_string_lossy(),
            None,
        )
        .expect("owned chat");
        let cases = [
            (
                "antigravity",
                "Gemini Hydrogen (Medium)",
                "gemini-4-hydrogen-medium",
            ),
            ("claude", "Opus 5.5", "opus"),
            ("codex", "GPT-6.3-Astra", "gpt-6.3-astra"),
        ];
        let providers = cases
            .iter()
            .map(|(agent, label, id)| {
                let mut provider = ProviderCatalog::new(agent, agent);
                provider.models = choices(
                    agent,
                    "test",
                    &serde_json::json!([
                        {"id": id, "displayName": label}
                    ]),
                );
                provider
            })
            .collect();
        CACHE.lock().expect("cache").insert(
            String::new(),
            CachedCatalog {
                providers,
                refreshed_at: Instant::now(),
            },
        );
        let db = tokio::sync::Mutex::new(db);
        for (agent, label, id) in cases {
            let prepared =
                crate::prepare_model_change(&db, "antigravity:source", label, Some(agent))
                    .await
                    .expect("native label can be selected");
            assert_eq!(prepared.model, id, "{agent}");
        }
    }

    #[test]
    fn no_agent_is_said_only_when_every_check_answered_no() {
        let no = Some(false);
        assert_eq!(found(&[no, Some(true)], Some(false)), Some(true));
        assert_eq!(found(&[no, no], Some(true)), Some(true));
        assert_eq!(found(&[no, no], Some(false)), Some(false));
        assert_eq!(found(&[], Some(false)), Some(false));
        // A CLI that could not be checked, or a distro that did not answer: not known.
        assert_eq!(found(&[no, None], Some(false)), None);
        assert_eq!(found(&[no, no], None), None);
    }

    /// Issue: no thinking-effort control for a Claude chat. The chat records `claude-opus-5-5`,
    /// the CLI lists that model as the alias `opus` ("Opus 5.5"), and nothing matched the two.
    #[test]
    fn effort_levels_come_from_the_catalog_entry_or_its_aliases() {
        let effort = |levels: &[&str]| crate::api::ReasoningEffort {
            levels: levels.iter().map(|l| (*l).to_owned()).collect(),
            default: None,
        };
        let choice =
            |agent: &str, model: &str, aliases: &[&str], levels: Option<&[&str]>| ModelChoice {
                agent: agent.into(),
                model: model.into(),
                display_name: model.into(),
                reasoning_effort: levels.map(effort),
                availability_source: "test".into(),
                aliases: aliases.iter().map(|a| (*a).to_owned()).collect(),
            };
        let mut claude = ProviderCatalog::new("claude", "Claude Code");
        claude.models = vec![
            choice(
                "claude",
                "opus",
                &["claude-opus-5-5"],
                Some(&["low", "high"]),
            ),
            choice("claude", "haiku", &[], None),
        ];
        let mut codex = ProviderCatalog::new("codex", "OpenAI Codex");
        codex.models = vec![choice("codex", "gpt-x", &[], Some(&["medium"]))];
        let providers = [claude, codex];
        let levels = |agent: &str, model: &str| effort_levels_in(&providers, agent, model);
        let low_high = Some(vec!["low".to_owned(), "high".to_owned()]);
        assert_eq!(levels("claude", "opus"), low_high);
        assert_eq!(levels("claude-code", "claude-opus-5-5"), low_high);
        assert_eq!(levels("codex", "gpt-x"), Some(vec!["medium".to_owned()]));
        assert_eq!(levels("claude", "haiku"), None);
        assert_eq!(levels("claude", "gpt-x"), None);
        assert_eq!(levels("antigravity", "opus"), None);
    }

    #[test]
    fn a_wsl_origin_selects_that_distros_catalog() {
        assert_eq!(Host::parse(None), Host::Local);
        assert_eq!(Host::parse(Some("windows")), Host::Local);
        assert_eq!(Host::parse(Some("wsl:")), Host::Local);
        assert_eq!(
            Host::parse(Some("wsl:Ubuntu-22.04")),
            Host::Wsl("Ubuntu-22.04".into())
        );
        assert_ne!(
            Host::parse(Some("wsl:Ubuntu-22.04")).key(),
            Host::Local.key()
        );
    }

    #[test]
    fn claude_aliases_name_the_full_model_id() {
        assert_eq!(
            claude_full_id("opus", "Opus 5.5").as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(
            claude_full_id("haiku", "Haiku 4.5").as_deref(),
            Some("claude-haiku-4-5")
        );
        assert_eq!(
            claude_full_id("sonnet", "Sonnet 5").as_deref(),
            Some("claude-sonnet-5")
        );
        assert_eq!(claude_full_id("default", "Default (recommended)"), None);
        assert_eq!(claude_full_id("claude-opus-5", "Opus 5"), None);
        let listed = choices(
            "claude",
            "test",
            &serde_json::json!([{ "value": "opus", "displayName": "Opus 5.5", "supportsEffort": true, "supportedEffortLevels": ["low", "high"] }]),
        );
        assert_eq!(listed[0].aliases, vec!["claude-opus-5-5".to_owned()]);
        assert!(
            choices(
                "codex",
                "test",
                &serde_json::json!([{ "value": "gpt", "displayName": "Gpt 6" }])
            )[0]
            .aliases
            .is_empty()
        );
    }
    use serde_json::json;
    #[test]
    fn claude_choices_preserve_only_explicit_native_effort_capabilities() {
        let models = choices(
            "claude",
            "native",
            &json!([
                {"value":"opus","supportsEffort":true,"supportedEffortLevels":["low","high","max","high","unsafe value"]},
                {"value":"haiku","supportsEffort":false,"supportedEffortLevels":["high"]},
                {"value":"old-cli"}
            ]),
        );
        assert_eq!(
            models[0].reasoning_effort.as_ref().unwrap().levels,
            ["low", "high", "max"]
        );
        assert!(models[1].reasoning_effort.is_none());
        assert!(models[2].reasoning_effort.is_none());
    }
    #[test]
    fn antigravity_that_asks_for_a_sign_in_is_not_called_too_old() {
        let said = "Fetching available models...\nError: Please sign in to view available models. Launch the CLI without arguments to sign in.\n";
        assert!(
            agy_unlisted(said, "on this computer")
                .is_some_and(|it| it.contains("not signed in on this computer"))
        );
        assert_eq!(agy_unlisted("unknown command: models", "here"), None);
    }

    #[test]
    fn antigravity_catalog_uses_only_valid_tab_separated_native_models() {
        let models = antigravity_models(b"Fetching available models...\nmodel-one\tModel One\r\nmodel-one\tDuplicate\n--yolo\tUnsafe\nnot a model\tInvalid\ngemini-4-hydrogen-high\tGemini 4 Hydrogen (High)\n");
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].agent, "antigravity");
        assert_eq!(models[0].model, "model-one");
        assert_eq!(models[0].display_name, "Model One");
        assert_eq!(models[1].model, "gemini-4-hydrogen-high");
        assert_eq!(models[1].display_name, "Gemini 4 Hydrogen (High)");
    }

    #[test]
    fn merge_provider_catalog_preserves_models_on_transient_timeout_only() {
        let prev = ProviderCatalog {
            agent: "antigravity".into(),
            name: "Antigravity".into(),
            status: "configured".into(),
            message: "ok".into(),
            models: vec![ModelChoice {
                agent: "antigravity".into(),
                model: "gemini-4-hydrogen-high".into(),
                display_name: "Gemini 4 Hydrogen (High)".into(),
                reasoning_effort: None,
                availability_source: "antigravity_cli_models".into(),
                aliases: Vec::new(),
            }],
            installed: Some(true),
            can_start: Some(true),
            install_command: String::new(),
        };
        let transient = ProviderCatalog {
            agent: "antigravity".into(),
            name: "Antigravity".into(),
            status: "unknown".into(),
            message: "timed out".into(),
            models: Vec::new(),
            installed: None,
            can_start: None,
            install_command: String::new(),
        };
        assert_eq!(
            merge_provider_catalog(Some(prev.clone()), transient)
                .models
                .len(),
            1
        );
        let removed = ProviderCatalog {
            agent: "antigravity".into(),
            name: "Antigravity".into(),
            status: "unavailable".into(),
            message: "not found".into(),
            models: Vec::new(),
            installed: None,
            can_start: None,
            install_command: String::new(),
        };
        assert!(
            merge_provider_catalog(Some(prev), removed)
                .models
                .is_empty()
        );
    }
    #[test]
    fn native_choices_are_safe_deduplicated_and_never_include_account_fields() {
        let models = choices(
            "claude",
            "native",
            &json!([{"value":"sonnet","displayName":"Sonnet","token":"private"},{"value":"sonnet"},{"value":"--yolo"},{"value":"opus[1m]","displayName":"Opus long"}]),
        );
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].model, "sonnet");
        assert_eq!(models[1].model, "opus[1m]");
        assert!(
            !serde_json::to_string(&models)
                .expect("serialize")
                .contains("private")
        );
    }
}
