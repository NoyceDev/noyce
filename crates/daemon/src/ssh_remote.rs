//! Agents, worktrees and changes on SSH targets (`24-ssh`).
//!
//! A remote chat is a terminal chat whose program is the person's own `ssh -t`: the agent
//! runs on the remote host, in the project folder there, inside tmux when the host has it,
//! so a closed app or a dropped network does not end it. Noyce watches the local ssh client
//! and reattaches to the tmux session when the connection comes back. Remote git status and
//! diffs are read over ssh, so the Changes list shows what the agent did on that host.
//!
//! Every remote command runs as `sh -lc '<script>' sh <args>`: arguments are passed as
//! single-quoted words, never spliced into the script, and a login shell gives the same
//! PATH the person has when they sign in there.

use crate::ssh::{
    SSH_MISSING, SshTarget, build_ssh_args, classify, hide_window, label, load_targets, ssh_program,
};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;
use tokio::sync::Mutex as AsyncMutex;

type Db = Arc<AsyncMutex<Database>>;

const CHECKS_KEY: &str = "ssh_target_checks";
const SESSIONS_KEY: &str = "ssh_sessions";
/// Separates sections of a remote script's output from anything a login profile prints.
const MARK: char = '\u{1e}';
/// Git's empty tree, the diff base of a repository with no commits yet.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_DIFF_BYTES: usize = 1_048_576;
/// How long Noyce keeps trying to reconnect a dropped remote agent before it stops and
/// leaves a Reattach button.
const RECONNECT_FOR: Duration = Duration::from_secs(30 * 60);

/// How the first message reaches an agent on a remote host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FirstMessage {
    /// As the CLI's own prompt argument (`claude "<text>"`, `codex "<text>"`).
    Argument,
    /// Typed into its terminal once the agent has drawn its screen and gone quiet.
    Typed,
}

/// One agent Noyce starts on a remote host, with the launch shape of its CLI.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RemoteAgent {
    /// The agent id the app uses (`claude-code`, `generic-cli:aider`).
    pub id: &'static str,
    /// The executable looked up on the host.
    pub cli: &'static str,
    pub name: &'static str,
    /// Takes `--model <id>` (the same flag Noyce passes on this computer).
    pub model_flag: bool,
    pub first_message: FirstMessage,
    /// Arguments that reopen the agent's most recent conversation in the folder; empty when
    /// the CLI cannot do that without a conversation id Noyce cannot read on the host.
    pub resume: &'static [&'static str],
}

/// Every agent Noyce runs, as it starts on a remote host.
pub(crate) const AGENTS: &[RemoteAgent] = &[
    RemoteAgent {
        id: "claude-code",
        cli: "claude",
        name: "Claude Code",
        model_flag: true,
        first_message: FirstMessage::Argument,
        resume: &["--continue"],
    },
    RemoteAgent {
        id: "codex",
        cli: "codex",
        name: "Codex",
        model_flag: true,
        first_message: FirstMessage::Argument,
        resume: &[
            "resume",
            "--last",
            noyce_pty::CODEX_NO_UPDATE_QUESTION[0],
            noyce_pty::CODEX_NO_UPDATE_QUESTION[1],
        ],
    },
    RemoteAgent {
        id: "antigravity",
        cli: "agy",
        name: "Antigravity",
        model_flag: true,
        first_message: FirstMessage::Typed,
        resume: &[],
    },
    RemoteAgent {
        id: "opencode",
        cli: "opencode",
        name: "OpenCode",
        model_flag: true,
        first_message: FirstMessage::Typed,
        resume: &[],
    },
    RemoteAgent {
        id: "generic-cli:aider",
        cli: "aider",
        name: "Aider",
        model_flag: false,
        first_message: FirstMessage::Typed,
        resume: &[],
    },
    RemoteAgent {
        id: "generic-cli:goose",
        cli: "goose",
        name: "Goose",
        model_flag: false,
        first_message: FirstMessage::Typed,
        resume: &[],
    },
    RemoteAgent {
        id: "generic-cli:cline",
        cli: "cline",
        name: "Cline",
        model_flag: false,
        first_message: FirstMessage::Typed,
        resume: &[],
    },
    RemoteAgent {
        id: "generic-cli:gemini",
        cli: "gemini",
        name: "Gemini CLI",
        model_flag: false,
        first_message: FirstMessage::Typed,
        resume: &[],
    },
];

/// The remote launch shape for an app agent id (older short ids included).
pub(crate) fn remote_agent(id: &str) -> Option<&'static RemoteAgent> {
    let id = match id {
        "claude" => "claude-code",
        "agy" => "antigravity",
        "generic-cli:opencode" => "opencode",
        other => other,
    };
    AGENTS.iter().find(|agent| agent.id == id)
}

/// The arguments one start passes: model, then the first message when the CLI takes it.
pub(crate) fn launch_words(
    agent: &RemoteAgent,
    model: Option<&str>,
    prompt: Option<&str>,
) -> Vec<String> {
    let mut words = Vec::new();
    if agent.id == "codex" {
        words.extend(noyce_pty::CODEX_NO_UPDATE_QUESTION.map(str::to_owned));
    }
    if let Some(model) = model.filter(|_| agent.model_flag) {
        words.extend(["--model".to_owned(), model.to_owned()]);
    }
    if let Some(prompt) = prompt.filter(|_| agent.first_message == FirstMessage::Argument) {
        if prompt.starts_with('-') {
            words.push("--".to_owned());
        }
        words.push(prompt.to_owned());
    }
    words
}

/// "Let agents use the web" for an agent started on a remote host, where someone watches the
/// chat (`noyce_pty::web_args`). An unreadable setting keeps the default, on.
async fn web_words(db: &Db, agent: &RemoteAgent) -> Vec<String> {
    let allow = db
        .lock()
        .await
        .get_feature_toggles()
        .map_or(true, |toggles| toggles.agent_web_enabled);
    noyce_pty::web_args(agent.id, false, allow)
}

/// Commands this module answers.
pub(crate) fn handles(kind: &str) -> bool {
    matches!(
        kind,
        "ssh_check"
            | "ssh_launch"
            | "ssh_session"
            | "ssh_sessions"
            | "ssh_reattach"
            | "ssh_resume"
            | "ssh_detach"
            | "ssh_end"
            | "ssh_folders"
            | "ssh_worktrees"
            | "ssh_worktree_remove"
            | "ssh_machine_terminal"
            | "ssh_machine_terminal_close"
            | "ssh_clone"
    )
}

/// The one shell Settings > Machines opens on a target, for installing and signing in to agents
/// there: `machine-terminal-<hash>`, its tmux session `noyce-term-m<hash>`.
pub(crate) fn machine_terminal_id(target: &SshTarget) -> String {
    use sha2::Digest as _;
    let key = format!(
        "machine:ssh://{}{}",
        crate::ssh::destination(target),
        target.cwd
    );
    let digest = sha2::Sha256::digest(key.as_bytes());
    let hash: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("machine-terminal-{hash}")
}

/// Whether the host `id` is a machine's own shell, which is no chat.
pub(crate) fn is_machine_terminal(id: &str) -> bool {
    id.starts_with("machine-terminal-")
}

fn machine_terminal_tmux(id: &str) -> String {
    format!("noyce-term-m{}", id.trim_start_matches("machine-terminal-"))
}

async fn machine_terminal(target: &SshTarget, close: bool) -> Value {
    let id = machine_terminal_id(target);
    let running = noyce_pty::list_active_sessions()
        .into_iter()
        .any(|record| record.session_id == id);
    if close {
        if running && noyce_pty::stop_session(&id).await.is_err() {
            return json!({"type": "error", "message": "The terminal could not be closed. Type exit in it, or close it again."});
        }
        let _ = run(
            target,
            KILL_SCRIPT,
            &[&machine_terminal_tmux(&id)],
            CHECK_TIMEOUT,
        )
        .await;
        return json!({"type": "ssh_machine_terminal_closed", "target_id": target.id});
    }
    if !running {
        let remote = remote_sh(
            &crate::ssh_host::terminal_script(),
            &[&target.cwd, &machine_terminal_tmux(&id)],
        );
        let workspace = workspace_label(target, &target.cwd);
        if let Err(message) = start_client(&id, target, &workspace, remote, None).await {
            return json!({"type": "error", "message": message});
        }
    }
    json!({"type": "ssh_machine_terminal", "target_id": target.id, "terminal_id": id})
}

// ---------------------------------------------------------------------------------------
// Pure helpers: quoting, scripts, naming and parsing.
// ---------------------------------------------------------------------------------------

/// Quotes one word for a POSIX shell or fish, which read it the same. Plain words stay
/// readable; anything else goes in single quotes, except that each `'` is written outside
/// them as `\'`. Inside single quotes fish reads `\\` and `\'` as escapes, so a `\` that
/// another `\`, a `'` or the end follows is written outside them too, as `\\`; any other `\`
/// stays inside, where both read it as itself. Quotes open only around the rest, so a run of
/// escapes costs two bytes a character. A word starting with `=` is quoted too: zsh expands an
/// unquoted `=cmd` to the path of `cmd`.
pub(crate) fn sh_quote(value: &str) -> String {
    if !value.is_empty()
        && !value.starts_with('=')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./=:@,+%".contains(&b))
    {
        return value.to_owned();
    }
    if value.is_empty() {
        return "''".to_owned();
    }
    let mut quoted = String::with_capacity(value.len() + 2);
    let mut open = false;
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        let escape = c == '\'' || (c == '\\' && matches!(chars.peek(), None | Some('\\' | '\'')));
        if escape == open {
            quoted.push('\'');
            open = !open;
        }
        if escape {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    if open {
        quoted.push('\'');
    }
    quoted
}

/// The remote command line: `sh -lc '<script>' sh '<arg>'...`.
pub(crate) fn remote_sh(script: &str, args: &[&str]) -> String {
    let mut line = format!("sh -lc {} sh", sh_quote(script));
    for arg in args {
        line.push(' ');
        line.push_str(&sh_quote(arg));
    }
    line
}

/// Expands a leading `~` in `$1` to the remote home folder, into `$d`.
pub(crate) const RESOLVE_DIR: &str =
    r#"case $1 in "~") d=$HOME;; "~/"*) d=$HOME/${1#"~/"};; *) d=$1;; esac"#;

/// `noyce_plain <folder>`: whether it is in no git repository at all, going by what is on disk (as
/// [`crate::worktree_session::is_plain_folder`]): a repository git refuses to read is still one.
const PLAIN_FOLDER: &str = r#"noyce_plain() {
  q=$(cd "$1" 2>/dev/null && pwd -P) || return 1
  while :; do
    [ -x "$q" ] || return 1
    if [ -e "$q/.git" ] || [ -L "$q/.git" ] || { [ -e "$q/HEAD" ] && [ -e "$q/objects" ]; }; then return 1; fi
    [ "$q" = / ] && return 0
    q=$(dirname "$q")
  done
}"#;

fn check_script() -> String {
    format!(
        r#"{find}
{PLAIN_FOLDER}
printf '\036NOYCE-CHECK\036\n'
{RESOLVE_DIR}
printf 'folder=%s\n' "$d"
for a in {agents}; do p=$(noyce_find "$a") && printf 'agent=%s=%s\n' "$a" "$p"; done
{broken}
{limit}
{checks}
wait
p=$(command -v tmux 2>/dev/null) && printf 'tmux=%s\n' "$p"
command -v tmux >/dev/null 2>&1 && printf 'tmux_version=%s\n' "$(tmux -V 2>/dev/null)"
command -v git >/dev/null 2>&1 && echo git=yes
if [ -d "$d" ]; then echo folder_exists=yes; git -C "$d" rev-parse --is-inside-work-tree >/dev/null 2>&1 && echo git_repo=yes; noyce_plain "$d" && echo plain_folder=yes; fi
printf 'system=%s\n' "$(uname -sm 2>/dev/null)"
{userns}
exit 0"#,
        find = noyce_core::agent_cli::unix_find_function(),
        userns = noyce_core::agent_cli::USERNS_PROBE,
        agents = AGENTS.iter().map(|a| a.cli).collect::<Vec<_>>().join(" "),
        broken = noyce_core::agent_cli::BROKEN_FUNCTION,
        limit = noyce_core::agent_cli::TIME_LIMIT,
        checks = agent_checks(),
    )
}

