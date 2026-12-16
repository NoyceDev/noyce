//! How a slash command typed in a Noyce chat runs, for every agent.
//!
//! The command list itself comes from the agent where it can say (Claude Code's `initialize`
//! reply, Antigravity's ACP `available_commands_update`) and from the folders its CLI reads. This
//! module adds the built-ins an agent's own screen offers but does not report, and decides for
//! each command whether it is sent as a prompt, answered by Noyce, or needs the agent's terminal.
//! Pure: no I/O.

use serde::Serialize;

/// How one command runs in a given chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Run {
    /// Sent to the agent as typed; its reply shows in the chat.
    Prompt,
    /// Runs in the agent's own terminal screen; its output shows there, not in the chat.
    Terminal,
    /// Noyce answers it from data it already has (limits and usage).
    Limits,
}

/// How the chat's agent is hosted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Host {
    /// The agent's own terminal app runs in a Noyce terminal; typed text reaches its screen.
    Terminal,
    /// Noyce speaks the agent's protocol (Codex app-server, ACP); there is no agent screen.
    Protocol,
}

/// A built-in the agent's screen lists but does not report through its protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Builtin {
    /// Name without the slash.
    pub name: &'static str,
    /// One line, as the agent's screen shows it.
    pub description: &'static str,
}

const fn b(name: &'static str, description: &'static str) -> Builtin {
    Builtin { name, description }
}

/// Claude Code built-ins that open a panel or change the terminal app. Its `initialize` reply
/// already lists the ones that also work headless (`compact`, `clear`, `model`, `usage`, ...).
const CLAUDE: &[Builtin] = &[
    b("add-dir", "Add a working directory"),
    b("bashes", "List and manage background tasks"),
    b("cost", "Show the total cost and duration of this session"),
    b("exit", "Exit the REPL"),
    b(
        "export",
        "Export the conversation to a file or the clipboard",
    ),
    b("feedback", "Submit feedback about Claude Code"),
    b("help", "Show help and available commands"),
    b("hooks", "Manage hook configurations for tool events"),
    b("ide", "Manage IDE integrations and show status"),
    b(
        "install-github-app",
        "Set up Claude GitHub Actions for a repository",
    ),
    b("keybindings", "Open or create your keybindings file"),
    b("login", "Sign in with your Anthropic account"),
    b("logout", "Sign out from your Anthropic account"),
    b("memory", "Edit Claude memory files"),
    b("output-style", "Set the output style"),
    b("permissions", "Manage allow and deny tool permission rules"),
    b("plugin", "Manage Claude Code plugins"),
    b("pr-comments", "Get comments from a GitHub pull request"),
    b("privacy-settings", "View and update your privacy settings"),
    b("release-notes", "View release notes"),
    b("resume", "Resume a conversation"),
    b(
        "rewind",
        "Restore the code and conversation to a previous point",
    ),
    b("status", "Show version, model, account and connectivity"),
    b("statusline", "Set up the status line"),
    b(
        "terminal-setup",
        "Install the Shift+Enter key binding for newlines",
    ),
    b("theme", "Change the theme"),
    b("todos", "List the current todo items"),
    b("upgrade", "Upgrade to a higher plan"),
    b("vim", "Toggle between Vim and Normal editing modes"),
];

/// Claude commands whose reply is a panel in the terminal app, not a chat message.
const CLAUDE_PANELS: &[&str] = &[
    "agents",
    "config",
    "context",
    "cost",
    "doctor",
    "help",
    "mcp",
    "model",
    "status",
    "usage",
    "color",
    "effort",
    "fast",
    "rename",
    "autocompact",
    "reload-skills",
    "heapdump",
    "insights",
];

/// Codex built-ins, as its terminal app lists them (codex-cli 0.172). The app-server protocol
/// has no command list, so this table is the source; custom prompts come from disk.
const CODEX: &[Builtin] = &[
    b("model", "Choose what model and reasoning effort to use"),
    b("permissions", "Choose what Codex is allowed to do"),
    b("review", "Review my current changes and find issues"),
    b("new", "Start a new chat during a conversation"),
    b(
        "init",
        "Create an AGENTS.md file with instructions for Codex",
    ),
    b(
        "compact",
        "Summarize conversation to prevent hitting the context limit",
    ),
    b("plan", "Switch to Plan mode"),
    b("goal", "Set or view the goal for a long-running task"),
    b("diff", "Show git diff (including untracked files)"),
    b("mention", "Mention a file"),
    b(
        "status",
        "Show current session configuration and token usage",
    ),
    b("usage", "View account usage or use a usage limit reset"),
    b(
        "skills",
        "Use skills to improve how Codex performs specific tasks",
    ),
    b("mcp", "List MCP tools"),
    b("apps", "Manage apps"),
    b("plugins", "Browse plugins"),
    b("hooks", "View and manage lifecycle hooks"),
    b("memories", "Configure memory use and generation"),
    b("experimental", "Toggle experimental features"),
    b("resume", "Resume a saved chat"),
    b("fork", "Fork the current chat"),
    b("side", "Start a side conversation in an ephemeral fork"),
    b("rename", "Rename the current thread"),
    b("archive", "Archive this session"),
    b("copy", "Copy the last response or part of it"),
    b("export", "Export the conversation as markdown"),
    b(
        "ide",
        "Include current selection, open files, and other context from your IDE",
    ),
    b("keymap", "Remap terminal shortcuts"),
    b("vim", "Toggle Vim mode for the composer"),
    b("theme", "Choose a syntax highlighting theme"),
    b(
        "statusline",
        "Configure which items appear in the status line",
    ),
    b(
        "debug-config",
        "Show config layers and requirement sources for debugging",
    ),
    b("cd", "Change the current working directory"),
    b("pwd", "Show the current working directory"),
    b("ps", "List background terminals"),
    b("clear", "Clear the terminal and start a new chat"),
    b("feedback", "Send logs to maintainers"),
    b("logout", "Log out of Codex"),
    b("quit", "Exit Codex"),
    b("exit", "Exit Codex"),
];

/// Codex commands that start an agent turn, so the reply lands in the chat.
const CODEX_TURNS: &[&str] = &["review", "init", "compact", "goal", "plan"];

/// OpenCode built-ins from its documentation; it runs only in a terminal in Noyce. Compact is
/// left out: its screen does not run a typed `/compact` (see `noyce_pty::supports_compact`).
const OPENCODE: &[Builtin] = &[
    b("details", "Toggle tool execution details"),
    b("editor", "Open an external editor to compose a message"),
    b("exit", "Exit OpenCode"),
    b("export", "Export the conversation to Markdown"),
    b("help", "Show the help dialog"),
    b("init", "Create or update the AGENTS.md file"),
    b("models", "List available models"),
    b("new", "Start a new session"),
    b("redo", "Redo a previously undone message"),
    b("sessions", "List and switch between sessions"),
    b("share", "Share the current session"),
    b("themes", "List available themes"),
    b("undo", "Undo the last message"),
    b("unshare", "Unshare the current session"),
];

const OPENCODE_TURNS: &[&str] = &["init"];

/// Built-ins the agent's screen offers that its protocol does not report.
#[must_use]
pub fn builtins(agent: &str) -> &'static [Builtin] {
    match agent {
        "claude-code" | "claude" => CLAUDE,
        "codex" => CODEX,
        "opencode" => OPENCODE,
        _ => &[],
    }
}

/// Splits `/name args` into its name and arguments; `None` when `text` is not a slash command.
#[must_use]
pub fn parse(text: &str) -> Option<(&str, &str)> {
    let rest = text.trim_start().strip_prefix('/')?;
    let (name, args) = rest
        .split_once(char::is_whitespace)
        .map_or((rest, ""), |(name, args)| (name, args.trim()));
    let valid = !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'));
    valid.then_some((name, args))
}

/// Extracts `<command>` from `!<command>` shell mode; `None` when `text` is not a shell command.
#[must_use]
pub fn shell_command(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix('!')?;
    let cmd = rest.trim();
    (!cmd.is_empty()).then_some(cmd)
}

/// Turns a `!<command>` into a prompt that runs in the chat's working directory through the
/// agent's own sandboxed tool call and approval path, never unsandboxed.
#[must_use]
pub fn shell_prompt(command: &str) -> String {
    format!(
        "Run this shell command in the current working directory using your shell tool (never bypass the sandbox or approvals) and return its output:\n\n{command}"
    )
}

/// The prompt delivered for a request flagged as shell mode: the command (a leading `!` is
/// tolerated) asked of the agent's own shell tool under its normal sandbox and approvals. Never
/// begins with `!`, so no agent terminal app reads it as its own unsandboxed bang mode. `None`
/// for an empty command.
#[must_use]
pub fn shell_request_prompt(text: &str) -> Option<String> {
    let text = text.trim();
    let command = text.strip_prefix('!').unwrap_or(text).trim();
    (!command.is_empty()).then(|| shell_prompt(command))
}