/// Each agent that is there, side by side: whether it can work, then its status check, run with
/// no input and printing only its exit code, so nothing the agent prints about the account leaves
/// the machine.
fn agent_checks() -> String {
    AGENTS
        .iter()
        .map(|agent| {
            let cli = agent.cli;
            let helper = noyce_core::agent_cli::find(cli)
                .and_then(|a| a.helper)
                .unwrap_or_default();
            let sign_in = agent_setup(cli).status.map_or_else(String::new, |status| {
                let rest = status.strip_prefix(cli).unwrap_or(status);
                format!(
                    r#" PATH="${{p%/*}}:$PATH" $t "$p"{rest} </dev/null >/dev/null 2>&1; printf 'signin=%s=%s\n' {cli} $?;"#
                )
            });
            format!(
                r#"if p=$(noyce_find {cli}); then noyce_broken {cli} "$p" '{helper}';{sign_in} fi &"#
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `$1` folder, `$2` tmux session name (empty: no tmux), `$3` the agent command line.
fn launch_script() -> String {
    format!(
        r#"{RESOLVE_DIR}
cd "$d" 2>/dev/null || {{ printf 'Noyce: the folder %s was not found on this host.\n' "$d" >&2; exit 97; }}
if [ -n "$2" ]; then exec tmux new-session -A -s "$2" "$3" \; set-option -t "$2" status off; fi
eval "exec $3""#
    )
}

const ATTACH_SCRIPT: &str = r#"exec tmux attach-session -t "=$1""#;
const HAS_SESSION_SCRIPT: &str = r#"tmux has-session -t "=$1" 2>/dev/null"#;
pub(crate) const KILL_SCRIPT: &str = r#"tmux kill-session -t "=$1""#;
const LIST_SCRIPT: &str = r#"command -v tmux >/dev/null 2>&1 || { echo NOYCE-NO-TMUX; exit 0; }
printf '\036NOYCE-LIST\036\n'
tmux list-sessions -F '#{session_created} #{session_attached} #{session_name}' 2>/dev/null
exit 0"#;

/// `$1` folder, `$2` session id, `$3` branch, `$4` the commit it starts from and `$5` that one's
/// branch (empty: what is checked out). Same layout and branch as a local worktree:
/// `~/.noyce/worktrees/checkouts/<session>/<repo>` on branch `noyce/<session>`.
fn worktree_add_script() -> String {
    format!(
        r#"{RESOLVE_DIR}
cd "$d" 2>/dev/null || exit 97
top=$(git rev-parse --show-toplevel 2>/dev/null) || exit 90
rel=$(git rev-parse --show-prefix 2>/dev/null)
base=$(git -C "$top" rev-parse --verify -q "${{4:-HEAD}}^{{commit}}") || exit 91
on() {{ git -C "$top" symbolic-ref --short -q HEAD; }}
b=${{5:-$(on)}}; c=$?
[ "$c" -gt 1 ] && {{ b=$(on); c=$?; }}
[ "$c" -gt 1 ] && exit 95
[ -n "$b" ] || exit 92
git -C "$top" show-ref --verify --quiet "refs/heads/$3" && exit 93
wt="$HOME/.noyce/worktrees/checkouts/$2/$(basename "$top")"
[ -e "$wt" ] && exit 96
mkdir -p "$(dirname "$wt")" || exit 94
git -C "$top" worktree add -q -b "$3" "$wt" "$base" 1>&2 || exit 95
cwd=$wt
if [ -n "$rel" ] && [ -d "$wt/$rel" ]; then cwd=$wt/${{rel%/}}; fi
printf '\036NOYCE-WT\036\npath=%s\ncwd=%s\nbase=%s\nrepo=%s\nbranch=%s\n' "$wt" "$cwd" "$base" "$top" "$b""#
    )
}

/// Prints the folder `$1`, the folders in it and the repositories up to six levels below it.
/// Hidden folders and installed packages are left out.
const FOLDERS_SCRIPT: &str = r#"case $1 in "~") d=$HOME;; "~/"*) d=$HOME/${1#"~/"};; *) d=$1;; esac
cd "$d" 2>/dev/null || exit 97
printf '\036NOYCE-LS\036\npath=%s\n' "$(pwd -P)"
for f in */; do [ -d "$f" ] && printf 'folder=%s\n' "${f%/}"; done | head -n 201
find . -maxdepth 6 \( -name node_modules -o -name '.?*' ! -name .git \) -prune -o -name .git -print -prune 2>/dev/null | sed 's|^\./||; s|/*\.git$||; s|^$|.|; s|^|repo=|' | sort | head -n 201
exit 0"#;

/// What [`FOLDERS_SCRIPT`] printed; `cut` when there is more than is listed.
fn parse_folders(stdout: &str) -> Value {
    let lines = stdout
        .split("\u{1e}NOYCE-LS\u{1e}")
        .nth(1)
        .unwrap_or_default();
    let of = |key: &str| -> Vec<&str> {
        lines
            .lines()
            .filter_map(|line| line.strip_prefix(key))
            .collect()
    };
    let (mut folders, mut repositories) = (of("folder="), of("repo="));
    let cut = folders.len() > 200 || repositories.len() > 200;
    folders.truncate(200);
    repositories.truncate(200);
    json!({"type": "ssh_folders", "path": of("path=").first(), "folders": folders, "repositories": repositories, "cut": cut})
}

fn worktree_list_script() -> String {
    format!(
        r#"{RESOLVE_DIR}
cd "$d" 2>/dev/null || exit 97
git rev-parse --git-dir >/dev/null 2>&1 || exit 90
printf '\036NOYCE-WT\036\n'
git worktree list --porcelain"#
    )
}

/// `$1` folder, `$2` worktree path, `$3` `yes` to remove even with uncommitted work.
pub(crate) fn worktree_remove_script() -> String {
    format!(
        r#"{RESOLVE_DIR}
cd "$d" 2>/dev/null || exit 97
if [ "$3" = yes ]; then git worktree remove --force "$2" || exit 1; else git worktree remove "$2" || exit 1; fi
case $2 in */.noyce/worktrees/checkouts/*) rmdir "$(dirname "$2")" 2>/dev/null;; esac
exit 0"#
    )
}

/// `$1` folder, `$2` diff base, `$3` one path or empty. Prints the repository root, the
/// status (`-z`), the diff and whole-file diffs of new files, each after a marker.
/// `$1` folder, `$2` diff base, `$3` one file (empty for all), `$4` lines of context (empty
/// for git's default, digits only), `$5` the file's name before a rename (empty for none).
fn changes_script() -> String {
    format!(
        r#"{RESOLVE_DIR}
cd "$d" 2>/dev/null || exit 97
git rev-parse --is-inside-work-tree >/dev/null 2>&1 || exit 90
top=$(git rev-parse --show-toplevel) && cd "$top" || exit 97
b=$2
git rev-parse --verify -q "$b^{{commit}}" >/dev/null || b={EMPTY_TREE}
u=
case $4 in ''|*[!0-9]*) ;; *) u="--unified=$4";; esac
printf '\036NOYCE-TOP\036%s' "$top"
printf '\036NOYCE-STATUS\036'
if [ -n "$3" ]; then git status --porcelain=v1 -z --branch -uall -- "$3" ${{5:+"$5"}}; else git status --porcelain=v1 -z --branch -uall; fi | head -c 1048576
printf '\036NOYCE-DIFF\036'
if [ -n "$3" ]; then git diff --no-ext-diff --no-textconv $u "$b" -- "$3" ${{5:+"$5"}}; else git diff --no-ext-diff --no-textconv "$b"; fi | head -c {over}
printf '\036NOYCE-NEW\036'
if [ -n "$3" ]; then git ls-files --others --exclude-standard -- "$3"; else git ls-files --others --exclude-standard; fi | head -n 300 | while IFS= read -r f; do
  [ -f "$f" ] && [ "$(wc -c < "$f")" -le 262144 ] && git diff --no-index --no-ext-diff --no-textconv -- /dev/null "$f"
done | head -c 786432
exit 0"#,
        over = MAX_DIFF_BYTES + 1
    )
}

/// The tmux session that keeps one remote chat's agent alive.
pub(crate) fn tmux_name(session_id: &str) -> String {
    format!("noyce-{session_id}")
}

/// The chat a Noyce tmux session belongs to, from its name.
pub(crate) fn session_of_tmux(name: &str) -> Option<&str> {
    name.strip_prefix("noyce-")
        .filter(|id| id.starts_with("ssh-") && valid_id(id))
}

/// Whether an id names a chat whose agent runs on an SSH machine (`ssh-` and digits).
pub(crate) fn is_ssh_session_id(id: &str) -> bool {
    id.strip_prefix("ssh-")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// One running tmux session on a host, from `tmux list-sessions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct TmuxSession {
    pub name: String,
    pub created: Option<i64>,
    pub attached: bool,
}

/// Parses `LIST_SCRIPT` output; `None` when the host has no tmux. Each line is
/// `<created> <attached> <name>`: tmux prints a tab in a format as `_`, so the numbers come
/// first and the name, which may hold spaces, is the rest of the line.
pub(crate) fn parse_tmux_list(stdout: &str) -> Option<Vec<TmuxSession>> {
    let start = stdout.find("\u{1e}NOYCE-LIST\u{1e}")?;
    Some(
        stdout[start..]
            .lines()
            .skip(1)
            .filter_map(|line| {
                let mut parts = line.splitn(3, ' ');
                let created = parts.next()?.trim().parse().ok();
                let attached = parts.next()?.trim().parse::<u32>().ok()? > 0;
                let name = parts.next()?.trim();
                if name.is_empty() {
                    return None;
                }
                Some(TmuxSession {
                    name: name.to_owned(),
                    created,
                    attached,
                })
            })
            .collect(),
    )
}

/// An agent CLI found on a host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FoundAgent {
    pub id: String,
    pub path: String,
    /// What the agent's own sign-in check said on that machine: `yes`, `no` or `timeout`.
    /// `None` when the agent has no check Noyce trusts, so it never reads as ready by guess.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_in: Option<String>,
    /// Why it cannot work there (`start` or `helper`, `noyce_core::agent_cli::Broken`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broken: Option<String>,
}

/// How to set an agent up on a machine Noyce reaches over SSH: the official install command, the
/// sign-in that works without a browser on that machine, and the provider's own status check.
/// Run on the machine by the person, never copied from this computer.
pub(crate) struct AgentSetup {
    pub install: &'static str,
    pub sign_in: &'static str,
    /// Exits 0 when signed in, nonzero otherwise. `None`: no check Noyce has verified.
    pub status: Option<&'static str>,
}

/// The shared (`noyce_core::agent_cli`) install command on a Linux or macOS machine.
fn unix_install(cli: &str) -> &'static str {
    noyce_core::agent_cli::find(cli).map_or("", |agent| {
        agent.install_command(noyce_core::agent_cli::TargetOs::Linux)
    })
}

pub(crate) fn agent_setup(cli: &str) -> AgentSetup {
    match cli {
        "claude" => AgentSetup {
            install: unix_install("claude"),
            sign_in: "claude auth login",
            status: Some("claude auth status"),
        },
        "codex" => AgentSetup {
            install: unix_install("codex"),
            sign_in: "codex login --device-auth",
            status: Some("codex login status"),
        },
        "agy" => AgentSetup {
            install: unix_install("agy"),
            sign_in: "agy login --no-browser",
            status: Some("agy login --status"),
        },
        "opencode" => AgentSetup {
            install: unix_install("opencode"),
            sign_in: "opencode auth login",
            status: None,
        },
        "aider" => AgentSetup {
            install: "python -m pip install aider-install && aider-install",
            sign_in: "Set the API key aider uses for your model in ~/.profile on that machine",
            status: None,
        },
        "gemini" => AgentSetup {
            install: "npm install -g @google/gemini-cli",
            sign_in: "gemini  (then choose a sign-in method)",
            status: None,
        },
        "goose" => AgentSetup {
            install: "curl -fsSL https://github.com/block/goose/releases/download/stable/download_cli.sh | bash",
            sign_in: "goose configure",
            status: None,
        },
        "cline" => AgentSetup {
            install: "npm install -g cline",
            sign_in: "cline auth",
            status: None,
        },
        _ => AgentSetup {
            install: "Follow the agent's own install guide",
            sign_in: "Follow the agent's own sign-in guide",
            status: None,
        },
    }
}

/// The per-agent setup the console shows for a machine, in the order of [`AGENTS`].
pub(crate) fn setup_rows(check: &TargetCheck) -> Vec<serde_json::Value> {
    AGENTS
        .iter()
        .map(|agent| {
            let setup = agent_setup(agent.cli);
            let found = check.agents.iter().find(|a| a.id == agent.cli);
            let problem = found.and_then(|a| {
                let broken = noyce_core::agent_cli::Broken::parse(a.broken.as_deref()?)?;
                Some(broken.message(agent.name, agent.cli, &a.path))
            });
            let install = match noyce_core::agent_cli::find(agent.cli) {
                Some(cli) if problem.is_some() => {
                    cli.repair_command(noyce_core::agent_cli::TargetOs::Linux)
                }
                _ => setup.install,
            };
            let update = found.filter(|_| problem.is_none()).and_then(|a| {
                noyce_core::agent_cli::find(agent.cli)?
                    .update_command(noyce_core::agent_cli::TargetOs::Linux, &a.path)
            });
            let state = match found.map(|a| a.signed_in.as_deref()) {
                None => "not_installed",
                Some(_) if problem.is_some() => "broken",
                Some(Some("yes")) => "ready",
                Some(Some("no")) => "sign_in_required",
                Some(Some(_)) => "error",
                Some(None) => "not_checked",
            };
            serde_json::json!({
                "cli": agent.cli,
                "name": agent.name,
                "state": state,
                "problem": problem,
                "install": install,
                "update": update,
                "sign_in": setup.sign_in,
                "status_check": setup.status,
            })
        })
        .collect()
}

/// What the last Test found on a target.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TargetCheck {
    pub reachable: bool,
    pub checked_at: String,
    #[serde(default)]
    pub agents: Vec<FoundAgent>,
    #[serde(default)]
    pub tmux: Option<String>,
    /// What `tmux -V` printed there (`tmux 3.4`).
    #[serde(default)]
    pub tmux_version: Option<String>,
    #[serde(default)]
    pub git: bool,
    /// The project folder with `~` expanded.
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub folder_exists: bool,
    #[serde(default)]
    pub git_repo: bool,
    /// The folder is in no git repository, not even one git cannot read.
    #[serde(default)]
    pub plain_folder: bool,
    #[serde(default)]
    pub system: Option<String>,
    /// Linux there blocks the user namespaces Antigravity's command sandbox needs.
    #[serde(default)]
    pub agy_sandbox_blocked: bool,
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

impl TargetCheck {
    fn agent_path(&self, executable: &str) -> Option<&str> {
        self.agents
            .iter()
            .find(|a| a.id == executable)
            .map(|a| a.path.as_str())
    }

    fn signed_in(&self, executable: &str) -> Option<&str> {
        self.agents
            .iter()
            .find(|a| a.id == executable)
            .and_then(|a| a.signed_in.as_deref())
    }
}

/// Permission words for an agent started in `workspace` on a host: the project's trust for a
/// chat, and for an unattended run what the same trust gives a run on this computer, which is
/// never Skip all permissions.
pub(crate) fn trust_words(agent: &str, workspace: &str, unattended: bool) -> Vec<String> {
    if !unattended {
        return crate::project_trust::args_for(agent, workspace);
    }
    crate::project_trust::unattended_access(Path::new(workspace))
        .map(|access| noyce_pty::unattended_args(agent, access))
        .unwrap_or_default()
}

/// Whether an agent that nobody watches can start on a machine as it was just seen.
pub(crate) fn agent_there(seen: &TargetCheck, cli: &str, host: &str) -> Result<(), String> {
    if seen.agent_path(cli).is_none() {
        return Err(install_hint(cli, host));
    }
    if crate::agent_ready::status_args(cli).is_some() && seen.signed_in(cli) == Some("no") {
        let name = AGENTS
            .iter()
            .find(|it| it.cli == cli)
            .map_or(cli, |it| it.name);
        return Err(format!(
            "{name} is not signed in on {host}. Run `{}` there, then press Test in Settings, Machines.",
            agent_setup(cli).sign_in
        ));
    }
    Ok(())
}

/// Parses `check_script` output. `None` when the marker is missing (the script did not run).
pub(crate) fn parse_check(stdout: &str, checked_at: &str) -> Option<TargetCheck> {
    let start = stdout.find("\u{1e}NOYCE-CHECK\u{1e}")?;
    let mut check = TargetCheck {
        reachable: true,
        checked_at: checked_at.to_owned(),
        ..TargetCheck::default()
    };
    for line in stdout[start..].lines().skip(1) {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim_end_matches('\r');
        match key {
            "folder" => check.folder = Some(value.to_owned()),
            "agent" => {
                if let Some((id, path)) = value.split_once('=')
                    && AGENTS.iter().any(|a| a.cli == id)
                    && path.starts_with('/')
                {
                    check.agents.push(FoundAgent {
                        id: id.to_owned(),
                        path: path.to_owned(),
                        signed_in: None,
                        broken: None,
                    });
                }
            }
            "signin" => {
                if let Some((id, code)) = value.split_once('=')
                    && let Some(agent) = check.agents.iter_mut().find(|a| a.id == id)
                    && agent_setup(id).status.is_some()
                {
                    agent.signed_in = Some(
                        match code.trim() {
                            "0" => "yes",
                            "124" => "timeout",
                            _ => "no",
                        }
                        .to_owned(),
                    );
                }
            }
            "broken" => {
                if let Some((id, reason)) = value.split_once('=')
                    && let Some(agent) = check.agents.iter_mut().find(|a| a.id == id)
                {
                    agent.broken = Some(reason.to_owned());
                }
            }
            "tmux" if value.starts_with('/') => check.tmux = Some(value.to_owned()),
            "tmux_version" if !value.trim().is_empty() => {
                check.tmux_version = Some(value.trim().to_owned());
            }
            "git" => check.git = value == "yes",
            "folder_exists" => check.folder_exists = value == "yes",
            "git_repo" => check.git_repo = value == "yes",
            "plain_folder" => check.plain_folder = value == "yes",
            "system" if !value.trim().is_empty() => check.system = Some(value.trim().to_owned()),
            "userns" => check.agy_sandbox_blocked = noyce_core::agent_cli::userns_blocked(value),
            _ => {}
        }
    }
    Some(check)
}

/// Text of the `key=` line after `marker` (worktree add reply).
fn field<'a>(stdout: &'a str, marker: &str, key: &str) -> Option<&'a str> {
    let start = stdout.find(marker)?;
    stdout[start..].lines().skip(1).find_map(|line| {
        line.strip_prefix(key)
            .and_then(|rest| rest.strip_prefix('='))
            .map(|v| v.trim_end_matches('\r'))
    })
}

/// One `git worktree list --porcelain` entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct WorktreeEntry {
    pub path: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    /// The repository's main working tree, which cannot be removed.
    pub main: bool,
    /// Made by Noyce for a chat.
    pub noyce: bool,
    /// The chat it was made for, when Noyce made it.
    pub session_id: Option<String>,
}

pub(crate) fn parse_worktrees(stdout: &str) -> Vec<WorktreeEntry> {
    let Some(start) = stdout.find("\u{1e}NOYCE-WT\u{1e}") else {
        return Vec::new();
    };
    let mut out: Vec<WorktreeEntry> = Vec::new();
    for line in stdout[start..].lines().skip(1) {
        let line = line.trim_end_matches('\r');
        if let Some(path) = line.strip_prefix("worktree ") {
            let session_id = path
                .split("/.noyce/worktrees/checkouts/")
                .nth(1)
                .and_then(|rest| rest.split('/').next())
                .filter(|id| valid_id(id))
                .map(str::to_owned);
            out.push(WorktreeEntry {
                path: path.to_owned(),
                branch: None,
                head: None,
                main: out.is_empty(),
                noyce: session_id.is_some(),
                session_id,
            });
        } else if let Some(entry) = out.last_mut() {
            if let Some(branch) = line.strip_prefix("branch ") {
                entry.branch = Some(branch.trim_start_matches("refs/heads/").to_owned());
            } else if let Some(head) = line.strip_prefix("HEAD ") {
                entry.head = Some(head.to_owned());
            }
        }
    }
    out
}

/// The agent's command line for the launch script. The host's PATH is kept as it is when it
/// already has the agent's folder anywhere, so its own order (pyenv, nvm or asdf shims first)
/// still wins; otherwise the folder goes first, so an npm CLI found in an nvm folder starts
/// with the Node beside it rather than an older system one. tmux runs the line with its
/// default-shell, which may be fish, so the PATH setup is a fixed `/bin/sh` script and the
/// agent and its arguments follow as words quoted once.
fn launch_line(path: &str, args: &[String]) -> String {
    let line = agent_command_line(path, args);
    match path.rsplit_once('/') {
        Some((dir, _)) if !dir.is_empty() => {
            format!("/bin/sh -c {} {line}", sh_quote(AGENT_PATH_SCRIPT))
        }
        _ => line,
    }
}

/// `$0` the agent by its path, `$@` its arguments.
const AGENT_PATH_SCRIPT: &str = r#"case ":$PATH:" in (*:"${0%/*}":*) ;; (*) PATH=${0%/*}${PATH:+:$PATH}; export PATH;; esac; exec "$0" "$@""#;

const PROMPT_TOO_LONG: &str = "The first message is too long to start a remote agent with. Shorten it, then send the rest in the agent terminal.";
const START_TOO_LONG: &str = "The folder path is too long for the command that starts the agent on this machine. Start the chat in a folder with a shorter path, or update tmux there.";

/// Removes the files copied to the host for a chat that did not start.
async fn remove_attachments(target: &SshTarget, id: &str, paths: &[String]) {
    if !paths.is_empty() {
        let script = r#"rm -rf "$HOME/.noyce/attachments/$1""#;
        let _ = run(target, script, &[id], CHECK_TIMEOUT).await;
    }
}

/// tmux sends a command to its server as one message of at most 16 KiB, which leaves 16,364
/// bytes for the command's words with a NUL after each (measured with tmux 3.2a and 3.4).
const TMUX_COMMAND_MAX: usize = 16_364;
/// tmux 1.8 and older (CentOS 7) take 2,048 bytes of words, measured the same way with 1.8.
/// tmux 1.9 changed the client's protocol.
const OLD_TMUX_COMMAND_MAX: usize = 2_048;

/// Most bytes of command words the host's tmux takes, from its `tmux -V` (`tmux 1.8`,
/// `tmux 3.4`, `tmux next-3.6`). An unknown version is taken as a current one.
fn tmux_command_max(version: Option<&str>) -> usize {
    let number = version
        .and_then(|v| v.split_whitespace().nth(1))
        .map(|v| v.trim_start_matches(|c: char| !c.is_ascii_digit()));
    let old = number
        .and_then(|v| {
            let (major, rest) = v.split_once('.')?;
            let minor: String = rest.chars().take_while(char::is_ascii_digit).collect();
            Some((major.parse::<u32>().ok()?, minor.parse::<u32>().ok()?))
        })
        .is_some_and(|version| version < (1, 9));
    if old {
        OLD_TMUX_COMMAND_MAX
    } else {
        TMUX_COMMAND_MAX
    }
}

/// The ssh command goes JSON-escaped into the pty host's launch variable and into the ssh
/// command line. Windows holds each to 32,767 characters; Linux holds one argument or variable
/// to 128 KiB, here and on the host (macOS allows more). The rest is left for the ssh program,
/// its options and a worktree folder in place of the project folder.
const WINDOWS_COMMAND_MAX: usize = 30_000;
const UNIX_COMMAND_MAX: usize = 120_000;
const SSH_COMMAND_MAX: usize = if cfg!(windows) {
    WINDOWS_COMMAND_MAX
} else {
    UNIX_COMMAND_MAX
};

/// Whether a chat started by `line` in `folder` fits what tmux takes (`tmux_max` bytes of
/// words) and an ssh command of at most `max` characters (escaped) holds.
fn start_fits(folder: &str, tmux: Option<&str>, line: &str, tmux_max: usize, max: usize) -> bool {
    let tmux_fits = tmux.is_none_or(|name| {
        // The launch script's tmux words.
        let words = [
            "new-session",
            "-A",
            "-s",
            name,
            line,
            ";",
            "set-option",
            "-t",
            name,
            "status",
            "off",
        ];
        words.iter().map(|word| word.len() + 1).sum::<usize>() <= tmux_max
    });
    let remote = remote_sh(&launch_script(), &[folder, tmux.unwrap_or(""), line]);
    let escaped: usize = remote
        .bytes()
        .map(|b| match b {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0c => 2,
            0..=0x1f => 6,
            _ => 1,
        })
        .sum();
    tmux_fits && escaped <= max
}

/// The agent line a chat starts with, and the first message to type once the agent is ready.
/// The message goes as the CLI's argument when the agent takes one and the start command still
/// `fits`; otherwise (many apostrophes, an old tmux) it is typed. `None` when even the line
/// without the message does not fit.
fn start_plan<'a>(
    agent: &RemoteAgent,
    path: &str,
    words: &[String],
    model: Option<&str>,
    prompt: Option<&'a str>,
    fits: impl Fn(&str) -> bool,
) -> Option<(String, Option<&'a str>)> {
    let line = |prompt| {
        let mut all = words.to_vec();
        all.extend(launch_words(agent, model, prompt));
        launch_line(path, &all)
    };
    let with = line(prompt);
    if fits(&with) {
        return Some((
            with,
            prompt.filter(|_| agent.first_message == FirstMessage::Typed),
        ));
    }
    let without = line(None);
    fits(&without).then_some((without, prompt))
}

/// The shell command line for a validated saved CLI profile run on a remote host. Never adds
/// permission-bypass flags; `validate` rejects them before this runs.
fn profile_command_line(profile: &noyce_adapters::generic_cli::Profile) -> String {
    let mut words = Vec::new();
    if !profile.env.is_empty() {
        words.push("env".to_owned());
        for (key, value) in &profile.env {
            words.push(format!("{key}={value}"));
        }
    }
    words.push(profile.command.clone());
    words.extend(profile.args.iter().cloned());
    let line = words
        .into_iter()
        .map(|word| sh_quote(&word))
        .collect::<Vec<_>>()
        .join(" ");
    let directory = profile.directory.replace('\\', "/");
    // Resolve symlinks too: a relative folder must still stay in this worktree.
    format!(
        "noyce_profile_root=$(pwd -P); cd {} && case \"$(pwd -P)/\" in \"$noyce_profile_root/\"*) {line};; *) printf '%s\\n' 'The profile working folder is outside the worktree.' >&2; exit 97;; esac",
        sh_quote(&format!("./{directory}"))
    )
}

/// Keeps an agent's exit result on its machine, independent of the SSH client's connection.
fn unattended_line(line: &str) -> String {
    let script = format!(
        "mkdir -p .noyce/automation || exit 1; : > .noyce/automation/REPORT.md; rm -f .noyce/automation/EXIT; ex=$(git rev-parse --git-path info/exclude 2>/dev/null); if [ -n \"$ex\" ]; then grep -qxF '.noyce/' \"$ex\" 2>/dev/null || printf '%s\\n' '.noyce/' >> \"$ex\"; fi; ({line}); code=$?; printf '%s\\n' \"$code\" > .noyce/automation/EXIT; exit \"$code\""
    );
    format!("sh -c {}", sh_quote(&script))
}

/// The agent's command line on the host, as shell words.
pub(crate) fn agent_command_line(path: &str, args: &[String]) -> String {
    std::iter::once(path)
        .chain(args.iter().map(String::as_str))
        .map(sh_quote)
        .collect::<Vec<_>>()
        .join(" ")
}

/// `ssh` arguments for the interactive agent terminal: a forced PTY, and no escape
/// character, so typing `~.` in the chat terminal cannot drop the connection.
pub(crate) fn interactive_args(target: &SshTarget, remote: String) -> Vec<String> {
    let mut args = vec!["-t".to_owned(), "-e".to_owned(), "none".to_owned()];
    args.extend(build_ssh_args(target));
    args.push(remote);
    args
}

/// How the chat's workspace is written: `ssh://user@host:port/folder`. It is not a local
/// path, so local file tools find nothing there instead of showing another folder.
pub(crate) fn workspace_label(target: &SshTarget, folder: &str) -> String {
    let port = target
        .port
        .filter(|port| *port != 22)
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    let folder = if folder.starts_with('/') {
        folder.to_owned()
    } else {
        format!("/{folder}")
    };
    format!("ssh://{}{port}{folder}", crate::ssh::destination(target))
}

fn install_hint(executable: &str, host: &str) -> String {
    let how = if AGENTS.iter().any(|agent| agent.cli == executable) {
        format!("with `{}`", agent_setup(executable).install)
    } else {
        "by following its install guide".to_owned()
    };
    format!(
        "{executable} was not found on {host}. Noyce looks on the PATH of a login shell there and in the folders installers use (~/.local/bin, the default nvm Node folder and others). Install it on {host} {how}, then press Test in Devices and start the chat again."
    )
}

fn tmux_missing(host: &str) -> String {
    format!(
        "tmux is not installed on {host}, so the agent would stop when Noyce closes or the network drops. Install tmux on {host} (for example `sudo apt install tmux` or `brew install tmux`) and start again, or start without tmux: the agent then runs only while this connection stays open."
    )
}

pub(crate) fn valid_rel_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\0')
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

// ---------------------------------------------------------------------------------------
// Running ssh.
// ---------------------------------------------------------------------------------------

#[derive(Debug)]
pub(crate) enum RunError {
    /// No ssh client on this computer.
    Missing,
    /// The connection itself failed (ssh exit 255): code and plain message.
    Connection(&'static str, String),
    /// The remote command failed with this exit code and stderr.
    Remote(i32, String),
}

impl RunError {
    pub(crate) fn reply(&self) -> Value {
        match self {
            Self::Missing => {
                json!({"type": "error", "code": "ssh_missing", "message": SSH_MISSING})
            }
            Self::Connection(code, message) => {
                json!({"type": "error", "code": code, "message": message})
            }
            Self::Remote(_, stderr) => json!({
                "type": "error",
                "code": "remote_failed",
                "message": format!("The command failed on the remote host: {}", last_line(stderr)),
            }),
        }
    }
}

fn last_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or("no error text")
        .chars()
        .take(240)
        .collect()
}

/// Runs one remote script over ssh and returns its stdout.
async fn run(
    target: &SshTarget,
    script: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<String, RunError> {
    let ran = run_raw(target, script, args, None, timeout).await?;
    match ran.code {
        0 => Ok(String::from_utf8_lossy(&ran.stdout).into_owned()),
        code => Err(RunError::Remote(code, ran.stderr)),
    }
}

/// What a remote script printed and how it exited.
#[derive(Debug)]
pub(crate) struct Ran {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

/// `ssh` options that share one connection between the short commands Noyce runs on a
/// host (git status, file reads, checks), so dozens of them stay fast. The interactive agent
/// and terminal connections do not use it, so one dropping does not take the others with it.
/// The socket lives in Noyce's folder; Windows OpenSSH has no multiplexing.
pub(crate) fn mux_args() -> Vec<String> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    let dir = DIR.get_or_init(|| {
        if cfg!(windows) {
            return None;
        }
        let dir = noyce_platform::noyce_home().join("ssh-mux");
        // A Unix socket path holds about 104 bytes; `%C` adds 41.
        if dir.as_os_str().len() > 60 || std::fs::create_dir_all(&dir).is_err() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        Some(dir)
    });
    dir.as_ref().map_or_else(Vec::new, |dir| mux_options(dir))
}

pub(crate) fn mux_options(dir: &Path) -> Vec<String> {
    vec![
        "-o".to_owned(),
        "ControlMaster=auto".to_owned(),
        "-o".to_owned(),
        format!("ControlPath={}/%C", dir.display()),
        "-o".to_owned(),
        "ControlPersist=60".to_owned(),
    ]
}

/// Most bytes of standard output one remote command may return (file reads, diffs).
const MAX_REMOTE_STDOUT: usize = 64 * 1024 * 1024;
/// Most bytes of error output kept from one remote command; the rest is read and dropped.
const MAX_REMOTE_STDERR: usize = 256 * 1024;

/// Why [`run_piped`] stopped.
#[derive(Debug)]
pub(crate) enum PipeError {
    /// Starting the program or reading its output failed.
    Io(std::io::Error),
    /// Standard output passed its cap; the program was stopped.
    TooLarge,
}

/// What a piped run produced.
#[derive(Debug)]
pub(crate) struct PipedOutput {
    pub status: std::process::ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Reads `reader` to its end, keeping at most `max` bytes. Past `max`, `stop` ends the read
/// with [`PipeError::TooLarge`]; otherwise the rest is read and dropped so the writer never
/// blocks on a full pipe.
async fn collect_capped<R: tokio::io::AsyncRead + Unpin>(
    reader: Option<R>,
    max: usize,
    stop: bool,
) -> Result<Vec<u8>, PipeError> {
    use tokio::io::AsyncReadExt as _;
    let mut out = Vec::new();
    let Some(mut reader) = reader else {
        return Ok(out);
    };
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).await.map_err(PipeError::Io)?;
        if n == 0 {
            return Ok(out);
        }
        let room = max.saturating_sub(out.len());
        if n > room {
            if stop {
                return Err(PipeError::TooLarge);
            }
            out.extend_from_slice(&buf[..room]);
        } else {
            out.extend_from_slice(&buf[..n]);
        }
    }
}

/// Starts `command` with piped output, writes `stdin` while reading stdout and stderr at the
/// same time (a program that prints a lot before it reads its input can't deadlock), and
/// keeps at most `max_stdout` and `max_stderr` bytes. The child is killed when this future is
/// dropped, so a caller's time limit also stops it.
pub(crate) async fn run_piped(
    mut command: tokio::process::Command,
    stdin: Option<Vec<u8>>,
    max_stdout: usize,
    max_stderr: usize,
) -> Result<PipedOutput, PipeError> {
    use tokio::io::AsyncWriteExt as _;
    command
        .stdin(if stdin.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(PipeError::Io)?;
    let input = child.stdin.take();
    let feed = async move {
        if let (Some(bytes), Some(mut pipe)) = (stdin, input) {
            // A program may exit without reading all of its input; its exit code says how it went.
            match pipe.write_all(&bytes).await {
                Ok(()) => {
                    let _ = pipe.shutdown().await;
                }
                Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {}
                Err(error) => return Err(PipeError::Io(error)),
            }
        }
        Ok(())
    };
    let (_, stdout, stderr) = tokio::try_join!(
        feed,
        collect_capped(child.stdout.take(), max_stdout, true),
        collect_capped(child.stderr.take(), max_stderr, false),
    )?;
    let status = child.wait().await.map_err(PipeError::Io)?;
    Ok(PipedOutput {
        status,
        stdout,
        stderr,
    })
}

/// Runs one remote script over the shared connection, feeding it `stdin`, and returns its
/// raw output. Only a failed connection is an error; the script's own exit code is in `Ran`.
pub(crate) async fn run_raw(
    target: &SshTarget,
    script: &str,
    args: &[&str],
    stdin: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<Ran, RunError> {
    let Some(program) = ssh_program() else {
        return Err(RunError::Missing);
    };
    let mut ssh_args = mux_args();
    ssh_args.extend(build_ssh_args(target));
    ssh_args.push(remote_sh(script, args));
    let mut command = std::process::Command::new(program);
    command.args(&ssh_args);
    hide_window(&mut command);
    // `run_piped` sets up the pipes; dropping the run (time limit, cancelled request) stops ssh.
    let command = tokio::process::Command::from(command);
    let work = run_piped(command, stdin, MAX_REMOTE_STDOUT, MAX_REMOTE_STDERR);
    let output = match tokio::time::timeout(timeout, work).await {
        Ok(Ok(output)) => output,
        Ok(Err(PipeError::TooLarge)) => {
            return Err(RunError::Connection(
                "output_too_large",
                format!(
                    "{} sent more than {} MiB of output for one command, so Noyce stopped it. Open a smaller file or folder, or run the command in a terminal on that machine.",
                    label(target),
                    MAX_REMOTE_STDOUT / (1024 * 1024)
                ),
            ));
        }
        Ok(Err(PipeError::Io(error))) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(RunError::Missing);
        }
        Ok(Err(PipeError::Io(error))) => {
            return Err(RunError::Connection(
                "ssh_failed",
                format!(
                    "Noyce could not run ssh ({error}). Check that the OpenSSH client is installed, then try again."
                ),
            ));
        }
        Err(_) => {
            return Err(RunError::Connection(
                "unreachable",
                format!(
                    "{} did not answer within {} seconds. Check that the machine is on and your network or VPN works, then try again.",
                    label(target),
                    timeout.as_secs()
                ),
            ));
        }
    };
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    match output.status.code() {
        Some(255) | None => {
            let (code, message) = classify(target, &stderr);
            Err(RunError::Connection(code, message))
        }
        Some(code) => Ok(Ran {
            code,
            stdout: output.stdout,
            stderr,
        }),
    }
}

// ---------------------------------------------------------------------------------------
// Stored state: last checks and remote chats.
// ---------------------------------------------------------------------------------------

/// A check as the console reads it: what was found plus each agent's setup state and commands.
pub(crate) fn check_view(check: &TargetCheck) -> Value {
    let mut view = serde_json::to_value(check).unwrap_or_else(|_| json!({}));
    if check.reachable {
        view["setup"] = Value::Array(setup_rows(check));
    }
    view
}

/// Whether a new chat may start on a target, from its last Test (`None`: never tested): the
/// agents Noyce can start there, by app id, and otherwise why not in plain words. The console
/// shows this as it is; `launch` still looks again right before starting.
pub(crate) fn launch_view(check: Option<&TargetCheck>) -> Value {
    let usable = check.filter(|c| c.reachable && c.folder_exists);
    let signed_out = |c: &TargetCheck, a: &RemoteAgent| c.signed_in(a.cli) == Some("no");
    // Agents signed in there (or with no sign-in check) first, so a new chat starts with one.
    let mut found: Vec<&RemoteAgent> = usable
        .map(|c| {
            AGENTS
                .iter()
                .filter(|a| c.agent_path(a.cli).is_some())
                .collect()
        })
        .unwrap_or_default();
    if let Some(c) = usable {
        found.sort_by_key(|a| signed_out(c, a));
    }
    let agents: Vec<&str> = found.iter().map(|a| a.id).collect();
    let not_signed_in: Vec<&str> = usable
        .map(|c| {
            found
                .iter()
                .filter(|a| signed_out(c, a))
                .map(|a| a.id)
                .collect()
        })
        .unwrap_or_default();
    let blocked = match check {
        None => Some("Not tested yet. Press Test in Settings, Machines."),
        Some(c) if !c.reachable => {
            Some("Offline at the last Test. Press Test in Settings, Machines once it is back.")
        }
        Some(c) if !c.folder_exists => {
            Some("Its project folder was not found. Edit the machine in Settings, Machines.")
        }
        Some(_) if agents.is_empty() => {
            Some("No supported agent was found there. Install one, then press Test.")
        }
        Some(_) => None,
    };
    json!({"agents": agents, "signed_out": not_signed_in, "blocked": blocked})
}

pub(crate) fn load_checks(db: &Database) -> BTreeMap<String, TargetCheck> {
    db.conn_query_pref(CHECKS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_check(db: &Database, target_id: &str, check: &TargetCheck) {
    let mut checks = load_checks(db);
    checks.insert(target_id.to_owned(), check.clone());
    if let Ok(raw) = serde_json::to_string(&checks) {
        let _ = db.conn_execute_pref(CHECKS_KEY, &raw);
    }
}

/// Drops a target's last check (it was edited or deleted).
pub(crate) fn forget_check(db: &Database, target_id: &str) {
    let mut checks = load_checks(db);
    if checks.remove(target_id).is_some()
        && let Ok(raw) = serde_json::to_string(&checks)
    {
        let _ = db.conn_execute_pref(CHECKS_KEY, &raw);
    }
}

/// A worktree Noyce made on a remote host for one chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RemoteWorktree {
    pub path: String,
    pub branch: String,
    pub base_commit: String,
    pub repo: String,
    /// Branch the worktree was cut from, the merge target.
    #[serde(default)]
    pub base_branch: String,
}

/// One chat whose agent runs on an SSH target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RemoteSession {
    pub session_id: String,
    pub target_id: String,
    pub agent: String,
    /// Where the agent runs on the host (the worktree when there is one).
    pub folder: String,
    /// tmux session name; `None` when it runs only while connected.
    pub tmux: Option<String>,
    #[serde(default)]
    pub worktree: Option<RemoteWorktree>,
    pub title: String,
    pub started_at: String,
    /// When the current ssh client was started.
    pub attached_at: String,
    /// `connected`, `reconnecting`, `detached`, `disconnected` or `ended`.
    pub state: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub attempts: u32,
}

/// The folder whose project trust covers a hosted SSH chat: for a chat in a worktree Noyce cut
/// (under `~/.noyce/worktrees`, outside the repository), the repository's; else its own.
pub(crate) fn trust_folder(db: &Database, session_id: &str, workspace: &str) -> String {
    load_sessions(db)
        .into_iter()
        .find(|session| session.session_id == session_id)
        .and_then(|session| {
            let repo = session.worktree?.repo;
            let machine = workspace.strip_suffix(&session.folder)?;
            Some(format!("{machine}{repo}"))
        })
        .unwrap_or_else(|| workspace.to_owned())
}

/// Every chat this computer runs on an SSH machine, as saved.
pub(crate) fn load_sessions(db: &Database) -> Vec<RemoteSession> {
    db.conn_query_pref(SESSIONS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Which machine each remote chat runs on and how its connection stands, for the chat list.
pub(crate) fn session_summaries(db: &Database) -> Vec<Value> {
    load_sessions(db)
        .into_iter()
        .map(|s| json!({"session_id": s.session_id, "target_id": s.target_id, "state": s.state}))
        .collect()
}

/// How many chats on `target_id` have not ended: changing which machine the target names would
/// silently move them to another computer.
pub(crate) fn open_chats_on(db: &Database, target_id: &str) -> usize {
    load_sessions(db)
        .iter()
        .filter(|s| s.target_id == target_id && s.state != "ended")
        .count()
}

fn store_sessions(db: &Database, sessions: &[RemoteSession]) -> Result<(), String> {
    let raw = serde_json::to_string(sessions).map_err(|e| e.to_string())?;
    db.conn_execute_pref(SESSIONS_KEY, &raw)
        .map_err(|e| e.to_string())
}

pub(crate) async fn find_session(
    db: &AsyncMutex<Database>,
    id: &str,
) -> Option<(RemoteSession, Option<SshTarget>)> {
    let guard = db.lock().await;
    let session = load_sessions(&guard)
        .into_iter()
        .find(|s| s.session_id == id)?;
    let target = load_targets(&guard)
        .into_iter()
        .find(|t| t.id == session.target_id);
    Some((session, target))
}

/// Remote chats that have a worktree on their host, each with its saved target.
pub(crate) async fn worktree_sessions(
    db: &AsyncMutex<Database>,
) -> Vec<(RemoteSession, Option<SshTarget>)> {
    let guard = db.lock().await;
    let targets = load_targets(&guard);
    load_sessions(&guard)
        .into_iter()
        .filter(|s| s.worktree.is_some())
        .map(|s| {
            let target = targets.iter().find(|t| t.id == s.target_id).cloned();
            (s, target)
        })
        .collect()
}

pub(crate) async fn update_session(
    db: &AsyncMutex<Database>,
    id: &str,
    change: impl FnOnce(&mut RemoteSession),
) {
    let guard = db.lock().await;
    let mut sessions = load_sessions(&guard);
    if let Some(session) = sessions.iter_mut().find(|s| s.session_id == id) {
        change(session);
        if let Err(error) = store_sessions(&guard, &sessions) {
            tracing::warn!(%error, "could not save a remote chat");
        }
    }
}

/// The remote chat record, for the session changes list.
/// `request` is the session changes request: `path`, and for one file `context` (lines of
/// unchanged text around each change) and `old_path` (its name before a rename).
pub(crate) async fn changes_for(db: &Db, session_id: &str, request: &Value) -> Option<Value> {
    let (session, target) = find_session(db, session_id).await?;
    let Some(target) = target else {
        return Some(
            json!({"type": "error", "message": "This chat ran on an SSH target that was removed from Devices, so its changes cannot be read."}),
        );
    };
    Some(remote_changes(&target, &session, &ChangesQuery::from_request(request)).await)
}

/// Largest `context` the diff pane may ask for, as for a local chat.
const MAX_DIFF_CONTEXT: u64 = 1_000_000;

/// What one remote changes request reads.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ChangesQuery<'a> {
    pub path: Option<&'a str>,
    pub context: Option<u64>,
    pub old_path: Option<&'a str>,
}

impl<'a> ChangesQuery<'a> {
    pub(crate) fn from_request(request: &'a Value) -> Self {
        let path = request.get("path").and_then(Value::as_str);
        Self {
            path,
            // Context and the old name only describe one file's diff.
            context: request
                .get("context")
                .and_then(Value::as_u64)
                .filter(|_| path.is_some())
                .map(|lines| lines.min(MAX_DIFF_CONTEXT)),
            old_path: request
                .get("old_path")
                .and_then(Value::as_str)
                .filter(|old| path.is_some_and(|path| path != *old)),
        }
    }

    /// The script's `$3`, `$4` and `$5`; `None` when a path would leave the repository.
    pub(crate) fn script_args(&self) -> Option<[String; 3]> {
        if self.path.is_some_and(|p| !valid_rel_path(p))
            || self.old_path.is_some_and(|p| !valid_rel_path(p))
        {
            return None;
        }
        Some([
            self.path.unwrap_or_default().to_owned(),
            self.context.map(|n| n.to_string()).unwrap_or_default(),
            self.old_path.unwrap_or_default().to_owned(),
        ])
    }
}

// ---------------------------------------------------------------------------------------
// Commands.
// ---------------------------------------------------------------------------------------

pub(crate) async fn remote_command(db: &Db, request: &Value) -> Value {
    let kind = request.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "ssh_check" => {
            let Some(target) = target_from(db, request).await else {
                return no_target();
            };
            let check = run_check(&target).await;
            save_check(&*db.lock().await, &target.id, &check);
            json!({"type": "ssh_check", "target_id": target.id, "check": check_view(&check)})
        }
        "ssh_launch" => launch(db, request).await,
        "ssh_clone" => clone_repo(db, request).await,
        "ssh_machine_terminal" | "ssh_machine_terminal_close" => {
            let Some(target) = target_from(db, request).await else {
                return no_target();
            };
            machine_terminal(&target, kind == "ssh_machine_terminal_close").await
        }
        "ssh_session" => {
            let Some(id) = request.get("session_id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Choose a chat first."});
            };
            resume_watchers(db).await;
            match find_session(db, id).await {
                Some((session, target)) => {
                    let connected = noyce_pty::load_session_record(id)
                        .is_ok_and(|record| noyce_pty::is_pid_alive(record.host_pid));
                    json!({
                        "type": "ssh_session",
                        "session_id": id,
                        "resumable": remote_agent(&session.agent).is_some_and(|a| !a.resume.is_empty()),
                        "agent_name": remote_agent(&session.agent).map(|a| a.name),
                        "session": session,
                        "host": target.as_ref().map(crate::ssh::machine_name),
                        "client_running": connected,
                    })
                }
                None => json!({"type": "ssh_session", "session_id": id, "session": null}),
            }
        }
        "ssh_sessions" => {
            let Some(target) = target_from(db, request).await else {
                return no_target();
            };
            let saved: Vec<RemoteSession> = load_sessions(&*db.lock().await)
                .into_iter()
                .filter(|s| s.target_id == target.id)
                .collect();
            match run(&target, LIST_SCRIPT, &[], CHECK_TIMEOUT).await {
                Ok(stdout) => {
                    let Some(running) = parse_tmux_list(&stdout) else {
                        return json!({"type": "ssh_sessions", "target_id": target.id, "tmux": false, "sessions": []});
                    };
                    let sessions: Vec<Value> = running
                        .into_iter()
                        .filter_map(|tmux| {
                            let id = session_of_tmux(&tmux.name)?.to_owned();
                            let chat = saved.iter().find(|s| s.session_id == id);
                            Some(json!({
                                "name": tmux.name,
                                "session_id": id,
                                "created": tmux.created,
                                "attached": tmux.attached,
                                "title": chat.map(|c| c.title.clone()),
                                "state": chat.map(|c| c.state.clone()),
                                "known": chat.is_some(),
                            }))
                        })
                        .collect();
                    json!({"type": "ssh_sessions", "target_id": target.id, "tmux": true, "sessions": sessions})
                }
                Err(error) => error.reply(),
            }
        }
        "ssh_reattach" => {
            let Some(id) = request.get("session_id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Choose a chat first."});
            };
            reattach(db, id).await
        }
        "ssh_resume" => {
            let Some(id) = request.get("session_id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Choose a chat first."});
            };
            resume(db, id, None).await
        }
        "ssh_detach" => {
            let Some(id) = request.get("session_id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Choose a chat first."});
            };
            let Some((session, _)) = find_session(db, id).await else {
                return not_remote();
            };
            if session.tmux.is_none() {
                return json!({"type": "error", "message": "This agent runs without tmux, so detaching would stop it. Use End to stop it."});
            }
            update_session(db, id, |s| {
                s.state = "detached".into();
                s.note = None;
            })
            .await;
            stop_client(id).await;
            json!({"type": "ssh_detached", "session_id": id})
        }
        "ssh_end" => {
            let Some(id) = request.get("session_id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Choose a chat first."});
            };
            end(db, id).await
        }
        "ssh_folders" => {
            let Some(target) = target_from(db, request).await else {
                return no_target();
            };
            let path = request.get("path").and_then(Value::as_str).map(str::trim);
            let path = path.filter(|it| !it.is_empty()).unwrap_or("~");
            match run(&target, FOLDERS_SCRIPT, &[path], CHECK_TIMEOUT).await {
                Ok(stdout) => parse_folders(&stdout),
                Err(RunError::Remote(97, _)) => {
                    json!({"type": "error", "message": format!("The folder {path} was not found on {}.", label(&target))})
                }
                Err(error) => error.reply(),
            }
        }
        "ssh_worktrees" => {
            let Some(target) = target_from(db, request).await else {
                return no_target();
            };
            match run(
                &target,
                &worktree_list_script(),
                &[&target.cwd],
                CHECK_TIMEOUT,
            )
            .await
            {
                Ok(stdout) => {
                    json!({"type": "ssh_worktrees", "target_id": target.id, "worktrees": parse_worktrees(&stdout)})
                }
                Err(RunError::Remote(90, _)) => {
                    json!({"type": "ssh_worktrees", "target_id": target.id, "worktrees": [], "note": format!("{} is not a git repository, so it has no worktrees.", target.cwd)})
                }
                Err(RunError::Remote(97, _)) => {
                    json!({"type": "error", "message": format!("The folder {} was not found on {}. Change the project folder for this target.", target.cwd, label(&target))})
                }
                Err(error) => error.reply(),
            }
        }
        "ssh_worktree_remove" => remove_worktree(db, request).await,
        _ => json!({"type": "error", "message": "Unsupported SSH command."}),
    }
}

fn no_target() -> Value {
    json!({"type": "error", "message": "That SSH target was not found. Add it again in Devices."})
}

fn not_remote() -> Value {
    json!({"type": "error", "message": "This chat does not run on an SSH target."})
}

async fn target_from(db: &Db, request: &Value) -> Option<SshTarget> {
    let id = request.get("target_id").and_then(Value::as_str)?;
    load_targets(&*db.lock().await)
        .into_iter()
        .find(|t| t.id == id)
}

/// Connects and reports what the host has: agents, tmux, git and the project folder.
pub(crate) async fn run_check(target: &SshTarget) -> TargetCheck {
    let now = chrono::Utc::now().to_rfc3339();
    let failed = |code: &str, message: String| TargetCheck {
        reachable: false,
        checked_at: now.clone(),
        error_code: Some(code.to_owned()),
        error: Some(message),
        ..TargetCheck::default()
    };
    match run(target, &check_script(), &[&target.cwd], CHECK_TIMEOUT).await {
        Ok(stdout) => parse_check(&stdout, &now).unwrap_or_else(|| {
            failed(
                "ssh_failed",
                format!(
                    "{} answered, but the checks did not run. Noyce needs a POSIX `sh` on that machine.",
                    label(target)
                ),
            )
        }),
        Err(RunError::Missing) => failed("ssh_missing", SSH_MISSING.to_owned()),
        Err(RunError::Connection(code, message)) => failed(code, message),
        Err(RunError::Remote(code, stderr)) => failed(
            "ssh_failed",
            format!(
                "{} answered, but the checks failed (exit {code}): {}",
                label(target),
                last_line(&stderr)
            ),
        ),
    }
}

fn refuse(code: &str, message: impl Into<String>) -> Value {
    json!({"type": "error", "code": code, "message": message.into()})
}

/// Clones (or updates) a repository into `~/noyce/repos/<host>/<owner>/<name>` on a machine
/// over SSH, with the GitHub, GitLab or Bitbucket sign-in on this computer handed to git for that
/// one command only: it goes over stdin, never into argv, the remote URL or a file there.
async fn clone_repo(db: &Db, request: &Value) -> Value {
    let Some(target) = target_from(db, request).await else {
        return no_target();
    };
    let host = label(&target);
    let Some(url) = request.get("clone_url").and_then(Value::as_str) else {
        return refuse("bad_url", "Choose a repository first.");
    };
    let url = url.trim();
    let segments = match crate::repo_prep::parse_clone_url(url, false) {
        Ok(segments) => segments,
        Err(message) => return refuse("bad_url", message),
    };
    let branch = request
        .get("branch")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|b| !b.is_empty());
    if branch.is_some_and(|b| {
        b.starts_with('-')
            || b.len() > 200
            || b.chars().any(|c| c.is_control() || c.is_whitespace())
    }) {
        return refuse("bad_branch", "That branch name is not valid.");
    }
    let cred = match request
        .get("provider")
        .and_then(Value::as_str)
        .and_then(crate::connections::Provider::parse)
    {
        Some(provider) => {
            let profile = match db.lock().await.active_profile_id() {
                Ok(profile) => profile,
                Err(_) => return refuse("profile", "Noyce could not read the active profile."),
            };
            match crate::repo_list::resolve_source(
                db,
                &profile,
                provider,
                &crate::connections::Endpoints::live(),
            )
            .await
            {
                Ok(source) if crate::repo_list::url_matches_host(url, &source.git_host) => {
                    crate::repo_list::git_credential(&source).await
                }
                Ok(_) | Err(_) => None,
            }
        }
        None => None,
    };
    // Only https clones take a token; ssh addresses use the machine's own keys.
    let cred = cred.filter(|c| {
        url.to_ascii_lowercase()
            .strip_prefix("https://")
            .is_some_and(|rest| {
                rest.split('/')
                    .next()
                    .unwrap_or_default()
                    .eq_ignore_ascii_case(&c.host)
            })
    });
    let dest = format!("~/noyce/repos/{}", segments.join("/"));
    let (user, stdin) = match &cred {
        Some(c) => (
            c.username.clone(),
            Some(format!("{}\n", c.token).into_bytes()),
        ),
        None => (String::new(), None),
    };
    let ran = run_raw(
        &target,
        &clone_script(),
        &[&dest, url, branch.unwrap_or(""), &user],
        stdin,
        Duration::from_secs(15 * 60),
    )
    .await;
    match ran {
        Ok(ran) if ran.code == 0 => {
            let folder = String::from_utf8_lossy(&ran.stdout).trim().to_owned();
            // The folder a phone may start the chat in, whether it was cloned or updated.
            remember_clone(&*db.lock().await, &workspace_label(&target, &folder));
            json!({"type": "ssh_cloned", "target_id": target.id, "folder": folder})
        }
        Ok(ran) => {
            let tail: String = ran
                .stderr
                .trim()
                .lines()
                .last()
                .unwrap_or_default()
                .chars()
                .take(300)
                .collect();
            let message = match ran.code {
                90 => format!(
                    "Git is not installed on {host}. Install it there (for example `sudo apt install git`), then try again."
                ),
                91 => format!(
                    "{host} could not clone the repository: {tail}. Check that this sign-in can read it, or that {host} can reach the Git host."
                ),
                92 => format!("{host} could not update its copy of the repository: {tail}."),
                93 => {
                    format!("The branch was not found on {host}'s copy of the repository: {tail}.")
                }
                _ => format!("Cloning on {host} stopped: {tail}."),
            };
            refuse("clone_failed", message)
        }
        Err(RunError::Missing) => refuse("ssh_missing", SSH_MISSING),
        Err(RunError::Connection(code, message)) => refuse(code, message),
        Err(RunError::Remote(_, stderr)) => refuse("clone_failed", stderr),
    }
}

/// `$1` destination, `$2` clone URL, `$3` branch or empty, `$4` git username or empty; the token,
/// when there is one, is the first line of stdin. Prints the folder.
fn clone_script() -> String {
    format!(
        r#"{RESOLVE_DIR}
command -v git >/dev/null 2>&1 || exit 90
NOYCE_GIT_USER=$4; NOYCE_GIT_TOKEN=
[ -n "$4" ] && IFS= read -r NOYCE_GIT_TOKEN
export NOYCE_GIT_USER NOYCE_GIT_TOKEN GIT_TERMINAL_PROMPT=0
g() {{
  if [ -n "$NOYCE_GIT_TOKEN" ]; then
    git -c credential.helper= -c 'credential.helper=!f() {{ echo "username=$NOYCE_GIT_USER"; echo "password=$NOYCE_GIT_TOKEN"; }}; f' "$@"
  else git "$@"; fi
}}
if [ -d "$d/.git" ]; then
  g -C "$d" fetch -q origin 1>&2 || exit 92
else
  mkdir -p "$(dirname "$d")" || exit 91
  g clone -q "$2" "$d" 1>&2 || exit 91
fi
if [ -n "$3" ]; then
  git -C "$d" checkout -q "$3" 1>&2 2>/dev/null || git -C "$d" checkout -q -b "$3" "origin/$3" 1>&2 || exit 93
fi
printf '%s
' "$d""#
    )
}

const CLONES_KEY: &str = "ssh_cloned_folders";

/// Folders Noyce cloned or updated on SSH machines, as `ssh://` labels: known projects, so a
/// phone may start a chat there (`remote_scope::known_folders`).
pub(crate) fn clone_folders(db: &Database) -> Vec<String> {
    db.conn_query_pref(CLONES_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn remember_clone(db: &Database, label: &str) {
    let mut folders = clone_folders(db);
    if folders.iter().any(|folder| folder == label) {
        return;
    }
    folders.push(label.to_owned());
    if let Ok(json) = serde_json::to_string(&folders)
        && db.conn_execute_pref(CLONES_KEY, &json).is_err()
    {
        tracing::warn!("could not note a folder Noyce cloned on an SSH machine");
    }
}

pub(crate) async fn launch(db: &Db, request: &Value) -> Value {
    launch_in(db, request, None).await
}

/// A folder made for one step of Jake's, and what its agent may do there. Only Noyce itself says
/// this, never a request.
pub(crate) struct Given<'a> {
    pub(crate) tree: &'a crate::worktree_session::WorktreeRecord,
    /// See `noyce_pty::unattended_args`.
    pub(crate) access: &'a str,
    /// The agent goes on in the conversation it had in this folder, when it can.
    pub(crate) again: bool,
}

impl Given<'_> {
    /// What goes before the model and the first message.
    pub(crate) fn words(&self, agent: &RemoteAgent) -> Vec<String> {
        let again = agent.resume.iter().filter(|_| self.again);
        let mut words: Vec<String> = again.map(|it| (*it).to_owned()).collect();
        words.extend(noyce_pty::unattended_args(agent.id, self.access));
        words
    }
}

pub(crate) async fn launch_in(db: &Db, request: &Value, given: Option<Given<'_>>) -> Value {
    let Some(mut target) = target_from(db, request).await else {
        return no_target();
    };
    // A chat can start in another folder on the machine (a repository Noyce cloned there).
    if let Some(folder) = request
        .get("folder")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|f| !f.is_empty())
    {
        if folder.len() > 1024 || folder.starts_with('-') || folder.chars().any(char::is_control) {
            return refuse("bad_folder", "That folder name is not valid.");
        }
        folder.clone_into(&mut target.cwd);
    }
    if let Some(given) = &given {
        given.tree.cwd.clone_into(&mut target.cwd);
    }
    let host = label(&target);
    let wanted = request
        .get("agent")
        .and_then(Value::as_str)
        .unwrap_or("claude-code");
    let profile_id = wanted.strip_prefix("cli:").or_else(|| {
        wanted
            .strip_prefix("generic-cli:")
            .filter(|id| id.starts_with("plugin:"))
    });
    let (agent, custom_profile) = if let Some(profile_id) = profile_id {
        let loaded = {
            let guard = db.lock().await;
            crate::api::generic_cli::load(&guard, Some(profile_id))
        };
        let profile = match loaded {
            Ok(profile) => profile,
            Err(message) => return refuse("profile_missing", message),
        };
        if let Err(message) = crate::api::generic_cli::validate(&profile) {
            return refuse("bad_profile", message);
        }
        if noyce_core::acp::speaks(&profile.command, &profile.args) {
            return refuse(
                "acp_here_only",
                format!(
                    "{} speaks the Agent Client Protocol, which Noyce uses on this computer and in WSL, not over SSH. For {host}, add an agent whose command leaves the acp part out: it then runs there in its own terminal.",
                    profile.name
                ),
            );
        }
        if crate::api::generic_cli::is_windows_program(&profile.command) {
            return refuse(
                "windows_program",
                format!(
                    "This CLI profile points at a Windows program ({}), which cannot run on {host}. Create a profile with a POSIX command or full Linux path.",
                    profile.command
                ),
            );
        }
        (None, Some(profile))
    } else if let Some(agent) = remote_agent(wanted) {
        (Some(agent), None)
    } else if let Some(program) = wanted
        .strip_prefix("generic-cli:")
        .filter(|program| noyce_core::agent_cli::valid_terminal_program(program))
    {
        (
            None,
            Some(noyce_adapters::generic_cli::Profile {
                name: program.to_owned(),
                command: program.to_owned(),
                ..Default::default()
            }),
        )
    } else {
        return refuse(
            "agent_unsupported",
            "Noyce does not know how to start that agent on a remote host. Pick another agent in the message box.",
        );
    };
    let agent_id = agent.map_or(wanted, |a| a.id);
    let agent_name = agent
        .map(|a| a.name)
        .or_else(|| custom_profile.as_ref().map(|p| p.name.as_str()))
        .unwrap_or(wanted);
    let persistent = request
        .get("persistent")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let isolate = request
        .get("worktree")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // A scheduled task's run: nobody watches it, so it needs a signed-in agent and never gets
    // more than the project's trust allows a run on this computer.
    let unattended = request
        .get("unattended")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let model = request
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|m| !m.is_empty());
    let effort = request.get("effort").and_then(Value::as_str);
    if effort.is_some_and(|effort| !noyce_core::effort::supports(agent_id, None, effort)) {
        return refuse(
            "bad_effort",
            "That agent and model do not support the selected effort.",
        );
    }
    if model.is_some_and(|m| m.starts_with('-') || m.len() > 120 || m.chars().any(char::is_control))
    {
        return refuse("bad_model", "That model name is not valid.");
    }
    let model = if agent.is_some_and(|a| a.model_flag) {
        match crate::model_catalog::ssh_launch_model(&target, agent_id, model).await {
            Ok(model) => model,
            Err(message) => return refuse("bad_model", message),
        }
    } else {
        None
    };
    let model = model.as_deref();
    let prompt = request
        .get("prompt")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty());
    if prompt.is_some_and(|p| p.len() > 16_000 || p.contains('\0')) {
        return refuse("bad_prompt", PROMPT_TOO_LONG);
    }

    // Always look again right before starting: the agent, tmux and the folder must be there.
    let check = run_check(&target).await;
    save_check(&*db.lock().await, &target.id, &check);
    if !check.reachable {
        return refuse(
            check.error_code.as_deref().unwrap_or("ssh_failed"),
            check.error.clone().unwrap_or_default(),
        );
    }
    let folder = check.folder.clone().unwrap_or_else(|| target.cwd.clone());
    if !check.folder_exists {
        return refuse(
            "folder_missing",
            format!(
                "The folder {folder} does not exist on {host}. Create it there, or change the project folder of this target in Devices."
            ),
        );
    }
    let agent_path = if let Some(agent) = agent {
        let Some(path) = check.agent_path(agent.cli).map(str::to_owned) else {
            return refuse("agent_missing", install_hint(agent.cli, &host));
        };
        if unattended && let Err(why) = agent_there(&check, agent.cli, &host) {
            return refuse("signed_out", why);
        }
        path
    } else {
        String::new()
    };
    if persistent && check.tmux.is_none() {
        return refuse("tmux_missing", tmux_missing(&host));
    }
    // A scheduled task's folder that is in no git repository is worked in directly.
    let isolate = isolate && !(request["or_in_folder"] == true && check.plain_folder);
    if isolate && !check.git_repo {
        return refuse(
            "not_git",
            format!(
                "{folder} on {host} is not a git repository, so Noyce cannot make a worktree there. Start without Isolate in worktree, or run `git init` there first."
            ),
        );
    }

    let stamp = chrono::Utc::now();
    let id = format!("ssh-{}", crate::unique_id::unique_nanos());
    // Attached files go to the host first, so the first message can name them there.
    let attachments = request
        .get("attachments")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let paths = match crate::ssh_host::upload_attachments(&target, &id, attachments).await {
        Ok(paths) => paths,
        Err(message) => return refuse("attachment_failed", message),
    };
    let prompt_text = crate::ssh_host::with_attachments(prompt, &paths);
    let prompt_text = custom_profile
        .as_ref()
        .and_then(|profile| {
            prompt_text
                .as_deref()
                .map(|text| crate::api::generic_cli::automation_prompt(profile, text))
        })
        .or(prompt_text);
    let prompt = prompt_text.as_deref();
    let tmux = persistent.then(|| tmux_name(&id));
    let tmux_max = tmux_command_max(check.tmux_version.as_deref());
    let (line, typed) = if let Some(agent) = agent {
        // The project's trust (Project trust) goes first, before the first message.
        let mut words = match &given {
            Some(given) => given.words(agent),
            None => trust_words(agent.id, &workspace_label(&target, &folder), unattended),
        };
        words.extend(web_words(db, agent).await);
        if let Some(effort) = effort {
            match agent.id {
                "claude-code" => words.extend(["--effort".into(), effort.to_owned()]),
                "codex" => {
                    words.extend(["-c".into(), format!("model_reasoning_effort=\"{effort}\"")])
                }
                _ => {}
            }
        }
        // Checked with the attached files listed, before a worktree is made.
        let Some(planned) = start_plan(agent, &agent_path, &words, model, prompt, |line| {
            start_fits(&folder, tmux.as_deref(), line, tmux_max, SSH_COMMAND_MAX)
        }) else {
            remove_attachments(&target, &id, &paths).await;
            return refuse("start_too_long", START_TOO_LONG);
        };
        planned
    } else if let Some(profile) = &custom_profile {
        // Saved CLI profiles carry no scoped permission flags; run with the profile's own args.
        let mut line = profile_command_line(profile);
        // Saved profiles run once with the request on stdin, as on this computer.
        if wanted.starts_with("cli:")
            && let Some(prompt) = prompt
        {
            line = format!(
                "printf '%s' {} | sh -c {}",
                sh_quote(prompt),
                sh_quote(&line)
            );
        }
        if !start_fits(&folder, tmux.as_deref(), &line, tmux_max, SSH_COMMAND_MAX) {
            remove_attachments(&target, &id, &paths).await;
            return refuse("start_too_long", START_TOO_LONG);
        }
        (
            line,
            if wanted.starts_with("cli:") {
                None
            } else {
                prompt
            },
        )
    } else {
        remove_attachments(&target, &id, &paths).await;
        return refuse("agent_unsupported", "Agent is not supported on this host.");
    };
    let line = if unattended {
        unattended_line(&line)
    } else {
        line
    };
    if !start_fits(&folder, tmux.as_deref(), &line, tmux_max, SSH_COMMAND_MAX) {
        remove_attachments(&target, &id, &paths).await;
        return refuse("start_too_long", START_TOO_LONG);
    }
    let worktree = if isolate {
        match create_worktree(&target, &folder, &id, &format!("noyce/{id}"), None).await {
            Ok(tree) => Some(tree),
            Err(reply) => {
                remove_attachments(&target, &id, &paths).await;
                return reply;
            }
        }
    } else {
        None
    };
    let run_in = worktree
        .as_ref()
        .map_or_else(|| folder.clone(), |(_, cwd)| cwd.clone());
    let made = worktree.map(|(tree, _)| tree);
    let worktree = made.clone().or_else(|| {
        let tree = given.as_ref()?.tree;
        Some(RemoteWorktree {
            path: tree.path.clone(),
            branch: tree.branch.clone(),
            base_commit: tree.base_commit.clone(),
            repo: tree.repo.clone(),
            base_branch: tree.base_branch.clone(),
        })
    });
    // The chat belongs to the project, not to the folder of one step.
    let folder = given.as_ref().map_or(folder, |it| it.tree.repo.clone());
    let remote = remote_sh(
        &launch_script(),
        &[&run_in, tmux.as_deref().unwrap_or(""), &line],
    );
    let workspace = workspace_label(&target, &run_in);
    // What this start made on the host, removed when the chat does not start or is not saved.
    let undo = async || {
        if let Some(tree) = &made {
            let _ = run(
                &target,
                &worktree_remove_script(),
                &[&folder, &tree.path, "yes"],
                CHECK_TIMEOUT,
            )
            .await;
        }
        remove_attachments(&target, &id, &paths).await;
    };
    let record = match start_client(&id, &target, &workspace, remote, Some(agent_id)).await {
        Ok(record) => record,
        Err(message) => {
            undo().await;
            return refuse("launch_failed", message);
        }
    };

    let title = format!("{agent_name} on {}", crate::ssh::machine_name(&target));
    let started_at = chrono::DateTime::parse_from_rfc3339(&record.started_at)
        .map_or(stamp, |time| time.to_utc());
    let session = RemoteSession {
        session_id: id.clone(),
        target_id: target.id.clone(),
        agent: agent_id.to_owned(),
        folder: run_in.clone(),
        tmux: tmux.clone(),
        worktree: worktree.clone(),
        title: title.clone(),
        started_at: started_at.to_rfc3339(),
        attached_at: chrono::Utc::now().to_rfc3339(),
        state: "connected".into(),
        note: None,
        attempts: 0,
    };
    let saved = {
        let mut guard = db.lock().await;
        let mut sessions = load_sessions(&guard);
        sessions.push(session);
        store_sessions(&guard, &sessions)
            .map_err(|_| ())
            .and_then(|()| {
                save_chat_rows(
                    &mut guard,
                    &target,
                    &id,
                    &title,
                    &workspace,
                    &folder,
                    record.child_pid,
                    started_at,
                    true,
                )
                .map_err(|_| ())
            })
    };
    if saved.is_err() {
        let _ = noyce_pty::stop_session(&id).await;
        if let Some(name) = &tmux {
            let _ = run(&target, KILL_SCRIPT, &[name], CHECK_TIMEOUT).await;
        }
        undo().await;
        return refuse(
            "storage",
            "The remote chat could not be saved because local storage failed. Restart Noyce and retry.",
        );
    }
    ensure_watcher(db, &id);
    if let Some(text) = typed {
        tokio::spawn(deliver_first_message(
            Arc::clone(db),
            id.clone(),
            agent_name.to_owned(),
            text.to_owned(),
        ));
    }
    json!({
        "type": "ssh_launched",
        "agent": agent_id,
        "first_message": typed.map(|_| "typed"),
        "session_id": id,
        "host": host,
        "folder": run_in,
        "tmux": tmux,
        "worktree": worktree.is_some(),
        "worktree_branch": worktree.as_ref().map(|t| t.branch.clone()),
        "worktree_path": worktree.as_ref().map(|t| t.path.clone()),
    })
}

/// Starts the local terminal host whose program is `ssh -t <target> <remote>`. `agent` is the
/// agent whose screen it shows, if any, so its start-up questions are read as on this computer.
pub(crate) async fn start_client(
    id: &str,
    target: &SshTarget,
    workspace: &str,
    remote: String,
    agent: Option<&str>,
) -> Result<noyce_pty::SessionRecord, String> {
    let program = ssh_program().ok_or_else(|| SSH_MISSING.to_owned())?;
    let launch = noyce_pty::GenericLaunch {
        command: noyce_pty::LaunchCommand {
            executable: program,
            arguments: interactive_args(target, remote),
        },
        cwd: local_cwd(),
        env: Vec::new(),
        mcp: noyce_pty::agent_tools::GenericMcp::Unknown,
        screen_agent: agent.map(str::to_owned),
        acp: None,
    };
    noyce_pty::launch_generic_session(id, Path::new(workspace), &launch, None)
        .await
        .map_err(|error| {
            format!("Noyce could not open the terminal for the ssh connection ({error}). Restart Noyce and try again.")
        })
}

/// The local folder the ssh client runs in. It touches nothing there.
fn local_cwd() -> PathBuf {
    let home = noyce_platform::user_home_dir();
    if home.is_dir() {
        home
    } else {
        std::env::temp_dir()
    }
}

/// The project a chat in `folder` on `target` belongs to. Keyed by host and folder so every chat in
/// that folder groups as one project. It has no local folder, so it is never offered as a place to
/// start a local agent: its folder and machine travel in its [`Place`](noyce_core::place::Place).
fn ssh_project(target: &SshTarget, folder: &str) -> noyce_core::Project {
    let mut project = noyce_core::Project::from_origin(
        Some(&format!(
            "ssh://{}{}",
            crate::ssh::destination(target),
            folder
        )),
        "",
        None,
    );
    project.repo_root = String::new();
    project
}

/// One project row for every folder on a saved SSH machine (or VM) that has had a chat, with its
/// machine and folder as its place, newest first. A chat whose machine was removed is left out:
/// nothing can start there any more.
pub(crate) fn project_rows(db: &Database) -> Vec<noyce_store::ProjectUsage> {
    let targets = load_targets(db);
    let archived = db.archived_projects().unwrap_or_default();
    let mut rows: Vec<noyce_store::ProjectUsage> = Vec::new();
    for session in load_sessions(db) {
        let Some(target) = targets.iter().find(|t| t.id == session.target_id) else {
            continue;
        };
        // A worktree chat belongs to the folder its worktree was cut from.
        let folder = session
            .worktree
            .as_ref()
            .map_or(session.folder.as_str(), |tree| tree.repo.as_str());
        if folder.trim().is_empty() {
            continue;
        }
        let project = ssh_project(target, folder);
        let at = [&session.started_at, &session.attached_at]
            .into_iter()
            .filter_map(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
            .max()
            .map(|at| at.to_utc().to_rfc3339());
        if let Some(row) = rows.iter_mut().find(|row| row.id == project.id) {
            if at > row.last_active {
                row.last_active = at;
                row.place = Some(place_on(target, folder));
            }
            if !row.agents.contains(&session.agent) {
                row.agents.push(session.agent.clone());
            }
            continue;
        }
        rows.push(noyce_store::ProjectUsage {
            priced_turns: 0,
            unpriced_turns: 0,
            archived: archived.contains(&project.id),
            id: project.id,
            name: project.name,
            total_tokens: 0,
            cost_usd: 0.0,
            // No usage is read from a remote agent, so there is no number to stand behind.
            cost_basis: noyce_core::TrustLevel::Unknown,
            sessions: 0,
            repo_root: String::new(),
            last_active: at,
            agents: vec![session.agent.clone()],
            place: Some(place_on(target, folder)),
        });
    }
    rows.sort_by(|a, b| b.last_active.cmp(&a.last_active));
    rows
}

/// The project list a new chat picks its folder from: the usage report's projects, each with its
/// place, plus every SSH machine or VM folder that has had a chat (those have no local usage, so
/// the report alone never lists them). Shared by `GET /api/v1/projects?ssh=true` and the Remote
/// `projects` request, so the desktop and the phone offer the same folders.
///
/// # Errors
/// Returns an error when the usage report cannot be read.
pub(crate) fn projects_with_machines(
    db: &Database,
    range: &str,
    from: Option<&str>,
    to: Option<&str>,
) -> Result<Vec<noyce_store::ProjectUsage>, noyce_store::Error> {
    Ok(with_machines(
        db,
        db.generate_project_report(range, from, to)?,
    ))
}

/// Adds the SSH machine projects, the machine of each SSH project and the folders made or cloned
/// for a project that had no chat yet to `rows`.
pub(crate) fn with_machines(
    db: &Database,
    mut rows: Vec<noyce_store::ProjectUsage>,
) -> Vec<noyce_store::ProjectUsage> {
    for ssh in project_rows(db) {
        match rows.iter_mut().find(|row| row.id == ssh.id) {
            Some(row) => {
                row.place = ssh.place;
                if ssh.last_active > row.last_active {
                    row.last_active = ssh.last_active;
                }
            }
            None => rows.push(ssh),
        }
    }
    for new in crate::folders::rows(db) {
        let known = |row: &noyce_store::ProjectUsage| row.id == new.id && !row.repo_root.is_empty();
        if !rows.iter().any(known) {
            rows.push(new);
        }
    }
    rows
}

fn place_on(target: &SshTarget, folder: &str) -> noyce_core::place::Place {
    noyce_core::place::Place::Ssh {
        machine_id: target.id.clone(),
        machine: crate::ssh::machine_name(target),
        folder: folder.to_owned(),
        workspace: workspace_label(target, folder),
    }
}

/// Writes the project, the chat row and its first activity, like a CLI chat.
#[allow(clippy::too_many_arguments)]
fn save_chat_rows(
    db: &mut Database,
    target: &SshTarget,
    id: &str,
    title: &str,
    workspace: &str,
    folder: &str,
    pid: u32,
    started_at: chrono::DateTime<chrono::Utc>,
    first: bool,
) -> Result<(), noyce_store::Error> {
    use noyce_core::{ActivityEvent, ActivityKind, AgentId, Session, SessionState, Surface};
    let project = ssh_project(target, folder);
    let session = Session {
        id: id.to_owned(),
        agent: AgentId::GenericCli,
        surface: Surface::Cli,
        project_id: project.id.clone(),
        parent_session_id: None,
        model: None,
        title: Some(noyce_core::redact::redact_chat_content(title)),
        state: SessionState::Idle,
        pid: Some(pid),
        started_at,
        last_event_at: chrono::Utc::now(),
    };
    let now = chrono::Utc::now();
    let activity = ActivityEvent {
        session_id: id.to_owned(),
        timestamp: now,
        kind: ActivityKind::ToolStart,
        tool_name: None,
        summary_redacted: Some(if first {
            format!(
                "Remote agent started on {}",
                crate::ssh::machine_name(target)
            )
        } else {
            format!("Reconnected to {}", crate::ssh::machine_name(target))
        }),
        duration_ms: None,
    };
    let checkpoint = noyce_store::SourceCheckpoint {
        file_path: id.to_owned(),
        last_read_offset: 0,
        file_size: 0,
        fingerprint: id.to_owned(),
        last_ingested_at: now,
    };
    db.commit_batch(
        std::slice::from_ref(&project),
        std::slice::from_ref(&session),
        &[],
        std::slice::from_ref(&activity),
        &[],
        &checkpoint,
    )?;
    if first {
        db.save_conversation_launch(id, "generic-cli", workspace, None)?;
        db.record_session_cwd(id, workspace)?;
    }
    Ok(())
}

pub(crate) async fn create_worktree(
    target: &SshTarget,
    folder: &str,
    id: &str,
    branch: &str,
    base: Option<(&str, &str)>,
) -> Result<(RemoteWorktree, String), Value> {
    let (commit, base_branch) = base.unwrap_or_default();
    let host = label(target);
    match run(
        target,
        &worktree_add_script(),
        &[folder, id, branch, commit, base_branch],
        Duration::from_secs(120),
    )
    .await
    {
        Ok(stdout) => {
            let marker = "\u{1e}NOYCE-WT\u{1e}";
            let (Some(path), Some(cwd), Some(base), Some(repo)) = (
                field(&stdout, marker, "path"),
                field(&stdout, marker, "cwd"),
                field(&stdout, marker, "base"),
                field(&stdout, marker, "repo"),
            ) else {
                return Err(refuse(
                    "worktree_failed",
                    format!(
                        "{host} made no worktree and gave no reason. Run `git worktree list` there to check."
                    ),
                ));
            };
            Ok((
                RemoteWorktree {
                    path: path.to_owned(),
                    branch: branch.to_owned(),
                    base_commit: base.to_owned(),
                    repo: repo.to_owned(),
                    base_branch: field(&stdout, marker, "branch")
                        .unwrap_or_default()
                        .to_owned(),
                },
                cwd.to_owned(),
            ))
        }
        Err(RunError::Remote(code, stderr)) => {
            let message = match code {
                90 => format!(
                    "{folder} on {host} is not a git repository, so Noyce cannot make a worktree there."
                ),
                91 => format!(
                    "The repository in {folder} on {host} has no commits yet. Make a first commit there, then try again."
                ),
                92 => format!(
                    "The repository in {folder} on {host} is not on a branch (detached HEAD). Check out a branch there, then try again."
                ),
                93 => format!(
                    "The branch {branch} already exists on {host}. Try again to get a new one."
                ),
                96 => format!(
                    "A worktree folder for this chat already exists on {host}. Remove it in Devices, then try again."
                ),
                97 => format!("The folder {folder} was not found on {host}."),
                _ => format!(
                    "git could not make the worktree on {host}: {}",
                    last_line(&stderr)
                ),
            };
            let code = if code == 93 {
                "branch_exists"
            } else {
                "worktree_failed"
            };
            Err(refuse(code, message))
        }
        Err(error) => Err(error.reply()),
    }
}

pub(crate) async fn reattach(db: &Db, id: &str) -> Value {
    let Some((session, target)) = find_session(db, id).await else {
        return not_remote();
    };
    let Some(target) = target else {
        return refuse(
            "no_target",
            "The SSH target of this chat was removed from Devices. Add it again to reattach.",
        );
    };
    let Some(name) = session.tmux.clone() else {
        return refuse(
            "no_tmux",
            "This agent ran without tmux, so it stopped when the connection closed. Start a new chat to continue.",
        );
    };
    if noyce_pty::load_session_record(id).is_ok_and(|r| noyce_pty::is_pid_alive(r.host_pid)) {
        update_session(db, id, |s| {
            s.state = "connected".into();
            s.note = None;
        })
        .await;
        ensure_watcher(db, id);
        return json!({"type": "ssh_reattached", "session_id": id, "already": true});
    }
    match run(&target, HAS_SESSION_SCRIPT, &[&name], CHECK_TIMEOUT).await {
        Ok(_) => {}
        Err(RunError::Remote(..)) => {
            mark_ended(
                db,
                id,
                &session,
                "The agent is no longer running on the host.",
            )
            .await;
            return refuse(
                "ended",
                format!(
                    "The agent is no longer running on {}. Its tmux session ended. Start a new chat to continue.",
                    label(&target)
                ),
            );
        }
        Err(error) => return error.reply(),
    }
    match attach(db, id, &target, &session, &name).await {
        Ok(()) => {
            ensure_watcher(db, id);
            json!({"type": "ssh_reattached", "session_id": id})
        }
        Err(message) => refuse("launch_failed", message),
    }
}

/// Starts a new ssh client attached to the chat's tmux session and marks the chat live.
async fn attach(
    db: &Db,
    id: &str,
    target: &SshTarget,
    session: &RemoteSession,
    name: &str,
) -> Result<(), String> {
    let workspace = workspace_label(target, &session.folder);
    let record = start_client(
        id,
        target,
        &workspace,
        remote_sh(ATTACH_SCRIPT, &[name]),
        Some(&session.agent),
    )
    .await?;
    let started_at = chrono::DateTime::parse_from_rfc3339(&session.started_at)
        .map_or_else(|_| chrono::Utc::now(), |time| time.to_utc());
    {
        let mut guard = db.lock().await;
        let _ = save_chat_rows(
            &mut guard,
            target,
            id,
            &session.title,
            &workspace,
            session
                .worktree
                .as_ref()
                .map_or(&session.folder, |tree| &tree.repo),
            record.child_pid,
            started_at,
            false,
        );
    }
    update_session(db, id, |s| {
        s.state = "connected".into();
        s.note = None;
        s.attempts = 0;
        s.attached_at = chrono::Utc::now().to_rfc3339();
    })
    .await;
    Ok(())
}

/// Starts the agent again in the chat's folder, reopening its most recent conversation there.
/// `worker`: it is a worker's chat, with the model it had. Its task and its notes are in the
/// folder, so an agent that cannot reopen a conversation starts anew there.
pub(crate) async fn resume(db: &Db, id: &str, worker: Option<Option<&str>>) -> Value {
    let Some((session, target)) = find_session(db, id).await else {
        return not_remote();
    };
    let Some(target) = target else {
        return refuse(
            "no_target",
            "The SSH target of this chat was removed from Devices. Add it again to resume.",
        );
    };
    let host = label(&target);
    let Some(agent) = remote_agent(&session.agent) else {
        return refuse(
            "no_resume",
            "Noyce does not know how to resume this agent. Start a new chat.",
        );
    };
    if agent.resume.is_empty() && worker.is_none() {
        return refuse(
            "no_resume",
            format!(
                "{} cannot reopen its last conversation from the command line without a conversation id, and Noyce cannot read that id on {host}. Start a new chat in this folder.",
                agent.name
            ),
        );
    }
    if noyce_pty::load_session_record(id).is_ok_and(|r| noyce_pty::is_pid_alive(r.host_pid)) {
        return refuse(
            "running",
            "This agent is still connected. Use Open agent terminal to talk to it.",
        );
    }
    if let Some(name) = &session.tmux {
        match run(&target, HAS_SESSION_SCRIPT, &[name], CHECK_TIMEOUT).await {
            // Still running in tmux: reattach rather than start a second copy.
            Ok(_) => return reattach(db, id).await,
            Err(RunError::Remote(..)) => {}
            Err(error) => return error.reply(),
        }
    }
    let check = run_check(&target).await;
    save_check(&*db.lock().await, &target.id, &check);
    if !check.reachable {
        return refuse(
            check.error_code.as_deref().unwrap_or("ssh_failed"),
            check.error.clone().unwrap_or_default(),
        );
    }
    let Some(agent_path) = check.agent_path(agent.cli).map(str::to_owned) else {
        return refuse("agent_missing", install_hint(agent.cli, &host));
    };
    let tmux = check.tmux.is_some().then(|| tmux_name(id));
    let mut words: Vec<String> = agent.resume.iter().map(|w| (*w).to_owned()).collect();
    let model = match crate::model_catalog::ssh_launch_model(
        &target,
        agent.id,
        worker.flatten().filter(|_| agent.model_flag),
    )
    .await
    {
        Ok(model) => model,
        Err(message) => return refuse("bad_model", message),
    };
    if let Some(model) = model {
        words.extend(["--model".to_owned(), model.to_owned()]);
    }
    let project = session
        .worktree
        .as_ref()
        .map_or(session.folder.as_str(), |tree| tree.repo.as_str());
    words.extend(crate::project_trust::args_for(
        agent.id,
        &workspace_label(&target, project),
    ));
    words.extend(web_words(db, agent).await);
    let line = launch_line(&agent_path, &words);
    let remote = remote_sh(
        &launch_script(),
        &[&session.folder, tmux.as_deref().unwrap_or(""), &line],
    );
    let workspace = workspace_label(&target, &session.folder);
    let record = match start_client(id, &target, &workspace, remote, Some(agent.id)).await {
        Ok(record) => record,
        Err(message) => return refuse("launch_failed", message),
    };
    let started_at = chrono::DateTime::parse_from_rfc3339(&session.started_at)
        .map_or_else(|_| chrono::Utc::now(), |time| time.to_utc());
    {
        let mut guard = db.lock().await;
        let _ = save_chat_rows(
            &mut guard,
            &target,
            id,
            &session.title,
            &workspace,
            session
                .worktree
                .as_ref()
                .map_or(&session.folder, |tree| &tree.repo),
            record.child_pid,
            started_at,
            false,
        );
    }
    update_session(db, id, |s| {
        s.state = "connected".into();
        s.note = None;
        s.attempts = 0;
        s.tmux = tmux.clone();
        s.attached_at = chrono::Utc::now().to_rfc3339();
    })
    .await;
    ensure_watcher(db, id);
    json!({"type": "ssh_resumed", "session_id": id, "tmux": tmux})
}

/// Wraps text for typing into a terminal: a bracketed paste when the agent asked for one, so
/// line breaks stay inside the message, else one line.
pub(crate) fn typed_message(text: &str, bracketed: bool) -> String {
    if bracketed {
        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', ""))
    } else {
        text.replace('\x1b', "")
            .split(['\r', '\n'])
            .filter(|line| !line.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Types the first message into an agent that does not take it as an argument, once the
/// agent has drawn its screen and its output has been quiet for a moment. While the agent shows
/// a question first (folder trust, sign-in), its host refuses the message and it waits for the
/// person to answer, up to ten minutes, across a reconnect of the chat's ssh client. Returns
/// whether the message went in; it stops early once the chat has ended.
pub(crate) async fn type_first_message(db: &AsyncMutex<Database>, id: &str, text: &str) -> bool {
    const QUIET: Duration = Duration::from_millis(1500);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
    let mut cursor: Option<u64> = None;
    let mut host_pid = None;
    let mut bracketed = false;
    let mut changed = tokio::time::Instant::now();
    loop {
        if tokio::time::Instant::now() >= deadline {
            tracing::warn!(%id, "remote agent never took its first message");
            return false;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let record = noyce_pty::load_session_record(id)
            .ok()
            .filter(|record| noyce_pty::is_pid_alive(record.host_pid));
        let Some(record) = record else {
            // Between ssh clients (the watcher reconnects), unless the chat is over.
            if find_session(db, id)
                .await
                .is_none_or(|(session, _)| session.state == "ended")
            {
                return false;
            }
            continue;
        };
        // A new client replays the screen from its start.
        if host_pid != Some(record.host_pid) {
            host_pid = Some(record.host_pid);
            cursor = None;
            changed = tokio::time::Instant::now();
        }
        if let Ok(output) = noyce_pty::terminal_output(&record, cursor, None, None).await {
            let next = output.get("cursor").and_then(Value::as_u64);
            if next != cursor {
                cursor = next;
                changed = tokio::time::Instant::now();
            }
            if let Some(bytes) = output.get("data").and_then(Value::as_array) {
                let data: Vec<u8> = bytes
                    .iter()
                    .filter_map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()))
                    .collect();
                let data = String::from_utf8_lossy(&data);
                if data.contains("\x1b[?2004h") {
                    bracketed = true;
                } else if data.contains("\x1b[?2004l") {
                    bracketed = false;
                }
            }
        }
        if cursor.unwrap_or(0) == 0 || tokio::time::Instant::now().duration_since(changed) < QUIET {
            continue;
        }
        let message = typed_message(text, bracketed);
        let mut chunks = message.as_bytes().chunks(1024);
        match chunks
            .next()
            .map(|first| noyce_pty::send_input(&record, first))
        {
            Some(sent) => match sent.await {
                Ok(()) => {}
                Err(noyce_pty::Error::NotReady) => continue,
                Err(_) => return false,
            },
            None => return false,
        }
        for chunk in chunks {
            if noyce_pty::send_input(&record, chunk).await.is_err() {
                return false;
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        return noyce_pty::send_input(&record, b"\r").await.is_ok();
    }
}

/// Types the first message of a chat just started (see [`type_first_message`]) and, when it
/// never went in, says so in the chat, so nobody waits on an answer to a message never sent.
async fn deliver_first_message(db: Db, id: String, agent: String, text: String) {
    if type_first_message(&db, &id, &text).await {
        return;
    }
    let notice = format!(
        "Your first message did not reach {agent}: it was still starting or waiting on a question in its terminal. Open the agent terminal, answer any question there, then send the message again."
    );
    let _ = db
        .lock()
        .await
        .automation_notice(&format!("ssh-first-message:{id}"), &id, &notice);
}

pub(crate) async fn end(db: &AsyncMutex<Database>, id: &str) -> Value {
    let Some((session, target)) = find_session(db, id).await else {
        return not_remote();
    };
    if let (Some(name), Some(target)) = (&session.tmux, &target) {
        match run(target, KILL_SCRIPT, &[name], CHECK_TIMEOUT).await {
            // A missing session (exit 1) has already ended.
            Ok(_) | Err(RunError::Remote(..)) => {}
            Err(error) => {
                let mut reply = error.reply();
                reply["message"] = json!(format!(
                    "{} The agent may still be running there; Noyce will end it when you press End again after the host is back.",
                    reply["message"].as_str().unwrap_or_default()
                ));
                return reply;
            }
        }
    }
    mark_ended(db, id, &session, "You ended the remote agent.").await;
    stop_client(id).await;
    json!({"type": "ssh_ended", "session_id": id})
}

/// Stops the local ssh client and waits (up to 5 seconds) for it to exit, so a Reattach or
/// Resume right after does not find it still running.
async fn stop_client(id: &str) {
    let _ = noyce_pty::stop_session(id).await;
    for _ in 0..50 {
        if !noyce_pty::load_session_record(id).is_ok_and(|r| noyce_pty::is_pid_alive(r.host_pid)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn mark_ended(db: &AsyncMutex<Database>, id: &str, session: &RemoteSession, note: &str) {
    update_session(db, id, |s| {
        s.state = "ended".into();
        s.note = Some(note.to_owned());
    })
    .await;
    let end = chrono::Utc::now();
    let duration = chrono::DateTime::parse_from_rfc3339(&session.started_at)
        .map_or(0, |start| (end - start.to_utc()).num_milliseconds().max(0));
    let summary = format!("{} {note}", session.title);
    if db
        .lock()
        .await
        .finish_generic_cli_session(id, end, &summary, duration)
        .is_err()
    {
        tracing::warn!("could not record the end of a remote chat");
    }
}

async fn remove_worktree(db: &Db, request: &Value) -> Value {
    let Some(target) = target_from(db, request).await else {
        return no_target();
    };
    let Some(path) = request
        .get("path")
        .and_then(Value::as_str)
        .filter(|p| p.starts_with('/') && !p.chars().any(char::is_control))
    else {
        return json!({"type": "error", "message": "Choose a worktree to remove."});
    };
    let force = request
        .get("force")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // Only a listed, non-main worktree can be removed.
    let listed = match run(
        &target,
        &worktree_list_script(),
        &[&target.cwd],
        CHECK_TIMEOUT,
    )
    .await
    {
        Ok(stdout) => parse_worktrees(&stdout),
        Err(error) => return error.reply(),
    };
    let Some(entry) = listed.iter().find(|w| w.path == path) else {
        return json!({"type": "error", "message": "That worktree is no longer listed on the host. Refresh the list."});
    };
    if entry.main {
        return json!({"type": "error", "message": "That is the repository's main folder, not a worktree, so it cannot be removed here."});
    }
    if let Some(id) = &entry.session_id
        && let Some((session, _)) = find_session(db, id).await
        && matches!(session.state.as_str(), "connected" | "reconnecting")
    {
        return json!({"type": "error", "message": "An agent is still working in this worktree. End that chat first."});
    }
    match run(
        &target,
        &worktree_remove_script(),
        &[&target.cwd, path, if force { "yes" } else { "no" }],
        Duration::from_secs(120),
    )
    .await
    {
        Ok(_) => json!({
            "type": "ssh_worktree_removed",
            "target_id": target.id,
            "path": path,
            "branch": entry.branch,
        }),
        Err(RunError::Remote(_, stderr))
            if stderr.contains("modified or untracked") || stderr.contains("--force") =>
        {
            json!({"type": "error", "code": "dirty", "message": "This worktree has changes that are not committed. Remove it anyway to delete them, or commit them on the host first."})
        }
        Err(RunError::Remote(_, stderr)) => json!({
            "type": "error",
            "message": format!("git could not remove the worktree: {}", last_line(&stderr)),
        }),
        Err(error) => error.reply(),
    }
}

/// The text after `MARK NOYCE-<name> MARK`, up to the next mark.
fn section<'a>(stdout: &'a str, name: &str) -> &'a str {
    let marker = format!("{MARK}NOYCE-{name}{MARK}");
    stdout.find(&marker).map_or("", |start| {
        let rest = &stdout[start + marker.len()..];
        rest.find(MARK).map_or(rest, |end| &rest[..end])
    })
}

/// Remote `git status` and diff in the shape the Changes list reads.
async fn remote_changes(
    target: &SshTarget,
    session: &RemoteSession,
    query: &ChangesQuery<'_>,
) -> Value {
    let Some([path_arg, context_arg, old_arg]) = query.script_args() else {
        return json!({"type": "error", "message": "Invalid path"});
    };
    let path = query.path;
    let base = session
        .worktree
        .as_ref()
        .map_or("HEAD", |tree| tree.base_commit.as_str());
    let stdout = match run(
        target,
        &changes_script(),
        &[&session.folder, base, &path_arg, &context_arg, &old_arg],
        CHECK_TIMEOUT,
    )
    .await
    {
        Ok(stdout) => stdout,
        Err(RunError::Remote(90, _)) => {
            return json!({"type": "error", "message": "Not a git repository"});
        }
        Err(RunError::Remote(97, _)) => {
            return json!({"type": "error", "message": format!("The folder {} is gone from {}.", session.folder, label(target))});
        }
        Err(error) => return error.reply(),
    };
    let top = section(&stdout, "TOP").to_owned();
    let (git_branch, mut entries) =
        noyce_core::gitchanges::parse_status(section(&stdout, "STATUS"));
    // Asked with the old name too, status lists it as deleted; the pane wants the one file.
    if let Some(path) = path {
        entries.retain(|entry| entry.path == path || entry.old_path.as_deref() == Some(path));
    }
    let mut diff = section(&stdout, "DIFF").to_owned();
    let truncated = diff.len() > MAX_DIFF_BYTES;
    if truncated {
        diff.clear();
    } else {
        diff.push_str(section(&stdout, "NEW"));
    }
    let counts: std::collections::HashMap<String, noyce_core::gitchanges::FileCount> =
        noyce_core::gitchanges::per_file_counts(&diff)
            .into_iter()
            .map(|count| (count.path.clone(), count))
            .collect();
    let files: Vec<Value> = entries
        .iter()
        .map(|entry| {
            let count = counts.get(&entry.path);
            json!({
                "path": entry.path,
                "old_path": entry.old_path,
                "state": entry.state(),
                "staged": entry.staged(),
                "unstaged": entry.unstaged(),
                "added": count.map_or(0, |c| c.added),
                "removed": count.map_or(0, |c| c.removed),
                "binary": count.is_some_and(|c| c.binary),
                "counted": count.is_some(),
            })
        })
        .collect();
    let status = entries
        .iter()
        .map(|entry| format!("{}{} {}", entry.index, entry.worktree, entry.path))
        .collect::<Vec<_>>()
        .join("\n");
    json!({
        "type": "changes",
        "session_id": session.session_id,
        "repo": format!("{}:{}", label(target), if top.is_empty() { &session.folder } else { &top }),
        "diff": diff,
        "status": status,
        "lossy": false,
        "truncated": truncated,
        "files": files,
        "git_branch": git_branch,
        "remote": true,
        "branch": session.worktree.as_ref().map(|tree| tree.branch.clone()),
    })
}

// ---------------------------------------------------------------------------------------
// Keeping remote agents connected.
// ---------------------------------------------------------------------------------------

fn watchers() -> &'static Mutex<HashSet<String>> {
    static WATCHERS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    WATCHERS.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Watches a remote chat's ssh client once per chat.
fn ensure_watcher(db: &Db, id: &str) {
    if !watchers()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(id.to_owned())
    {
        return;
    }
    let db = Arc::clone(db);
    let id = id.to_owned();
    tokio::spawn(async move {
        watch(&db, &id).await;
        watchers()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
    });
}

/// Starts watchers for remote chats that should be live (after an app or daemon restart).
pub(crate) async fn resume_watchers(db: &Db) {
    let ids: Vec<String> = load_sessions(&*db.lock().await)
        .into_iter()
        .filter(|s| matches!(s.state.as_str(), "connected" | "reconnecting"))
        .map(|s| s.session_id)
        .collect();
    for id in ids {
        ensure_watcher(db, &id);
    }
}

/// What ended the local ssh client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClientEnd {
    /// Stop or Detach in Noyce.
    Stopped,
    /// ssh lost the connection (exit 255), or the client vanished without a code.
    ConnectionLost,
    /// The remote command finished: the agent ended or the person detached tmux.
    Finished,
}

pub(crate) fn client_end(exit: Option<&noyce_pty::ExitInfo>, attached_at: &str) -> ClientEnd {
    let current = exit.filter(|info| {
        match (
            chrono::DateTime::parse_from_rfc3339(&info.at),
            chrono::DateTime::parse_from_rfc3339(attached_at),
        ) {
            (Ok(at), Ok(attached)) => at >= attached,
            _ => true,
        }
    });
    match current {
        Some(info) if info.reason == noyce_pty::ExitReason::Stopped => ClientEnd::Stopped,
        Some(info) if info.exit_code.is_some_and(|code| code != 255) => ClientEnd::Finished,
        _ => ClientEnd::ConnectionLost,
    }
}

async fn wait_for_client_exit(id: &str) {
    loop {
        match noyce_pty::load_session_record(id) {
            Ok(record) if noyce_pty::is_pid_alive(record.host_pid) => {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            _ => break,
        }
    }
    // The host writes why it ended just before it removes its record.
    tokio::time::sleep(Duration::from_millis(400)).await;
}

async fn watch(db: &Db, id: &str) {
    loop {
        wait_for_client_exit(id).await;
        let Some((session, target)) = find_session(db, id).await else {
            return;
        };
        if matches!(
            session.state.as_str(),
            "detached" | "ended" | "disconnected"
        ) {
            return;
        }
        let end = client_end(noyce_pty::read_exit_info(id).as_ref(), &session.attached_at);
        let (Some(name), Some(target)) = (session.tmux.clone(), target) else {
            mark_ended(
                db,
                id,
                &session,
                match end {
                    ClientEnd::ConnectionLost => {
                        "The connection closed, and without tmux the agent stopped with it."
                    }
                    _ => "The remote agent ended.",
                },
            )
            .await;
            return;
        };
        if end == ClientEnd::Stopped {
            update_session(db, id, |s| {
                s.state = "detached".into();
                s.note = None;
            })
            .await;
            return;
        }
        let host = label(&target);
        let deadline = tokio::time::Instant::now() + RECONNECT_FOR;
        let mut delay = Duration::from_secs(2);
        loop {
            match run(&target, HAS_SESSION_SCRIPT, &[&name], CHECK_TIMEOUT).await {
                Ok(_) if end == ClientEnd::Finished => {
                    // tmux still runs but its client left on purpose (tmux detach).
                    update_session(db, id, |s| {
                        s.state = "detached".into();
                        s.note = Some(format!(
                            "Detached from tmux. The agent keeps running on {host}."
                        ));
                    })
                    .await;
                    return;
                }
                Ok(_) => match attach(db, id, &target, &session, &name).await {
                    Ok(()) => break,
                    Err(message) => {
                        update_session(db, id, |s| {
                            s.state = "disconnected".into();
                            s.note = Some(message);
                        })
                        .await;
                        return;
                    }
                },
                Err(RunError::Remote(..)) => {
                    mark_ended(db, id, &session, &format!("The agent on {host} ended.")).await;
                    return;
                }
                Err(RunError::Missing) => {
                    update_session(db, id, |s| {
                        s.state = "disconnected".into();
                        s.note = Some(SSH_MISSING.to_owned());
                    })
                    .await;
                    return;
                }
                Err(RunError::Connection(_, message)) => {
                    if tokio::time::Instant::now() >= deadline {
                        update_session(db, id, |s| {
                            s.state = "disconnected".into();
                            s.note = Some(format!(
                                "Noyce stopped trying after 30 minutes. {message} The agent keeps running on {host} in tmux; press Reattach when the host is back."
                            ));
                        })
                        .await;
                        return;
                    }
                    update_session(db, id, |s| {
                        s.state = "reconnecting".into();
                        s.attempts += 1;
                        s.note = Some(message);
                    })
                    .await;
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(Duration::from_secs(30));
                    // Detach or End pressed while waiting.
                    if find_session(db, id)
                        .await
                        .is_none_or(|(s, _)| matches!(s.state.as_str(), "detached" | "ended"))
                    {
                        return;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_new_chat_starts_only_where_the_last_test_found_the_folder_and_an_agent() {
        let found = |cli: &str| FoundAgent {
            id: cli.into(),
            path: format!("/usr/bin/{cli}"),
            signed_in: None,
            broken: None,
        };
        let ready = TargetCheck {
            reachable: true,
            folder_exists: true,
            agents: vec![found("codex"), found("claude"), found("unknown-tool")],
            ..TargetCheck::default()
        };
        // Agents in Noyce's order, by app id; a CLI Noyce cannot start is not offered.
        assert_eq!(
            launch_view(Some(&ready)),
            json!({"agents": ["claude-code", "codex"], "signed_out": [], "blocked": null})
        );
        // An agent its check found signed out goes last and is named, so a new chat there
        // starts with one that is signed in (finding 19).
        let mut claude_out = ready.clone();
        claude_out.agents[1].signed_in = Some("no".into());
        assert_eq!(
            launch_view(Some(&claude_out)),
            json!({"agents": ["codex", "claude-code"], "signed_out": ["claude-code"], "blocked": null})
        );
        let blocked = |check: Option<&TargetCheck>| {
            let view = launch_view(check);
            assert_eq!(view["agents"], json!([]));
            view["blocked"].as_str().unwrap_or_default().to_owned()
        };
        assert!(blocked(None).starts_with("Not tested yet"));
        let offline = TargetCheck {
            reachable: false,
            ..ready.clone()
        };
        assert!(blocked(Some(&offline)).starts_with("Offline"));
        let no_folder = TargetCheck {
            folder_exists: false,
            ..ready.clone()
        };
        assert!(blocked(Some(&no_folder)).contains("folder was not found"));
        let no_agent = TargetCheck {
            agents: vec![found("unknown-tool")],
            ..ready
        };
        assert!(blocked(Some(&no_agent)).starts_with("No supported agent"));
    }

    /// A first message too long for the start command (#747: apostrophes, tmux 1.8) is typed
    /// in once the agent is ready instead of refused; a short one stays the CLI's argument.
    #[test]
    fn a_first_message_too_long_to_start_with_is_typed() {
        let claude = remote_agent("claude-code").expect("claude");
        let fits = |line: &str| {
            start_fits(
                "/srv/app",
                Some(&tmux_name("ssh-1")),
                line,
                OLD_TMUX_COMMAND_MAX,
                WINDOWS_COMMAND_MAX,
            )
        };
        let short = start_plan(claude, "/usr/bin/claude", &[], None, Some("hi"), fits);
        assert!(matches!(short, Some((ref line, None)) if line.ends_with(" hi")));
        let quotes = "'".repeat(8_000);
        let (line, typed) =
            start_plan(claude, "/usr/bin/claude", &[], None, Some(&quotes), fits).expect("plan");
        assert_eq!(typed, Some(quotes.as_str()));
        assert!(line.len() < 1_000, "{line}");
        let long = "x".repeat(3_000);
        assert!(start_plan(claude, &long, &[], None, Some("hi"), fits).is_none());
    }

    /// tmux before 1.9 takes far shorter commands; any other or unknown version the usual size.
    #[test]
    fn old_tmux_takes_shorter_commands() {
        for old in ["tmux 1.8", "tmux 1.6", "tmux 0.9"] {
            assert_eq!(tmux_command_max(Some(old)), OLD_TMUX_COMMAND_MAX, "{old}");
        }
        for new in [
            "tmux 1.9",
            "tmux 1.9a",
            "tmux 3.4",
            "tmux next-3.6",
            "tmux master",
            "",
        ] {
            assert_eq!(tmux_command_max(Some(new)), TMUX_COMMAND_MAX, "{new}");
        }
        assert_eq!(tmux_command_max(None), TMUX_COMMAND_MAX);
        let check = parse_check(
            "\u{1e}NOYCE-CHECK\u{1e}\ntmux=/usr/bin/tmux\ntmux_version=tmux 1.8\n",
            "now",
        )
        .expect("check");
        assert_eq!(check.tmux_version.as_deref(), Some("tmux 1.8"));
    }

    /// zsh, as tmux's default shell, expands an unquoted `=word` to a command's path (#747).
    #[test]
    fn a_word_starting_with_equals_is_quoted() {
        assert_eq!(sh_quote("=2+2"), "'=2+2'");
        assert_eq!(sh_quote("a=b"), "a=b");
    }

    /// Deleting a chat on an SSH machine ends its agent there (finding 9), so its tmux session
    /// is not left running with no chat. A chat whose machine is gone is marked ended.
    #[tokio::test]
    async fn deleting_a_remote_chat_ends_its_agent() {
        let db = Arc::new(tokio::sync::Mutex::new(
            Database::open_in_memory().expect("db"),
        ));
        let chat = RemoteSession {
            session_id: "ssh-delete-1".into(),
            target_id: "gone".into(),
            agent: "codex".into(),
            folder: "/work/app".into(),
            tmux: Some(tmux_name("ssh-delete-1")),
            worktree: None,
            title: "t".into(),
            started_at: String::new(),
            attached_at: String::new(),
            state: "detached".into(),
            note: None,
            attempts: 0,
        };
        store_sessions(&*db.lock().await, &[chat]).expect("store");
        let _ = crate::api::delete_conversation_with_options(&db, "ssh-delete-1", false).await;
        let (session, _) = find_session(&db, "ssh-delete-1").await.expect("kept");
        assert_eq!(session.state, "ended");
    }

    /// A first message that cannot go in (the chat ended before its agent took it) is reported
    /// as not delivered, and the chat says so, instead of being dropped without a word.
    #[tokio::test]
    async fn an_undelivered_first_message_is_said_in_the_chat() {
        let db = Arc::new(tokio::sync::Mutex::new(
            Database::open_in_memory().expect("db"),
        ));
        assert!(!type_first_message(&db, "ssh-gone-1", "hello").await);
        deliver_first_message(
            Arc::clone(&db),
            "ssh-gone-1".into(),
            "Codex".to_owned(),
            "hello".into(),
        )
        .await;
        let notices = db.lock().await.automation_notices().expect("notices");
        assert!(notices.iter().any(|n| {
            n.message
                .starts_with("Your first message did not reach Codex")
        }));
    }

    #[tokio::test]
    async fn a_target_with_open_chats_keeps_its_machine() {
        use std::sync::Arc;
        let db = Arc::new(tokio::sync::Mutex::new(
            Database::open_in_memory().expect("db"),
        ));
        let save = |host: &str, cwd: &str| serde_json::json!({"type": "ssh_target_save", "id": "t1", "host": host, "user": "dev", "cwd": cwd});
        assert_eq!(
            crate::ssh::remote_command(&db, &save("buildbox", "/work/app")).await["type"],
            "ssh_target_saved"
        );
        let chat = |state: &str| RemoteSession {
            session_id: "ssh-chat-1".into(),
            target_id: "t1".into(),
            agent: "claude-code".into(),
            folder: "/work/app".into(),
            tmux: None,
            worktree: None,
            title: "t".into(),
            started_at: String::new(),
            attached_at: String::new(),
            state: state.into(),
            note: None,
            attempts: 0,
        };
        store_sessions(&*db.lock().await, &[chat("detached")]).expect("store");
        let moved = crate::ssh::remote_command(&db, &save("otherbox", "/work/app")).await;
        assert_eq!(moved["type"], "error", "{moved}");
        assert!(
            moved["message"]
                .as_str()
                .unwrap_or_default()
                .contains("still run on buildbox"),
            "{moved}"
        );
        // Another folder on the same machine is fine.
        assert_eq!(
            crate::ssh::remote_command(&db, &save("buildbox", "/work/other")).await["type"],
            "ssh_target_saved"
        );
        // Once its chats ended, the target may name another machine.
        store_sessions(&*db.lock().await, &[chat("ended")]).expect("store");
        assert_eq!(
            crate::ssh::remote_command(&db, &save("otherbox", "/work/other")).await["type"],
            "ssh_target_saved"
        );
    }
    use super::*;

    fn target() -> SshTarget {
        SshTarget {
            id: "t1".into(),
            host: "devbox".into(),
            user: Some("dev".into()),
            port: Some(2222),
            cwd: "~/my project".into(),
            name: None,
        }
    }

    /// Runs a remote command line through a local `sh -c`, as the remote login shell would.
    #[cfg(unix)]
    fn local_sh(line: &str) -> std::process::Output {
        std::process::Command::new("sh")
            .args(["-c", line])
            .output()
            .expect("sh")
    }

    #[test]
    fn quoting_keeps_spaces_quotes_and_dollars_literal() {
        assert_eq!(sh_quote("plain/path-1.txt"), "plain/path-1.txt");
        assert_eq!(sh_quote(""), "''");
        assert_eq!(sh_quote("my project"), "'my project'");
        assert_eq!(sh_quote("it's"), r"'it'\''s'");
        assert_eq!(sh_quote("''"), r"\'\'");
        assert_eq!(sh_quote("$(rm -rf /)"), "'$(rm -rf /)'");
        assert_eq!(sh_quote("~/x"), "'~/x'");
        assert_eq!(sh_quote(r"a\'b\"), r"'a'\\\''b'\\");
        assert_eq!(sh_quote(r"C:\x \\y"), r"'C:\x '\\'\y'");
    }

    #[cfg(unix)]
    #[test]
    fn remote_lines_survive_a_real_shell_with_hostile_arguments() {
        let hostile = [
            "a b",
            "it's \"quoted\"",
            "$(touch /tmp/noyce-should-not-exist)",
            "back\\slash;`id`",
            "new\nline",
        ];
        let line = remote_sh(r#"for a in "$@"; do printf '[%s]' "$a"; done"#, &hostile);
        let out = local_sh(&line);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let expected: String = hostile.iter().map(|a| format!("[{a}]")).collect();
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
        assert!(!Path::new("/tmp/noyce-should-not-exist").exists());
    }

    #[cfg(unix)]
    #[test]
    fn folder_tilde_expands_on_the_host_only() {
        let script = format!("{RESOLVE_DIR}\nprintf '%s' \"$d\"");
        let out = local_sh(&format!(
            "HOME=/home/dev; export HOME; {}",
            remote_sh(&script, &["~/my project"])
        ));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "/home/dev/my project");
        let out = local_sh(&remote_sh(&script, &["/srv/it's here"]));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "/srv/it's here");
    }

    /// The answer on a machine is the one given for a folder here.
    #[cfg(unix)]
    #[test]
    fn a_machine_tells_a_plain_folder_from_a_repository_like_this_computer_does() {
        let root = tempfile::tempdir().expect("root");
        for folder in [
            "no tes/deeper",
            "project/.git",
            "project/src",
            "tree",
            "bare/objects",
        ] {
            std::fs::create_dir_all(root.path().join(folder)).expect("folder");
        }
        std::fs::write(root.path().join("tree/.git"), "gitdir: gone").expect("file");
        std::fs::write(root.path().join("bare/HEAD"), "ref: x").expect("head");
        std::os::unix::fs::symlink("project/src", root.path().join("linked")).expect("link");
        for (folder, plain) in [
            ("no tes/deeper", true),
            ("project", false),
            ("project/src", false),
            ("linked", false),
            ("tree", false),
            ("bare", false),
            ("not there", false),
        ] {
            let folder = root.path().join(folder);
            let script = format!("{PLAIN_FOLDER}\nnoyce_plain \"$1\"");
            let out = local_sh(&remote_sh(&script, &[&folder.to_string_lossy()]));
            assert_eq!(out.status.success(), plain, "{}", folder.display());
            assert_eq!(crate::worktree_session::is_plain_folder(&folder), plain);
        }
    }

    #[cfg(unix)]
    #[test]
    fn launch_script_runs_the_agent_line_in_the_folder() {
        let dir = tempfile::tempdir().expect("dir");
        let folder = dir.path().join("with space's");
        std::fs::create_dir(&folder).expect("folder");
        let line = agent_command_line("printf", &["%s|%s".to_owned()]);
        // No tmux name: the agent line runs directly, in the folder.
        let out = local_sh(&remote_sh(
            &format!(
                "{}; pwd",
                launch_script().replace("eval \"exec $3\"", "eval \"$3\"")
            ),
            &[&folder.to_string_lossy(), "", &format!("{line} a 'b c'")],
        ));
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.starts_with("a|b c"), "{text}");
        assert!(text.trim_end().ends_with("with space's"), "{text}");
        let missing = local_sh(&remote_sh(
            &launch_script(),
            &["/no/such/folder", "", "true"],
        ));
        assert_eq!(missing.status.code(), Some(97));
    }

    /// #687 over SSH: a login shell whose PATH misses the agent still finds it in the folders
    /// installers use, signs in and starts it with the Node of its nvm folder.
    #[cfg(unix)]
    #[test]
    fn the_check_finds_agents_in_install_folders_and_nvm() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().expect("home");
        let write = |rel: &str, body: &str| {
            let file = home.path().join(rel);
            std::fs::create_dir_all(file.parent().expect("parent")).expect("dir");
            std::fs::write(&file, body).expect("write");
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("mode");
        };
        // Like an npm CLI: it runs only when `node` is on PATH.
        let npm = "#!/bin/sh\ncommand -v node >/dev/null || exit 9\necho started \"$@\"\n";
        write(".nvm/alias/default", "22");
        write(".nvm/versions/node/v22.4.1/bin/node", "#!/bin/sh\n");
        write(".nvm/versions/node/v22.4.1/bin/codex", npm);
        write(".local/bin/claude", "#!/bin/sh\nexit 1\n");
        let run = |line: &str| {
            std::process::Command::new("sh")
                .args(["-c", line])
                .env_clear()
                .env("HOME", home.path())
                .env("PATH", "/usr/bin:/bin")
                .output()
                .expect("sh")
        };
        let out = run(&remote_sh(&check_script(), &["~"]));
        let check = parse_check(&String::from_utf8_lossy(&out.stdout), "now").expect("check");
        let found = |id: &str| check.agents.iter().find(|agent| agent.id == id);
        let codex = found("codex").expect("codex in nvm");
        assert!(
            codex.path.ends_with(".nvm/versions/node/v22.4.1/bin/codex"),
            "{}",
            codex.path
        );
        assert_eq!(codex.signed_in.as_deref(), Some("yes"));
        let claude = found("claude").expect("claude in ~/.local/bin");
        assert!(
            claude.path.ends_with(".local/bin/claude"),
            "{}",
            claude.path
        );
        assert_eq!(claude.signed_in.as_deref(), Some("no"));
        assert_eq!(
            check.folder.as_deref(),
            home.path().to_str(),
            "the folder is kept"
        );
        let line = launch_line(&codex.path, &["go".to_owned()]);
        let out = run(&remote_sh(&launch_script(), &["~", "", &line]));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "started go");
    }

    /// Every agent that is there but cannot work says so, whatever its sign-in says: one that
    /// does not start, and a copied Codex file without the helper it runs commands with. A full
    /// install, an npm launcher and an older single-file Codex are fine.
    #[cfg(unix)]
    #[test]
    fn the_check_says_when_an_agent_is_broken() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let rows = |files: &[(&str, &str)], codex_link: Option<&str>| {
            let home = tempfile::tempdir().expect("home");
            let bin = home.path().join(".local/bin");
            std::fs::create_dir_all(&bin).expect("bin");
            for (rel, body) in files {
                let file = home.path().join(rel);
                std::fs::create_dir_all(file.parent().expect("parent")).expect("dir");
                std::fs::write(&file, body).expect("write");
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))
                    .expect("mode");
            }
            if let Some(to) = codex_link {
                symlink(home.path().join(to), bin.join("codex")).expect("link");
            }
            let out = std::process::Command::new("sh")
                .args(["-c", &remote_sh(&check_script(), &["~"])])
                .env_clear()
                .env("HOME", home.path())
                .env("PATH", "/usr/bin:/bin")
                .output()
                .expect("sh");
            setup_rows(&parse_check(&String::from_utf8_lossy(&out.stdout), "now").expect("check"))
        };
        let row = |rows: &[Value], cli: &str| {
            rows.iter()
                .find(|row| row["cli"] == cli)
                .cloned()
                .expect("row")
        };
        let files: Vec<(String, &str)> = AGENTS
            .iter()
            .map(|a| (format!(".local/bin/{}", a.cli), "#!/bin/sh\nexit 1\n"))
            .collect();
        let files: Vec<(&str, &str)> = files.iter().map(|(p, b)| (p.as_str(), *b)).collect();
        let all = rows(&files, None);
        for agent in AGENTS {
            let row = row(&all, agent.cli);
            assert_eq!(row["state"], "broken", "{}", agent.cli);
            let said = row["problem"].as_str().expect("problem");
            assert!(
                said.contains(&format!("/.local/bin/{}", agent.cli)),
                "{said}"
            );
        }
        // No `#!`: a program file, as far as the check can tell. `sh` still runs it.
        let new = "exit 0 # codex-code-mode-host\n";
        let bare = row(&rows(&[(".local/bin/codex", new)], None), "codex");
        assert_eq!(bare["state"], "broken");
        assert!(
            bare["problem"]
                .as_str()
                .expect("problem")
                .contains("codex-code-mode-host")
        );
        assert!(
            bare["install"]
                .as_str()
                .expect("install")
                .contains("chatgpt.com/codex")
        );
        let full = [
            ("pkg/bin/codex", new),
            ("pkg/bin/codex-code-mode-host", "x"),
        ];
        let npm = [(".local/bin/codex", "#!/bin/sh\n# codex-code-mode-host\n")];
        let old = [(".local/bin/codex", "exit 0 # older\n")];
        for (files, link) in [
            (&full[..], Some("pkg/bin/codex")),
            (&npm, None),
            (&old, None),
        ] {
            assert_eq!(
                row(&rows(files, link), "codex")["state"],
                "ready",
                "{files:?}"
            );
        }
    }

    /// Inside an SSH chat the host's PATH order wins (its pyenv, nvm or asdf shims before a
    /// python or node installed elsewhere): a PATH that has the agent's folder anywhere is kept
    /// as it is; only a missing folder is added.
    #[cfg(unix)]
    #[test]
    fn an_ssh_agent_keeps_the_hosts_path_order() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().expect("root");
        let shims = root.path().join("shims");
        let bin = root.path().join("opt").join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let agent = bin.join("agent");
        std::fs::write(&agent, "#!/bin/sh\nprintf '%s\\n' \"$PATH\"\n").expect("agent");
        std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let (shims, bin) = (shims.display(), bin.display());
        let line = launch_line(&agent.to_string_lossy(), &[]);
        let path_in_agent = |path: &str| {
            let out = std::process::Command::new("sh")
                .args(["-c", &line])
                .env("PATH", path)
                .output()
                .expect("sh");
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        let on_path = format!("{shims}:{bin}:/usr/bin:/bin");
        assert_eq!(path_in_agent(&on_path), on_path);
        assert_eq!(
            path_in_agent(&format!("{shims}:/usr/bin:/bin")),
            format!("{bin}:{shims}:/usr/bin:/bin")
        );
    }

    /// tmux takes about 16 KiB of command, so the agent line quotes each argument once: an
    /// apostrophe in the first message costs four bytes (`'\''`), however the agent is found.
    #[test]
    fn the_agent_line_quotes_each_argument_once() {
        let prompt = vec!["don't ".repeat(1000)];
        let bare = launch_line("claude", &prompt).len();
        let found = launch_line("/home/me/.local/bin/claude", &prompt).len();
        assert!(bare < 10_000, "{bare}");
        assert!(found < bare + 300, "{found} against {bare}");
    }

    /// A backslash costs what any other character costs unless fish would read it as an escape,
    /// so a first message of Windows paths or LaTeX fits as much as plain text does.
    #[test]
    fn backslashes_do_not_use_up_the_command_budget() {
        let longest = |unit: &str| {
            let fits = |n: usize| {
                let text = unit.repeat(n / unit.len() + 1)[..n].to_owned();
                let line = launch_line("/usr/bin/claude", &[text]);
                start_fits(
                    "/srv/app",
                    None,
                    &line,
                    TMUX_COMMAND_MAX,
                    WINDOWS_COMMAND_MAX,
                )
            };
            (0..20_000usize)
                .collect::<Vec<_>>()
                .partition_point(|&n| fits(n))
        };
        let paths = longest(r"C:\Users\me\src\app.rs:12 ");
        let latex = longest(r"\a");
        assert!(paths >= 16_000 && latex >= 16_000, "{paths} {latex}");
    }

    /// tmux refuses a command over 16 KiB ("command too long") and Windows a command line over
    /// 32,767 characters, so a first message that would not fit is refused before the chat
    /// starts. The real tmux, when this machine has one, takes the longest line that fits.
    #[cfg(unix)]
    #[test]
    fn a_start_too_long_for_tmux_or_windows_is_refused() {
        let name = tmux_name("ssh-1765000000000000000");
        let line =
            |n: usize| launch_line("/bin/sh", &["-c".into(), "sleep 5".into(), "x".repeat(n)]);
        let longest_for = |tmux_max| {
            (0..20_000usize).collect::<Vec<_>>().partition_point(|&n| {
                start_fits(
                    "/srv/app",
                    Some(&name),
                    &line(n),
                    tmux_max,
                    UNIX_COMMAND_MAX,
                )
            }) - 1
        };
        assert!(longest_for(TMUX_COMMAND_MAX) > 15_000);
        // tmux 1.8 (CentOS 7) takes 2,048 bytes: about 1,900 of them for the line.
        let old = longest_for(tmux_command_max(Some("tmux 1.8")));
        assert!((1_800..2_048).contains(&old), "{old}");
        for max in [WINDOWS_COMMAND_MAX, UNIX_COMMAND_MAX] {
            assert!(start_fits(
                "/srv/app",
                None,
                &line(20_000),
                TMUX_COMMAND_MAX,
                max
            ));
        }
        // Each quote counts about 7 times once quoted twice and escaped: Windows' limit is
        // reached at about 4,200 of them, Linux's and macOS's far later.
        let quotes = launch_line("/bin/sh", &["'".repeat(6_000)]);
        assert!(!start_fits(
            "/srv/app",
            None,
            &quotes,
            TMUX_COMMAND_MAX,
            WINDOWS_COMMAND_MAX
        ));
        assert!(start_fits(
            "/srv/app",
            None,
            &quotes,
            TMUX_COMMAND_MAX,
            UNIX_COMMAND_MAX
        ));

        let Ok(version) = std::process::Command::new("tmux").arg("-V").output() else {
            return;
        };
        let longest = longest_for(tmux_command_max(Some(&String::from_utf8_lossy(
            &version.stdout,
        ))));
        let root = tempfile::tempdir().expect("root");
        let tmux = |args: &[&str]| {
            std::process::Command::new("tmux")
                .args(args)
                .env_remove("TMUX")
                .env("TMUX_TMPDIR", root.path())
                .env("SHELL", "/bin/sh")
                .output()
                .expect("tmux")
        };
        let start = |line: &str| {
            let words = ["new-session", "-d", "-s", &name, line, ";"];
            tmux(&[&words[..], &["set-option", "-t", &name, "status", "off"]].concat())
        };
        let fits = start(&line(longest));
        tmux(&["kill-server"]);
        let over = start(&line(longest + 1));
        tmux(&["kill-server"]);
        assert!(
            fits.status.success(),
            "{}",
            String::from_utf8_lossy(&fits.stderr)
        );
        // "command too long", or "failed to send command" right at the edge.
        assert!(!over.status.success(), "{over:?}");
    }

    /// The login shell runs the remote command line, and tmux runs the agent line with its
    /// default-shell; either may be fish, which reads `\\` and `\'` inside '...' as escapes.
    /// Every argument reaches the agent byte for byte, in a folder with a space and an
    /// apostrophe, under sh and fish (a stand-in that follows fish's quoting rules, plus the
    /// real bash, zsh and fish when this machine has them), with tmux and without.
    #[cfg(unix)]
    #[test]
    fn agent_arguments_arrive_exactly_under_fish_and_posix_shells() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().expect("root");
        let executable = |path: &Path, body: &str| {
            std::fs::write(path, body).expect("write");
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("mode");
        };
        // fish's rules: '...' ends at a `'` and reads `\\` and `\'` as escapes; outside it,
        // only plain words, spaces and `\\` or `\'` are taken. The words go on to sh.
        let fishlike = root.path().join("fishlike");
        executable(
            &fishlike,
            r#"#!/bin/sh
cmd=$(S=$2 awk 'function sq(x) { gsub(/\047/, "\047\"\047\"\047", x); return "\047" x "\047" }
BEGIN { s = ENVIRON["S"]; n = length(s)
  for (i = 1; i <= n; i++) { c = substr(s, i, 1); d = substr(s, i + 1, 1)
    if (q) { if (c == "\\" && (d == "\\" || d == "\047")) { w = w d; i++ } else if (c == "\047") q = 0; else w = w c; continue }
    if (c == " ") { if (on) out = out " " sq(w); w = ""; on = 0; continue }
    on = 1
    if (c == "\047") q = 1
    else if (c == "\\" && (d == "\\" || d == "\047")) { w = w d; i++ }
    else if (c ~ /[A-Za-z0-9\/._=:@,+%-]/) w = w c
    else exit 1 }
  if (q) exit 1
  if (on) out = out " " sq(w)
  print out }') || { echo "fish would refuse: $2" >&2; exit 1; }
exec /bin/sh -c "$cmd"
"#,
        );
        let mut shells = vec![fishlike.to_string_lossy().into_owned()];
        for name in ["bash", "zsh", "fish"] {
            let found = std::process::Command::new("sh")
                .args(["-c", &format!("command -v {name}")])
                .output()
                .expect("sh");
            if found.status.success() {
                shells.push(String::from_utf8_lossy(&found.stdout).trim().to_owned());
            }
        }
        let folder = root.path().join("it's a folder");
        let bin = root.path().join("opt's bin");
        std::fs::create_dir_all(&folder).expect("folder");
        std::fs::create_dir_all(&bin).expect("bin");
        let out = root.path().join("out");
        let agent = bin.join("agent");
        executable(
            &agent,
            &format!(
                "#!/bin/sh\n{{ pwd -P; printf '[%s]' \"$@\"; }} > '{}'\n",
                out.display()
            ),
        );
        let args: Vec<String> = [
            "it's",
            r"C:\Users\me",
            r"\\d+ and \n",
            r"\'",
            r"\frac{a}{b} \\ \alpha",
            r"a\'b\",
            r"''\\''\",
            "trailing\\",
            "'",
            "\\",
            "two\nlines\n",
            "$HOME `id` $(id) \"q\" ~ * #{session_name} ; |",
            "naïve 日本語",
        ]
        .map(str::to_owned)
        .to_vec();
        // `pwd -P` against the real path: macOS's temp folder is a link to /private/var.
        let expected = format!(
            "{}\n{}",
            std::fs::canonicalize(&folder).expect("real path").display(),
            args.iter().map(|a| format!("[{a}]")).collect::<String>()
        );
        let line = launch_line(&agent.to_string_lossy(), &args);
        let folder = folder.to_string_lossy();
        // Empty when the agent did not run; the assertions name the shell.
        let read = || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !out.exists() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let text = std::fs::read_to_string(&out).unwrap_or_default();
            let _ = std::fs::remove_file(&out);
            text
        };
        let has_tmux = std::process::Command::new("tmux")
            .arg("-V")
            .output()
            .is_ok();
        let script = launch_script().replace("new-session -A", "new-session -d");
        for shell in &shells {
            let run = |tmux: &str, script: &str| {
                std::process::Command::new(shell)
                    .args(["-c", &remote_sh(script, &[&folder, tmux, &line])])
                    .env_remove("TMUX")
                    .env("TMUX_TMPDIR", root.path())
                    .env("HOME", root.path())
                    .env("SHELL", shell)
                    .env("PATH", "/usr/bin:/bin")
                    .output()
                    .expect("shell")
            };
            let ran = run("", &launch_script());
            assert!(
                ran.status.success(),
                "{shell}: {}",
                String::from_utf8_lossy(&ran.stderr)
            );
            assert_eq!(read(), expected, "{shell}, no tmux");
            if !has_tmux {
                continue;
            }
            let ran = run("noyce-test", &script);
            let text = read();
            let _ = std::process::Command::new("tmux")
                .arg("kill-server")
                .env("TMUX_TMPDIR", root.path())
                .output();
            assert!(
                ran.status.success(),
                "{shell} in tmux: {}",
                String::from_utf8_lossy(&ran.stderr)
            );
            assert_eq!(text, expected, "{shell}, in tmux");
        }
    }

    /// The machine check against a real host: `NOYCE_LIVE_SSH` (default `oracle-vm`) through
    /// `NOYCE_LIVE_SSH_EXE` (default `ssh`). Run by hand (`--ignored`); prints paths and exit codes only.
    #[test]
    #[ignore = "needs a real SSH host"]
    fn live_ssh_check() {
        let host = std::env::var("NOYCE_LIVE_SSH").unwrap_or_else(|_| "oracle-vm".into());
        let ssh = std::env::var("NOYCE_LIVE_SSH_EXE").unwrap_or_else(|_| "ssh".into());
        let out = std::process::Command::new(ssh)
            .args([
                "-o",
                "BatchMode=yes",
                &host,
                &remote_sh(&check_script(), &["~"]),
            ])
            .output()
            .expect("ssh");
        println!(
            "{:?}",
            parse_check(&String::from_utf8_lossy(&out.stdout), "now")
        );
    }

    fn line_for(id: &str, model: Option<&str>, prompt: Option<&str>) -> String {
        let agent = remote_agent(id).expect("known agent");
        agent_command_line(
            &format!("/home/dev/bin/{}", agent.cli),
            &launch_words(agent, model, prompt),
        )
    }

    fn resume_for(id: &str) -> String {
        let agent = remote_agent(id).expect("known agent");
        let words: Vec<String> = agent.resume.iter().map(|w| (*w).to_owned()).collect();
        agent_command_line(agent.cli, &words)
    }

    #[test]
    fn agent_lines_quote_model_and_prompt() {
        assert_eq!(
            line_for("claude-code", Some("opus"), Some("fix it's bug")),
            r"/home/dev/bin/claude --model opus 'fix it'\''s bug'"
        );
        assert_eq!(
            line_for("codex", None, Some("-v please")),
            "/home/dev/bin/codex -c check_for_update_on_startup=false -- '-v please'"
        );
    }

    #[test]
    fn every_agent_has_its_own_launch_and_resume_shape() {
        // Same flags Noyce passes when it starts these agents on this computer
        // (`noyce_pty::launch_command`): `--model` for the four main agents, nothing for the
        // generic CLIs. Claude Code and Codex take the first message as their prompt argument;
        // the others get it typed into their terminal.
        let cases = [
            (
                "claude-code",
                "/home/dev/bin/claude --model m 'hi there'",
                "claude --continue",
            ),
            (
                "codex",
                "/home/dev/bin/codex -c check_for_update_on_startup=false --model m 'hi there'",
                "codex resume --last -c check_for_update_on_startup=false",
            ),
            ("antigravity", "/home/dev/bin/agy --model m", "agy"),
            ("opencode", "/home/dev/bin/opencode --model m", "opencode"),
            ("generic-cli:aider", "/home/dev/bin/aider", "aider"),
            ("generic-cli:goose", "/home/dev/bin/goose", "goose"),
            ("generic-cli:cline", "/home/dev/bin/cline", "cline"),
            ("generic-cli:gemini", "/home/dev/bin/gemini", "gemini"),
        ];
        for (id, launch, resume) in cases {
            assert_eq!(line_for(id, Some("m"), Some("hi there")), launch, "{id}");
            assert_eq!(resume_for(id), resume, "{id}");
        }
        assert_eq!(remote_agent("claude").map(|a| a.id), Some("claude-code"));
        assert_eq!(remote_agent("agy").map(|a| a.id), Some("antigravity"));
        assert_eq!(
            remote_agent("generic-cli:opencode").map(|a| a.id),
            Some("opencode")
        );
        assert!(remote_agent("terminal").is_none());
        assert!(remote_agent("generic-cli:rm").is_none());
        // The check probes every agent's CLI.
        for agent in AGENTS {
            assert!(check_script().contains(agent.cli), "{}", agent.cli);
            assert!(!install_hint(agent.cli, "box").contains('\u{2014}'));
        }
    }

    #[test]
    fn typed_messages_keep_lines_only_inside_a_bracketed_paste() {
        assert_eq!(
            typed_message("fix\nthe bug\x1b[201~", true),
            "\x1b[200~fix\nthe bug[201~\x1b[201~"
        );
        assert_eq!(typed_message("fix\r\n\nthe bug", false), "fix the bug");
    }

    #[test]
    fn interactive_args_force_a_tty_and_strict_host_keys() {
        let args = interactive_args(&target(), "sh -lc true".into());
        assert_eq!(&args[..3], ["-t", "-e", "none"]);
        assert!(args.contains(&"StrictHostKeyChecking=yes".to_owned()));
        assert!(args.contains(&"BatchMode=yes".to_owned()));
        assert!(args.contains(&"2222".to_owned()));
        assert_eq!(args.last().map(String::as_str), Some("sh -lc true"));
        assert_eq!(args[args.len() - 2], "dev@devbox");
    }

    #[test]
    fn tmux_names_round_trip_and_reject_foreign_sessions() {
        let name = tmux_name("ssh-1733");
        assert_eq!(name, "noyce-ssh-1733");
        assert_eq!(session_of_tmux(&name), Some("ssh-1733"));
        assert_eq!(session_of_tmux("work"), None);
        assert_eq!(session_of_tmux("noyce-claude-1"), None);
        assert_eq!(session_of_tmux("noyce-ssh-1;rm"), None);
    }

    #[test]
    fn tmux_list_parsing_handles_no_server_and_no_tmux() {
        assert_eq!(parse_tmux_list("NOYCE-NO-TMUX\n"), None);
        let list = parse_tmux_list(
            "motd\n\u{1e}NOYCE-LIST\u{1e}\n1733300000 1 noyce-ssh-1\n1733300001 0 my work\n",
        )
        .expect("tmux");
        assert_eq!(list.len(), 2);
        assert!(list[0].attached);
        assert_eq!(list[0].created, Some(1_733_300_000));
        assert_eq!(list[1].name, "my work");
        assert!(!list[1].attached);
        assert_eq!(
            parse_tmux_list("\u{1e}NOYCE-LIST\u{1e}\n"),
            Some(Vec::new())
        );
    }

    #[test]
    fn check_parsing_reads_agents_tmux_and_folder() {
        let out = "Welcome!\n\u{1e}NOYCE-CHECK\u{1e}\nfolder=/home/dev/my project\nagent=claude=/home/dev/.local/bin/claude\nagent=codex=codex: aliased\ntmux=/usr/bin/tmux\ngit=yes\nfolder_exists=yes\ngit_repo=yes\nsystem=Linux x86_64\n";
        let check = parse_check(out, "2026-12-04T00:00:00Z").expect("check");
        assert!(check.reachable);
        assert_eq!(check.folder.as_deref(), Some("/home/dev/my project"));
        assert_eq!(check.agents.len(), 1, "a non-path answer is not an install");
        assert_eq!(
            check.agent_path("claude"),
            Some("/home/dev/.local/bin/claude")
        );
        assert_eq!(check.tmux.as_deref(), Some("/usr/bin/tmux"));
        assert!(check.git && check.folder_exists && check.git_repo && !check.plain_folder);
        let plain = out.replace("git_repo=yes", "plain_folder=yes");
        let plain = parse_check(&plain, "2026-12-04T00:00:00Z").expect("check");
        assert!(plain.plain_folder && !plain.git_repo);
        assert_eq!(check.system.as_deref(), Some("Linux x86_64"));
        assert!(parse_check("no marker", "x").is_none());
    }

    /// Phase 2: each agent on a machine reads as Ready only when its own sign-in check said so.
    /// Agents without a check Noyce has verified say "not checked", never Ready.
    #[test]
    fn machine_agents_read_ready_only_from_their_own_sign_in_check() {
        let out = "\u{1e}NOYCE-CHECK\u{1e}\nagent=claude=/usr/bin/claude\nagent=codex=/usr/bin/codex\nagent=agy=/usr/bin/agy\nagent=opencode=/usr/bin/opencode\nsignin=claude=0\nsignin=codex=1\nsignin=agy=124\nsignin=opencode=0\nsignin=gemini=0\n";
        let check = parse_check(out, "2026-12-16T00:00:00Z").expect("check");
        let rows = setup_rows(&check);
        let state = |cli: &str| {
            rows.iter()
                .find(|row| row["cli"] == cli)
                .map(|row| row["state"].as_str().unwrap_or_default().to_owned())
                .unwrap_or_default()
        };
        assert_eq!(state("claude"), "ready");
        assert_eq!(state("codex"), "sign_in_required");
        assert_eq!(
            state("agy"),
            "error",
            "a check that timed out is not a sign-in answer"
        );
        assert_eq!(
            state("opencode"),
            "not_checked",
            "no verified check: never ready by guess"
        );
        assert_eq!(
            state("gemini"),
            "not_installed",
            "a sign-in line alone is not an install"
        );
        assert_eq!(rows.len(), AGENTS.len());
        let codex = rows
            .iter()
            .find(|row| row["cli"] == "codex")
            .expect("codex");
        assert_eq!(codex["sign_in"], "codex login --device-auth");
        assert_eq!(codex["status_check"], "codex login status");
        // Older saved checks have no sign-in field and still load.
        let old: TargetCheck = serde_json::from_str(
            r#"{"reachable":true,"checked_at":"x","agents":[{"id":"claude","path":"/c"}]}"#,
        )
        .expect("old check");
        assert_eq!(old.agents[0].signed_in, None);
        assert_eq!(check_view(&old)["setup"][0]["state"], "not_checked");
    }

    /// The sign-in checks keep the account to the machine: only exit codes come back, nothing
    /// reads from the terminal, and each is bounded in time.
    #[test]
    fn sign_in_checks_send_back_exit_codes_only() {
        let script = check_script();
        for cli in ["claude", "codex", "agy"] {
            let line = script
                .lines()
                .find(|line| line.contains(&format!("noyce_find {cli})")))
                .expect(cli);
            assert!(line.contains("</dev/null >/dev/null 2>&1"), "{line}");
            assert!(line.contains("$t "), "{line}");
        }
        assert!(script.contains(r#"t="timeout 10""#));
        assert!(!script.contains("opencode auth"), "no unverified checks");
        for agent in AGENTS {
            let setup = agent_setup(agent.cli);
            assert!(!setup.install.contains('\u{2014}') && !setup.sign_in.contains('\u{2014}'));
        }
    }

    /// "Which repos are on my VM?": Jake could name the machine and nothing on it.
    #[cfg(unix)]
    #[test]
    fn the_folders_and_repositories_on_a_machine_are_listed() {
        let home = tempfile::tempdir().expect("home");
        for path in [
            "my shop/.git",
            "code/api/.git",
            "code/api/node_modules/dep/.git",
            "notes",
            ".cache/tool/.git",
        ] {
            std::fs::create_dir_all(home.path().join(path)).expect(path);
        }
        std::fs::write(home.path().join("todo.txt"), "x").expect("file");
        let list = |folder: &str| {
            let line = remote_sh(FOLDERS_SCRIPT, &[folder]);
            let home = sh_quote(&home.path().to_string_lossy());
            let out = local_sh(&format!("HOME={home}; export HOME; {line}"));
            (
                out.status.code(),
                parse_folders(&String::from_utf8_lossy(&out.stdout)),
            )
        };
        let (code, found) = list("~");
        assert_eq!(code, Some(0));
        assert_eq!(found["folders"], json!(["code", "my shop", "notes"]));
        assert_eq!(found["repositories"], json!(["code/api", "my shop"]));
        assert_eq!(
            found["path"],
            json!(home.path().canonicalize().expect("real"))
        );
        assert_eq!(found["cut"], false);
        let (_, inside) = list("~/my shop");
        assert_eq!(inside["folders"], json!([]));
        assert_eq!(inside["repositories"], json!(["."]));
        assert_eq!(list("~/gone").0, Some(97));
    }

    #[test]
    fn worktree_list_marks_main_and_noyce_worktrees() {
        let out = "\u{1e}NOYCE-WT\u{1e}\nworktree /srv/app\nHEAD aaa\nbranch refs/heads/main\n\nworktree /home/dev/.noyce/worktrees/checkouts/ssh-42/app\nHEAD bbb\nbranch refs/heads/noyce/ssh-42\n\nworktree /srv/other wt\nHEAD ccc\ndetached\n";
        let list = parse_worktrees(out);
        assert_eq!(list.len(), 3);
        assert!(list[0].main && !list[0].noyce);
        assert_eq!(list[1].branch.as_deref(), Some("noyce/ssh-42"));
        assert_eq!(list[1].session_id.as_deref(), Some("ssh-42"));
        assert!(list[1].noyce && !list[1].main);
        assert_eq!(list[2].path, "/srv/other wt");
        assert_eq!(list[2].branch, None);
    }

    #[test]
    fn worktree_fields_are_read_after_the_marker() {
        let out = "noise path=/wrong\n\u{1e}NOYCE-WT\u{1e}\npath=/h/.noyce/worktrees/checkouts/ssh-1/app\ncwd=/h/.noyce/worktrees/checkouts/ssh-1/app/sub\n";
        let marker = "\u{1e}NOYCE-WT\u{1e}";
        assert_eq!(
            field(out, marker, "path"),
            Some("/h/.noyce/worktrees/checkouts/ssh-1/app")
        );
        assert!(field(out, marker, "cwd").is_some_and(|cwd| cwd.ends_with("/sub")));
        assert_eq!(field(out, marker, "base"), None);
    }

    #[test]
    fn workspace_labels_name_the_host() {
        assert_eq!(
            workspace_label(&target(), "/home/dev/my project"),
            "ssh://dev@devbox:2222/home/dev/my project"
        );
        let plain = SshTarget {
            port: None,
            user: None,
            ..target()
        };
        assert_eq!(workspace_label(&plain, "srv"), "ssh://devbox/srv");
    }

    /// Issue #711: every folder on a saved SSH machine or VM that had a chat is a project a new chat
    /// can start in, listed with its machine and folder, by the endpoint and by Remote alike.
    #[tokio::test]
    async fn projects_list_ssh_machine_and_vm_folders_with_their_place() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt as _;
        let mut db = Database::open_in_memory().expect("db");
        let devbox = target();
        let vm = SshTarget {
            id: "vm1".into(),
            host: "10.0.0.135".into(),
            user: Some("ubuntu".into()),
            port: None,
            cwd: "~".into(),
            name: Some("oracle-vm".into()),
        };
        db.conn_execute_pref(
            "ssh_targets",
            &serde_json::to_string(&[&devbox, &vm]).expect("targets"),
        )
        .expect("targets saved");
        let chat = |id: &str, target: &str, folder: &str, at: &str| RemoteSession {
            session_id: id.into(),
            target_id: target.into(),
            agent: "codex".into(),
            folder: folder.into(),
            tmux: None,
            worktree: None,
            title: "t".into(),
            started_at: at.into(),
            attached_at: at.into(),
            state: "ended".into(),
            note: None,
            attempts: 0,
        };
        let mut tree = chat(
            "ssh-3",
            "t1",
            "/home/dev/app/.noyce-worktrees/ssh-3",
            "2026-12-03T10:00:00Z",
        );
        tree.agent = "claude-code".into();
        tree.worktree = Some(RemoteWorktree {
            path: "/home/dev/app/.noyce-worktrees/ssh-3".into(),
            branch: "noyce/ssh-3".into(),
            base_commit: "abc".into(),
            repo: "/home/dev/app".into(),
            base_branch: "main".into(),
        });
        store_sessions(
            &db,
            &[
                chat("ssh-1", "t1", "/home/dev/app", "2026-12-01T10:00:00Z"),
                chat("ssh-2", "vm1", "/home/ubuntu/Shop", "2026-12-02T10:00:00Z"),
                tree,
                chat("ssh-4", "gone", "/srv/old", "2026-12-04T10:00:00Z"),
            ],
        )
        .expect("sessions");
        // The chat rows a launch writes land in the very project the list names.
        save_chat_rows(
            &mut db,
            &vm,
            "ssh-2",
            "Codex on oracle-vm",
            &workspace_label(&vm, "/home/ubuntu/Shop"),
            "/home/ubuntu/Shop",
            1,
            chrono::Utc::now(),
            true,
        )
        .expect("chat rows");
        let session_project = db
            .list_active_sessions(10)
            .expect("sessions")
            .into_iter()
            .find(|s| s.id == "ssh-2")
            .expect("session")
            .project_id;

        let rows = project_rows(&db);
        assert_eq!(
            rows.len(),
            2,
            "a removed machine's folder is not offered: {rows:?}"
        );
        // Newest first; the worktree chat counts for the folder it was cut from.
        assert_eq!(
            rows[0].place,
            Some(noyce_core::place::Place::Ssh {
                machine_id: "t1".into(),
                machine: "devbox".into(),
                folder: "/home/dev/app".into(),
                workspace: "ssh://dev@devbox:2222/home/dev/app".into(),
            })
        );
        assert_eq!(rows[0].agents, ["codex", "claude-code"]);
        assert_eq!(rows[0].repo_root, "", "never a local folder");
        assert_eq!(rows[0].cost_basis, noyce_core::TrustLevel::Unknown);
        assert_eq!(
            rows[1].place,
            Some(noyce_core::place::Place::Ssh {
                machine_id: "vm1".into(),
                machine: "oracle-vm".into(),
                folder: "/home/ubuntu/Shop".into(),
                workspace: "ssh://ubuntu@10.0.0.135/home/ubuntu/Shop".into(),
            })
        );
        assert_eq!(rows[1].id, session_project);

        let db = Arc::new(AsyncMutex::new(db));
        let app = crate::api::build_router(crate::api::AppState {
            db: Arc::clone(&db),
            bearer_token: "test-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let get = |path: &str| {
            Request::builder()
                .uri(path)
                .header("Host", "127.0.0.1:41738")
                .header("Authorization", "Bearer test-token")
                .body(Body::empty())
                .expect("request")
        };
        let response = app
            .clone()
            .oneshot(get("/api/v1/projects?range=all&ssh=true"))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 100_000)
            .await
            .expect("body");
        let listed: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(listed.as_array().map(Vec::len), Some(2), "{listed}");
        assert_eq!(
            listed[1]["place"],
            json!({"kind": "ssh", "machine_id": "vm1", "machine": "oracle-vm", "folder": "/home/ubuntu/Shop", "workspace": "ssh://ubuntu@10.0.0.135/home/ubuntu/Shop"})
        );
        assert_eq!(listed[1]["name"], "shop");
        // The usage report (Insights) stays a report of measured usage.
        let response = app
            .oneshot(get("/api/v1/projects?range=all"))
            .await
            .expect("response");
        let body = axum::body::to_bytes(response.into_body(), 100_000)
            .await
            .expect("body");
        assert_eq!(
            serde_json::from_slice::<Value>(&body).expect("json"),
            json!([])
        );
        // The phone reads the same list over Remote.
        let reply = crate::remote::dispatch(&db, json!({"type": "projects"})).await;
        assert_eq!(reply["type"], "projects", "{reply}");
        assert_eq!(reply["projects"], listed);
    }

    #[test]
    fn a_remote_chat_belongs_to_a_project_named_for_its_folder() {
        for (user, folder, name) in [
            (Some("dev"), "/home/dev", "dev"),
            (None, "/home/ubuntu", "ubuntu"),
        ] {
            let mut db = Database::open_in_memory().expect("db");
            let machine = SshTarget {
                host: "noyce-oci".into(),
                user: user.map(str::to_owned),
                port: None,
                name: Some("oci-vm".into()),
                ..target()
            };
            let workspace = workspace_label(&machine, folder);
            save_chat_rows(
                &mut db,
                &machine,
                "ssh-1",
                "Codex on oci-vm",
                &workspace,
                folder,
                1,
                chrono::Utc::now(),
                true,
            )
            .expect("saved");
            // The ingest sweep that recomputes projects must leave a folder-less SSH project be.
            noyce_ingest::reproject_all(&mut db).expect("reprojected");
            let rows = db.list_active_sessions(10).expect("sessions");
            let row = rows.iter().find(|s| s.id == "ssh-1").expect("listed");
            let projects = db.list_projects().expect("projects");
            let project = projects
                .iter()
                .find(|p| p.id == row.project_id)
                .expect("project");
            assert_eq!(project.name, name);
        }
        assert_eq!(
            crate::ssh::machine_name(&SshTarget {
                name: Some("oci-vm".into()),
                ..target()
            }),
            "oci-vm"
        );
        assert_eq!(
            crate::ssh::machine_name(&SshTarget {
                name: Some("  ".into()),
                ..target()
            }),
            "devbox"
        );
    }

    #[test]
    fn a_machine_has_one_terminal_kept_apart_from_chats_and_workspaces() {
        let id = machine_terminal_id(&target());
        assert_eq!(id, machine_terminal_id(&target()));
        assert!(id.starts_with("machine-terminal-") && id.len() == "machine-terminal-".len() + 16);
        let other = SshTarget {
            cwd: "/srv".into(),
            ..target()
        };
        assert_ne!(id, machine_terminal_id(&other));
        let tmux = machine_terminal_tmux(&id);
        assert!(tmux.starts_with("noyce-term-m"));
        // Never listed as a chat's agent, and never the name of a workspace shell.
        assert_eq!(session_of_tmux(&tmux), None);
        assert_ne!(tmux, crate::ssh_host::terminal_tmux(&id));
    }

    #[test]
    fn client_end_tells_a_drop_from_a_stop_and_a_finish() {
        let at = "2026-12-04T10:00:00+00:00";
        let info = |reason, code, when: &str| noyce_pty::ExitInfo {
            reason,
            at: when.into(),
            resumed: false,
            resume_error: None,
            exit_code: code,
            at_start: false,
        };
        use noyce_pty::ExitReason::{Exited, HostLost, Stopped};
        let later = "2026-12-04T10:05:00+00:00";
        assert_eq!(
            client_end(Some(&info(Stopped, None, later)), at),
            ClientEnd::Stopped
        );
        assert_eq!(
            client_end(Some(&info(Exited, Some(255), later)), at),
            ClientEnd::ConnectionLost
        );
        assert_eq!(
            client_end(Some(&info(HostLost, None, later)), at),
            ClientEnd::ConnectionLost
        );
        assert_eq!(
            client_end(Some(&info(Exited, Some(0), later)), at),
            ClientEnd::Finished
        );
        // An exit recorded before this attach belongs to the previous connection.
        assert_eq!(
            client_end(
                Some(&info(Stopped, Some(0), "2026-12-04T09:00:00+00:00")),
                at
            ),
            ClientEnd::ConnectionLost
        );
        assert_eq!(client_end(None, at), ClientEnd::ConnectionLost);
    }

    #[test]
    fn hints_say_what_to_install_without_em_dashes() {
        let hint = install_hint("claude", "dev@devbox");
        assert!(hint.contains("curl -fsSL https://claude.ai/install.sh | bash"));
        assert!(tmux_missing("dev@devbox").contains("sudo apt install tmux"));
        for text in [hint, tmux_missing("x")] {
            assert!(!text.contains('\u{2014}'));
        }
    }

    #[test]
    fn rejects_paths_that_leave_the_repository() {
        assert!(valid_rel_path("src/main.rs"));
        assert!(valid_rel_path("dir with space/it's.rs"));
        assert!(!valid_rel_path("../etc/passwd"));
        assert!(!valid_rel_path("/etc/passwd"));
        assert!(!valid_rel_path(""));
    }

    #[cfg(unix)]
    #[test]
    fn changes_script_reads_a_real_repository_with_odd_names() {
        let dir = tempfile::tempdir().expect("dir");
        let repo = dir.path().join("my repo");
        std::fs::create_dir(&repo).expect("repo");
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .output()
                .expect("git");
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.email", "t@example.com"]);
        git(&["config", "user.name", "T"]);
        git(&["config", "commit.gpgsign", "false"]);
        std::fs::write(repo.join("a file.txt"), "one\n").expect("write");
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "init"]);
        std::fs::write(repo.join("a file.txt"), "one\ntwo\n").expect("write");
        std::fs::write(repo.join("it's new.txt"), "fresh\n").expect("write");
        let out = local_sh(&remote_sh(
            &changes_script(),
            &[&repo.to_string_lossy(), "HEAD", ""],
        ));
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("\u{1e}NOYCE-STATUS\u{1e}## main"),
            "{stdout}"
        );
        assert!(stdout.contains("+two"), "{stdout}");
        assert!(stdout.contains("+fresh"), "{stdout}");
    }

    #[cfg(unix)]
    #[test]
    fn changes_for_one_file_forward_context_and_the_old_name() {
        let dir = tempfile::tempdir().expect("dir");
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).expect("repo");
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .output()
                .expect("git");
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.email", "t@example.com"]);
        git(&["config", "user.name", "T"]);
        git(&["config", "commit.gpgsign", "false"]);
        let long: String = (1..=40).map(|n| format!("line {n}\n")).collect();
        std::fs::write(repo.join("long.txt"), &long).expect("write");
        std::fs::write(repo.join("before it's.txt"), &long).expect("write");
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "init"]);
        // Two changes far apart: two hunks usually, one hunk from line 1 for the whole file.
        std::fs::write(
            repo.join("long.txt"),
            long.replace("line 3\n", "line three\n")
                .replace("line 38\n", "line 38   \n"),
        )
        .expect("write");
        git(&["mv", "before it's.txt", "after it's.txt"]);
        let read = |request: Value| {
            let query = ChangesQuery::from_request(&request);
            let [path, context, old] = query.script_args().expect("valid");
            let out = local_sh(&remote_sh(
                &changes_script(),
                &[&repo.to_string_lossy(), "HEAD", &path, &context, &old],
            ));
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            section(&String::from_utf8_lossy(&out.stdout), "DIFF").to_owned()
        };
        let hunks = |diff: &str| diff.lines().filter(|l| l.starts_with("@@ ")).count();
        let short = read(json!({"path": "long.txt"}));
        assert_eq!(
            hunks(&short),
            2,
            "three lines of context by default: {short}"
        );
        // What the diff pane asks for to unfold unchanged lines: one hunk from line 1 on both
        // sides, the shape it accepts, with the whitespace-only change kept for its toggle.
        let whole = read(json!({"path": "long.txt", "context": 1_000_000_u64}));
        assert_eq!(hunks(&whole), 1, "{whole}");
        assert!(whole.contains("\n@@ -1,40 +1,40 @@"), "{whole}");
        assert!(
            whole.contains(" line 1\n") && whole.contains(" line 40\n"),
            "{whole}"
        );
        assert!(whole.contains("\n+line 38   \n"), "{whole}");
        let renamed = read(json!({"path": "after it's.txt", "old_path": "before it's.txt"}));
        assert!(renamed.contains("rename from before it's.txt"), "{renamed}");
        assert!(renamed.contains("rename to after it's.txt"), "{renamed}");

        assert_eq!(
            ChangesQuery::from_request(&json!({"path": "a", "context": 5_000_000_u64})).context,
            Some(MAX_DIFF_CONTEXT)
        );
        // Context and the old name only describe one file.
        assert_eq!(
            ChangesQuery::from_request(&json!({"context": 9, "old_path": "x"})),
            ChangesQuery::default()
        );
        assert!(
            ChangesQuery::from_request(&json!({"path": "a", "old_path": "../a"}))
                .script_args()
                .is_none()
        );
        assert!(
            ChangesQuery::from_request(&json!({"path": "/etc/passwd"}))
                .script_args()
                .is_none()
        );
    }

    /// A local stand-in for ssh: `node -e <script>`, or `None` when node is not installed.
    fn stand_in(script: &str) -> Option<tokio::process::Command> {
        let node_ok = std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
        if !node_ok {
            eprintln!("node is not installed; the piped run tests need it");
            return None;
        }
        let mut command = tokio::process::Command::new("node");
        command.arg("-e").arg(script);
        Some(command)
    }

    #[tokio::test]
    async fn output_is_drained_while_a_large_input_is_still_being_written() {
        // Prints far more than a pipe holds before it reads any input.
        let Some(command) = stand_in(
            "process.stdout.write('b'.repeat(4 << 20), () => { let n = 0; process.stdin.on('data', d => n += d.length); process.stdin.on('end', () => { process.stderr.write('read ' + n); process.exit(0); }); });",
        ) else {
            return;
        };
        let input = vec![b'i'; 4 << 20];
        let output = tokio::time::timeout(
            Duration::from_secs(60),
            run_piped(command, Some(input), MAX_REMOTE_STDOUT, MAX_REMOTE_STDERR),
        )
        .await
        .expect("no deadlock")
        .expect("ran");
        assert!(output.status.success());
        assert_eq!(output.stdout.len(), 4 << 20);
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!("read {}", 4 << 20)
        );
    }

    #[tokio::test]
    async fn output_past_its_cap_stops_the_run_and_stderr_is_kept_short() {
        let Some(command) = stand_in("process.stdout.write('o'.repeat(1 << 20));") else {
            return;
        };
        let refused = run_piped(command, None, 64 * 1024, 1024).await;
        assert!(matches!(refused, Err(PipeError::TooLarge)), "{refused:?}");

        let Some(command) =
            stand_in("process.stderr.write('e'.repeat(1 << 20)); process.stdout.write('done');")
        else {
            return;
        };
        let output = run_piped(command, None, 64 * 1024, 1024)
            .await
            .expect("ran");
        assert_eq!(output.stdout, b"done");
        assert_eq!(output.stderr.len(), 1024);
    }

    #[tokio::test]
    async fn a_time_limit_ends_a_run_that_never_finishes() {
        let Some(command) = stand_in("setTimeout(() => {}, 120000);") else {
            return;
        };
        let started = std::time::Instant::now();
        let timed_out = tokio::time::timeout(
            Duration::from_secs(2),
            run_piped(command, Some(b"x".to_vec()), 1024, 1024),
        )
        .await;
        assert!(timed_out.is_err());
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// Over SSH an agent that speaks ACP is refused with the reason and what to do, before the
    /// machine is asked anything.
    #[tokio::test]
    async fn an_acp_agent_is_refused_on_a_machine_with_the_reason() {
        let db: super::Db = std::sync::Arc::new(tokio::sync::Mutex::new(
            noyce_store::Database::open_in_memory().expect("db"),
        ));
        {
            let guard = db.lock().await;
            guard
                .conn_execute_pref(
                    "ssh_targets",
                    r#"[{"id":"vm","host":"vm.example","cwd":"/srv/app"}]"#,
                )
                .expect("machine");
            guard
                .save_generic_cli_profiles(&[serde_json::json!({
                    "id": "cli-1", "name": "Mine", "command": "mine", "args": ["--acp"]
                })])
                .expect("profile");
        }
        let reply = super::launch(
            &db,
            &serde_json::json!({"type": "ssh_launch", "target_id": "vm", "agent": "cli:cli-1"}),
        )
        .await;
        let text = reply.to_string();
        assert!(
            text.contains("Mine speaks the Agent Client Protocol"),
            "{text}"
        );
    }

    #[test]
    fn profile_command_line_quotes_env_and_args_without_bypass_flags() {
        let mut profile = noyce_adapters::generic_cli::Profile {
            name: "Aider CI".into(),
            command: "aider".into(),
            args: vec!["--no-auto-commits".into(), "two words".into()],
            ..noyce_adapters::generic_cli::Profile::default()
        };
        profile.env.insert("FOO".into(), "bar baz".into());
        assert!(crate::api::generic_cli::validate(&profile).is_ok());
        assert!(!crate::api::generic_cli::is_windows_program(
            &profile.command
        ));
        let line = super::profile_command_line(&profile);
        assert!(
            line.contains("env 'FOO=bar baz' aider --no-auto-commits 'two words'"),
            "{line}"
        );
        assert!(!line.contains("dangerously") && !line.contains("yolo"));

        let mut bad = profile.clone();
        bad.args
            .push("--dangerously-bypass-approvals-and-sandbox".into());
        assert!(crate::api::generic_cli::validate(&bad).is_err());
        assert!(crate::api::generic_cli::is_windows_program(
            r"C:\tools\aider.exe"
        ));
    }

    #[cfg(unix)]
    #[test]
    fn remote_profile_working_folder_cannot_escape_through_a_symlink() {
        let folder = tempfile::tempdir().expect("worktree");
        let outside = tempfile::tempdir().expect("outside");
        std::os::unix::fs::symlink(outside.path(), folder.path().join("linked")).expect("symlink");
        let profile = noyce_adapters::generic_cli::Profile {
            name: "Check".into(),
            command: "touch".into(),
            args: vec!["escaped".into()],
            directory: "linked".into(),
            ..Default::default()
        };
        let output = std::process::Command::new("sh")
            .args(["-c", &profile_command_line(&profile)])
            .current_dir(folder.path())
            .output()
            .expect("shell");
        assert_eq!(output.status.code(), Some(97));
        assert!(!outside.path().join("escaped").exists());
    }

    #[cfg(unix)]
    #[test]
    fn remote_run_retains_exit_status_and_does_not_erase_finished_report() {
        let folder = tempfile::tempdir().expect("folder");
        for code in [0, 7] {
            let line = unattended_line(&format!(
                "printf 'Finished checks' > .noyce/automation/REPORT.md; exit {code}"
            ));
            let result = std::process::Command::new("sh")
                .args(["-c", &line])
                .current_dir(folder.path())
                .status()
                .expect("run shell");
            assert_eq!(result.code(), Some(code));
            assert_eq!(
                std::fs::read_to_string(folder.path().join(".noyce/automation/EXIT"))
                    .expect("exit"),
                format!("{code}\n")
            );
            assert_eq!(
                std::fs::read_to_string(folder.path().join(".noyce/automation/REPORT.md"))
                    .expect("report"),
                "Finished checks"
            );
        }
    }
}