/// How `/name` runs for `agent` in a chat hosted as `host`. `reported` is true when the agent
/// itself listed the command (a skill, custom command, plugin or MCP prompt counts too): those
/// are prompts unless they are a known panel.
#[must_use]
pub fn run(agent: &str, host: Host, name: &str, reported: bool) -> Run {
    let builtin = builtins(agent).iter().any(|b| b.name == name);
    match agent {
        "claude-code" | "claude" => {
            if CLAUDE_PANELS.contains(&name) || (builtin && !reported) {
                Run::Terminal
            } else {
                Run::Prompt
            }
        }
        "codex" => {
            if !builtin {
                // Custom prompts (`prompts:x`); Noyce expands them itself in a protocol chat.
                return Run::Prompt;
            }
            match (host, name) {
                (Host::Protocol, "status" | "usage") => Run::Limits,
                // Noyce's protocol host runs these natively (`/model x`, `thread/compact/start`).
                (Host::Protocol, "model" | "compact") => Run::Prompt,
                (Host::Terminal, _) if CODEX_TURNS.contains(&name) => Run::Prompt,
                _ => Run::Terminal,
            }
        }
        "opencode" => {
            if !builtin || OPENCODE_TURNS.contains(&name) {
                Run::Prompt
            } else {
                Run::Terminal
            }
        }
        // ACP agents run every command they report by receiving it as prompt text.
        _ => Run::Prompt,
    }
}

/// Why a command cannot run in this chat and what to do, or `None` when it can be sent.
/// A protocol chat has no agent screen, so a terminal-only command must not be sent as text
/// (the model would answer it as a question).
#[must_use]
pub fn refusal(agent: &str, host: Host, text: &str) -> Option<String> {
    let (name, _) = parse(text)?;
    if host != Host::Protocol || !builtins(agent).iter().any(|b| b.name == name) {
        return None;
    }
    match run(agent, host, name, false) {
        Run::Prompt => None,
        Run::Limits => Some(format!(
            "/{name} shows usage in the agent's terminal screen. Noyce shows the same limits: open the agent menu below the message box."
        )),
        Run::Terminal => Some(format!(
            "/{name} runs in the agent's terminal, and this chat talks to the agent without one. Press Reopen in terminal in the chat to continue this conversation in the agent's terminal and run /{name} there."
        )),
    }
}

/// A Codex custom prompt's text with its arguments filled in, as Codex's terminal app does:
/// `$ARGUMENTS` is everything after the name, `$1`..`$9` are its words, `$$` is a literal `$`.
/// A leading frontmatter block (description, argument hint) is not part of the prompt.
#[must_use]
pub fn expand_prompt(body: &str, args: &str) -> String {
    let body = body.strip_prefix('\u{feff}').unwrap_or(body);
    let body = body
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---"))
        .map_or(body, |(_, after)| {
            after.split_once('\n').map_or("", |(_, b)| b)
        });
    let words: Vec<&str> = args.split_whitespace().collect();
    let mut out = String::with_capacity(body.len() + args.len());
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '$' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            Some('$') => {
                chars.next();
                out.push('$');
            }
            Some(d @ '1'..='9') => {
                chars.next();
                let index = (d as usize) - ('1' as usize);
                out.push_str(words.get(index).copied().unwrap_or(""));
            }
            Some('A') => {
                let rest: String = chars.clone().take(9).collect();
                if rest == "ARGUMENTS" {
                    for _ in 0..9 {
                        chars.next();
                    }
                    out.push_str(args);
                } else {
                    out.push('$');
                }
            }
            _ => out.push('$'),
        }
    }
    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_splits_name_and_arguments() {
        assert_eq!(parse("/model gpt-5"), Some(("model", "gpt-5")));
        assert_eq!(parse("  /compact"), Some(("compact", "")));
        assert_eq!(
            parse("/prompts:draft  a b "),
            Some(("prompts:draft", "a b"))
        );
        assert_eq!(
            parse("/mcp__srv__prompt x"),
            Some(("mcp__srv__prompt", "x"))
        );
        assert_eq!(parse("hello /x"), None);
        assert_eq!(parse("/"), None);
        assert_eq!(parse("/a/b"), None);
    }

    #[test]
    fn claude_panels_go_to_the_terminal_and_skills_are_prompts() {
        let host = Host::Terminal;
        assert_eq!(run("claude-code", host, "usage", true), Run::Terminal);
        assert_eq!(run("claude-code", host, "status", false), Run::Terminal);
        assert_eq!(run("claude-code", host, "compact", true), Run::Prompt);
        assert_eq!(run("claude-code", host, "my-skill", true), Run::Prompt);
        assert_eq!(run("claude-code", host, "plugin:cmd", true), Run::Prompt);
    }

    #[test]
    fn codex_routes_depend_on_the_host() {
        assert_eq!(run("codex", Host::Protocol, "status", false), Run::Limits);
        assert_eq!(run("codex", Host::Protocol, "compact", false), Run::Prompt);
        assert_eq!(run("codex", Host::Protocol, "review", false), Run::Terminal);
        assert_eq!(run("codex", Host::Terminal, "review", false), Run::Prompt);
        assert_eq!(run("codex", Host::Terminal, "status", false), Run::Terminal);
        assert_eq!(run("codex", Host::Protocol, "prompts:x", true), Run::Prompt);
    }

    #[test]
    fn acp_and_custom_agents_send_everything() {
        assert_eq!(
            run("antigravity", Host::Protocol, "goal", true),
            Run::Prompt
        );
        assert_eq!(run("generic-cli", Host::Terminal, "x", false), Run::Prompt);
    }

    #[test]
    fn protocol_chats_refuse_terminal_only_commands_with_a_way_out() {
        let text = refusal("codex", Host::Protocol, "/diff").expect("refused");
        assert!(text.contains("Reopen in terminal"));
        assert!(refusal("codex", Host::Protocol, "/status").is_some());
        assert!(refusal("codex", Host::Protocol, "/compact").is_none());
        assert!(refusal("codex", Host::Protocol, "/prompts:x").is_none());
        assert!(refusal("codex", Host::Terminal, "/diff").is_none());
        assert!(refusal("antigravity", Host::Protocol, "/goal x").is_none());
        assert!(refusal("codex", Host::Protocol, "fix /diff").is_none());
    }

    #[test]
    fn codex_prompts_expand_their_arguments() {
        let body = "---\ndescription: d\n---\nFix $1 in $2. All: $ARGUMENTS. Cost $$5. $9.";
        assert_eq!(
            expand_prompt(body, "bug main.rs"),
            "Fix bug in main.rs. All: bug main.rs. Cost $5. ."
        );
        assert_eq!(expand_prompt("Plain $X", ""), "Plain $X");
    }

    #[test]
    fn tables_have_unique_safe_names() {
        for agent in ["claude-code", "codex", "opencode"] {
            let list = builtins(agent);
            for (i, item) in list.iter().enumerate() {
                assert!(parse(&format!("/{}", item.name)).is_some(), "{}", item.name);
                assert!(!item.description.contains('\u{2014}'));
                assert!(
                    list[..i].iter().all(|o| o.name != item.name),
                    "{}",
                    item.name
                );
            }
        }
    }

    #[test]
    fn shell_mode_parses_bang_commands_and_builds_sandboxed_prompt() {
        assert_eq!(shell_command("!git status"), Some("git status"));
        assert_eq!(shell_command("  ! npm test "), Some("npm test"));
        assert_eq!(shell_command("!"), None);
        assert_eq!(shell_command("!   "), None);
        assert_eq!(shell_command("hello !git status"), None);

        let prompt = shell_prompt("git status");
        assert!(prompt.contains("git status"));
        assert!(prompt.contains("working directory"));
        assert!(prompt.contains("sandbox"));
        assert!(refusal("codex", Host::Protocol, "!git status").is_none());
    }

    #[test]
    fn shell_request_prompt_never_starts_with_bang() {
        for text in [
            "git status",
            "!git status",
            "  !  git status ",
            "!!ls",
            "!important",
        ] {
            let prompt = shell_request_prompt(text).expect("prompt");
            assert!(!prompt.trim_start().starts_with('!'), "{prompt}");
            assert!(prompt.contains("sandbox"));
            assert!(prompt.contains("approvals"));
            assert!(parse(&prompt).is_none());
        }
        assert!(
            shell_request_prompt("git status")
                .unwrap()
                .contains("git status")
        );
        assert!(
            shell_request_prompt("!important")
                .unwrap()
                .contains("important")
        );
        assert_eq!(shell_request_prompt("   "), None);
        assert_eq!(shell_request_prompt("!"), None);
    }
}
