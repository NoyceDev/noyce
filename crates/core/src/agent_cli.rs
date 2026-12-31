//! Where each agent's command-line tool lives and how it is installed. This is the one table
//! that launch, detection, setup, the agent picker, WSL and SSH all read, so they agree on
//! whether an agent is there and on the command that installs it.
//!
//! Pure: the folders are named relative to a base (the home folder, `%APPDATA%`, ...) and the
//! platform layer resolves them; the WSL and SSH scan script is built from the same list.

/// Operating system family of a place an agent runs (a WSL distro or an SSH machine is Linux
/// or macOS, whatever this computer is).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetOs {
    /// Windows.
    Windows,
    /// macOS.
    MacOs,
    /// Linux, including every WSL distro.
    Linux,
}

impl TargetOs {
    /// `windows`, `macos` or `linux`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::MacOs => "macos",
            Self::Linux => "linux",
        }
    }

    /// Reads `windows`, `macos` or `linux`; anything else is Linux (the shell-based installers).
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value {
            "windows" => Self::Windows,
            "macos" => Self::MacOs,
            _ => Self::Linux,
        }
    }
}

/// Whether an agent on Linux finds a sign-in made over SSH from anywhere. Check it on a server for
/// every agent that is added: sign in over SSH, then ask the agent in a systemd user service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SshSignIn {
    /// It is found however the agent is started.
    Everywhere,
    /// The agent looks for it only when it runs over SSH. It is in a file of this folder (names
    /// from the home folder down) whose name starts with this.
    OnlyOverSsh(&'static [&'static str], &'static str),
}

/// One supported agent's command-line tool.
#[derive(Debug, PartialEq, Eq)]
pub struct AgentCli {
    /// Setup key: `claude`, `codex`, `antigravity`, `opencode`.
    pub provider: &'static str,
    /// Chat agent id: `claude-code`, `codex`, `antigravity`, `opencode`.
    pub agent: &'static str,
    /// Program name: `claude`, `codex`, `agy`, `opencode`.
    pub binary: &'static str,
    /// Display name.
    pub name: &'static str,
    /// npm package whose `bin` entry is the CLI, for Windows npm shims (`<name>.cmd`).
    pub npm_package: Option<&'static str>,
    /// A program its full install has beside the CLI, without which it runs no command.
    pub helper: Option<&'static str>,
    /// How it finds a sign-in made over SSH when it is started without the variables of an SSH
    /// session, as a service does on a server.
    pub ssh_sign_in: SshSignIn,
    unix_install: &'static str,
    windows_install: &'static str,
}

impl AgentCli {
    /// The official install command on `os`, run by the person in their own terminal.
    #[must_use]
    pub const fn install_command(&self, os: TargetOs) -> &'static str {
        match os {
            TargetOs::Windows => self.windows_install,
            TargetOs::MacOs | TargetOs::Linux => self.unix_install,
        }
    }

    /// The command that replaces a broken install on `os`.
    #[must_use]
    pub fn repair_command(&self, os: TargetOs) -> &'static str {
        match (self.binary, os) {
            // npm leaves a copied `codex` in ~/.local/bin, where it can stay first on PATH.
            ("codex", TargetOs::Windows) => "irm https://chatgpt.com/codex/install.ps1 | iex",
            ("codex", _) => "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
            _ => self.install_command(os),
        }
    }

    /// The command that brings the copy at `path` up to date: the installer it came from, run
    /// again. `None` when something else put it there (Homebrew, winget, a system package), or
    /// when Noyce knows no official command for that kind of install.
    #[must_use]
    pub fn update_command(&self, os: TargetOs, path: &str) -> Option<&'static str> {
        let path = path.replace('\\', "/").to_lowercase();
        let within = |folders: &[&str]| folders.iter().any(|folder| path.contains(folder));
        let install = self.install_command(os);
        if within(&["/npm/", "/.npm-global/", "/.nvm/", "/node_modules/"]) {
            install.starts_with("npm ").then_some(install)
        } else if within(&[
            "/.local/bin/",
            "/.claude/local/",
            "/.gemini/bin/",
            "/.opencode/bin/",
            "/agy/bin/",
            "/programs/",
        ]) {
            let native = self.repair_command(os);
            (!native.starts_with("npm ")).then_some(native)
        } else {
            None
        }
    }

    /// "<binary> is not installed <where>. To install it, run: <command>".
    #[must_use]
    pub fn missing_message(&self, place: &str, os: TargetOs) -> String {
        format!(
            "{} ({}) is not installed {place}. Install it with `{}`, then try again.",
            self.name,
            self.binary,
            self.install_command(os)
        )
    }
}

/// Every supported agent CLI, in display order.
pub const AGENT_CLIS: [AgentCli; 4] = [
    AgentCli {
        provider: "claude",
        agent: "claude-code",
        binary: "claude",
        name: "Claude Code",
        npm_package: Some("@anthropic-ai/claude-code"),
        helper: None,
        ssh_sign_in: SshSignIn::Everywhere,
        unix_install: "curl -fsSL https://claude.ai/install.sh | bash",
        windows_install: "irm https://claude.ai/install.ps1 | iex",
    },
    AgentCli {
        provider: "codex",
        agent: "codex",
        binary: "codex",
        name: "Codex",
        npm_package: Some("@openai/codex"),
        helper: Some("codex-code-mode-host"),
        ssh_sign_in: SshSignIn::Everywhere,
        unix_install: "npm install -g @openai/codex",
        windows_install: "npm install -g @openai/codex",
    },
    AgentCli {
        provider: "antigravity",
        agent: "antigravity",
        binary: "agy",
        name: "Antigravity",
        npm_package: None,
        helper: None,
        ssh_sign_in: SshSignIn::OnlyOverSsh(
            &[".gemini", "antigravity-cli"],
            "antigravity-oauth-token",
        ),
        unix_install: "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        windows_install: "irm https://antigravity.google/cli/install.ps1 | iex",
    },
    AgentCli {
        provider: "opencode",
        agent: "opencode",
        binary: "opencode",
        name: "OpenCode",
        npm_package: Some("opencode-ai"),
        helper: None,
        ssh_sign_in: SshSignIn::Everywhere,
        unix_install: "curl -fsSL https://opencode.ai/install | bash",
        windows_install: "npm install -g opencode-ai",
    },
];

/// The agent CLI named by a setup key, chat agent id or program name (`claude`,
/// `claude-code`, `agy`, `antigravity`, ...).
#[must_use]
pub fn find(id: &str) -> Option<&'static AgentCli> {
    AGENT_CLIS
        .iter()
        .find(|cli| cli.provider == id || cli.agent == id || cli.binary == id)
}

/// Terminal agents Noyce offers as presets when installed, `(program, name)`: no structured
/// chat, run in a terminal. OpenCode is also one, listed in [`AGENT_CLIS`].
pub const TERMINAL_AGENTS: [(&str, &str); 4] = [
    ("aider", "Aider"),
    ("goose", "Goose"),
    ("cline", "Cline"),
    ("gemini", "Gemini CLI"),
];

/// Every program a scan looks for: the agent CLIs, the terminal agents, then the known ACP ones.
pub fn scan_programs() -> impl Iterator<Item = &'static str> {
    AGENT_CLIS
        .iter()
        .map(|cli| cli.binary)
        .chain(TERMINAL_AGENTS.iter().map(|(program, _)| *program))
        .chain(crate::acp::KNOWN.iter().map(|agent| agent.program))
}

/// A terminal program name, without a path, whitespace, or shell syntax.
#[must_use]
pub fn valid_terminal_program(program: &str) -> bool {
    !program.is_empty()
        && !program.starts_with('-')
        && !program.contains("..")
        && program
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.:".contains(&c))
}

/// Agent identities accepted by unattended jobs and bots. Saved profiles and plugin presets
/// are looked up and validated in the daemon at launch, in the chosen environment.
#[must_use]
pub fn automation_agent(agent: &str) -> bool {
    AGENT_CLIS.iter().any(|cli| cli.agent == agent)
        || agent
            .strip_prefix("generic-cli:")
            .is_some_and(valid_terminal_program)
        || agent
            .strip_prefix("cli:")
            .is_some_and(|id| id.len() <= 80 && valid_terminal_program(id))
}

/// What an install folder is relative to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base {
    /// The user's home folder (`$HOME`, `%USERPROFILE%`).
    Home,
    /// `%APPDATA%` (Windows).
    AppData,
    /// `%LOCALAPPDATA%` (Windows).
    LocalAppData,
    /// An absolute folder.
    Root,
}

/// One folder an installer puts a CLI in. `path` uses `/`; `{binary}` stands for the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallDir {
    /// What `path` is relative to.
    pub base: Base,
    /// Relative (or, for [`Base::Root`], absolute) folder.
    pub path: &'static str,
}

const fn dir(base: Base, path: &'static str) -> InstallDir {
    InstallDir { base, path }
}

/// Per-user folders every Unix installer uses (native installers, bun, npm prefixes,
/// Antigravity's and OpenCode's own folders).
const UNIX_HOME: [InstallDir; 7] = [
    dir(Base::Home, ".local/bin"),
    dir(Base::Home, ".claude/local"),
    dir(Base::Home, ".bun/bin"),
    dir(Base::Home, ".npm-global/bin"),
    dir(Base::Home, ".gemini/bin"),
    dir(Base::Home, ".opencode/bin"),
    dir(Base::Home, "bin"),
];

const LINUX_DIRS: [InstallDir; 9] = [
    UNIX_HOME[0],
    UNIX_HOME[1],
    UNIX_HOME[2],
    UNIX_HOME[3],
    UNIX_HOME[4],
    UNIX_HOME[5],
    UNIX_HOME[6],
    dir(Base::Root, "/usr/local/bin"),
    dir(Base::Root, "/home/linuxbrew/.linuxbrew/bin"),
];

const MACOS_DIRS: [InstallDir; 9] = [
    UNIX_HOME[0],
    UNIX_HOME[1],
    UNIX_HOME[2],
    UNIX_HOME[3],
    UNIX_HOME[4],
    UNIX_HOME[5],
    UNIX_HOME[6],
    dir(Base::Root, "/opt/homebrew/bin"),
    dir(Base::Root, "/usr/local/bin"),
];

const WINDOWS_DIRS: [InstallDir; 10] = [
    dir(Base::Home, ".local/bin"),
    dir(Base::AppData, "npm"),
    dir(Base::LocalAppData, "agy/bin"),
    dir(Base::Home, ".gemini/bin"),
    dir(Base::Home, ".opencode/bin"),
    dir(Base::Home, ".bun/bin"),
    dir(Base::LocalAppData, "Microsoft/WinGet/Links"),
    dir(Base::LocalAppData, "Programs/{binary}"),
    dir(Base::Home, "scoop/shims"),
    dir(Base::Home, ".npm-global/bin"),
];

/// Folders searched, in order, after PATH. The default nvm Node folder is searched last
/// (see [`nvm_default_version`]).
#[must_use]
pub const fn install_dirs(os: TargetOs) -> &'static [InstallDir] {
    match os {
        TargetOs::Windows => &WINDOWS_DIRS,
        TargetOs::MacOs => &MACOS_DIRS,
        TargetOs::Linux => &LINUX_DIRS,
    }
}

fn version_key(name: &str) -> Option<(u32, u32, u32)> {
    let mut parts = name.strip_prefix('v')?.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

/// Which `~/.nvm/versions/node/<version>` folder is nvm's default: the exact version the
/// `alias/default` file names, else the newest one matching its prefix (`22` matches
/// `v22.4.1`), else the newest installed. `None` when no version is installed.
#[must_use]
pub fn nvm_default_version(installed: &[String], alias: Option<&str>) -> Option<String> {
    let newest = |filter: &dyn Fn(&str) -> bool| {
        installed
            .iter()
            .filter(|name| filter(name))
            .filter_map(|name| version_key(name).map(|key| (key, name)))
            .max_by_key(|(key, _)| *key)
            .map(|(_, name)| name.clone())
    };
    if let Some(alias) = alias.map(str::trim).filter(|a| !a.is_empty()) {
        let wanted = format!("v{}", alias.trim_start_matches('v'));
        if installed.contains(&wanted) {
            return Some(wanted);
        }
        let prefix = format!("{wanted}.");
        if let Some(found) = newest(&|name: &str| name.starts_with(&prefix)) {
            return Some(found);
        }
    }
    newest(&|_| true)
}

/// Whether `path` is a Windows drive seen from inside WSL (`/mnt/c/...`): the Windows copy of a
/// CLI reached through interop, which is not an install in the distro. Other `/mnt` folders
/// (a mounted data disk) are ordinary Linux folders.
#[must_use]
pub fn windows_drive_mount(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with("/mnt/")
        && bytes.get(5).is_some_and(u8::is_ascii_alphabetic)
        && matches!(bytes.get(6), Some(b'/') | None)
}

/// A POSIX `sh` function, `noyce_find <program>`, that prints where the program is: what the
/// shell's PATH finds (never a Windows drive reached through WSL interop), else the first
/// install folder holding it, else nvm's default Node folder, picked as
/// [`nvm_default_version`] picks it. Prints nothing when absent. A zsh login shell is put in
/// `sh` emulation first: its NOMATCH and word-splitting rules would break the script.
#[must_use]
pub fn unix_find_function() -> String {
    let mut folders: Vec<String> = Vec::new();
    for entry in LINUX_DIRS.iter().chain(MACOS_DIRS.iter()) {
        let spelled = match entry.base {
            Base::Home => format!("\"$HOME/{}\"", entry.path),
            _ => format!("'{}'", entry.path),
        };
        if !folders.contains(&spelled) {
            folders.push(spelled);
        }
    }
    format!(
        r#"[ -n "${{ZSH_VERSION-}}" ] && emulate sh
noyce_find() {{
  _np=$(command -v "$1" 2>/dev/null)
  case "$_np" in /mnt/[A-Za-z]/*|/mnt/[A-Za-z]) _np= ;; /*) ;; *) _np= ;; esac
  if [ -z "$_np" ]; then
    for _nd in {folders}; do
      if [ -f "$_nd/$1" ] && [ -x "$_nd/$1" ]; then _np="$_nd/$1"; break; fi
    done
  fi
  if [ -z "$_np" ]; then
    _nn="${{NVM_DIR:-$HOME/.nvm}}"; _nv=$(cat "$_nn/alias/default" 2>/dev/null); _nv=${{_nv#v}}; _nd=; _nl=
    [ -n "$_nv" ] && [ -d "$_nn/versions/node/v$_nv" ] && _nd="v$_nv"
    if [ -z "$_nd" ]; then
      for _nx in $(ls "$_nn/versions/node" 2>/dev/null | sed -n 's/^v\([0-9][0-9]*\(\.[0-9][0-9]*\)*\)$/\1/p' | sort -t. -k1,1n -k2,2n -k3,3n); do
        case "$_nx" in "$_nv".*) _nd="v$_nx" ;; esac
        _nl="v$_nx"
      done
      [ -n "$_nd" ] || _nd=$_nl
    fi
    if [ -n "$_nd" ] && [ -f "$_nn/versions/node/$_nd/bin/$1" ] && [ -x "$_nn/versions/node/$_nd/bin/$1" ]; then _np="$_nn/versions/node/$_nd/bin/$1"; fi
  fi
  [ -n "$_np" ] && printf '%s\n' "$_np"
}}"#,
        folders = folders.join(" ")
    )
}

/// A POSIX `sh` function, `noyce_broken <program> <path> <helper>`, that prints
/// `broken=<program>=<reason>` when an agent that is there cannot work ([`Broken`]). `$t` may
/// hold a time limit (`timeout 10`); an agent that runs into it is not called broken. A helper
/// counts as missing only when the program names it: older versions and npm launchers do not
/// need one beside them.
pub const BROKEN_FUNCTION: &str = r#"noyce_broken() {
  PATH="${2%/*}:$PATH" $t "$2" --version </dev/null >/dev/null 2>&1
  case $? in 0) ;; 124) return 0 ;; *) printf 'broken=%s=start\n' "$1"; return 0 ;; esac
  [ -n "$3" ] && [ "$(head -c 2 "$2" 2>/dev/null)" != '#!' ] || return 0
  _br=$(readlink -f "$2" 2>/dev/null) || _br=$2
  [ -e "${2%/*}/$3" ] || [ -e "${_br%/*}/$3" ] || ! grep -q "$3" "$_br" || printf 'broken=%s=helper\n' "$1"
}"#;

/// Sets `$t` for [`BROKEN_FUNCTION`] where the place has `timeout` (macOS may not).
pub const TIME_LIMIT: &str = r#"t=; command -v timeout >/dev/null 2>&1 && t="timeout 10""#;

/// Why an agent that was found cannot work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// Its `--version` failed.
    Start,
    /// The program it runs commands with is missing ([`AgentCli::helper`]).
    Helper,
}

impl Broken {
    /// Reads the reason [`BROKEN_FUNCTION`] prints.
    #[must_use]
    pub fn parse(reason: &str) -> Option<Self> {
        match reason.trim() {
            "start" => Some(Self::Start),
            "helper" => Some(Self::Helper),
            _ => None,
        }
    }

    /// What is wrong with the agent `name` (program `binary`) at `path`, and what to do.
    #[must_use]
    pub fn message(self, name: &str, binary: &str, path: &str) -> String {
        let wrong = match (self, find(binary).and_then(|cli| cli.helper)) {
            (Self::Helper, Some(helper)) => {
                format!("is missing {helper}, so it cannot run commands")
            }
            _ => "does not start".to_owned(),
        };
        format!(
            "{name} at {path} {wrong}. Reinstall it. If Noyce still finds this file afterwards, delete it."
        )
    }
}

/// Marker the scan prints before its results, so anything a login profile prints is skipped.
pub const SCAN_MARKER: &str = "\u{1e}NOYCE-CLI\u{1e}";

/// The scan run in a login shell: the marker, then `cli=<program>=<path>` for each program
/// (`$@`) that is there, then `path=<the login PATH>`, then [`USERNS_PROBE`]'s line.
#[must_use]
pub fn unix_scan_script() -> String {
    format!(
        "{}\nprintf '\\036NOYCE-CLI\\036\\n'\nfor b in \"$@\"; do f=$(noyce_find \"$b\") && printf 'cli=%s=%s\\n' \"$b\" \"$f\"; done\nprintf 'path=%s\\n' \"$PATH\"\n{USERNS_PROBE}\nexit 0",
        unix_find_function()
    )
}

/// Prints `userns=<a>,<b>,<c>`: Linux's `unprivileged_userns_clone`, `max_user_namespaces` and
/// `apparmor_restrict_unprivileged_userns` (empty where a file is missing, as on macOS), which
/// decide whether Antigravity's command sandbox can run there. See [`userns_blocked`].
pub const USERNS_PROBE: &str = r#"printf 'userns=%s,%s,%s\n' "$(cat /proc/sys/kernel/unprivileged_userns_clone 2>/dev/null)" "$(cat /proc/sys/user/max_user_namespaces 2>/dev/null)" "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null)""#;

/// Whether Linux blocks the unprivileged user namespaces Antigravity's command sandbox
/// (`agy --sandbox`) needs, from [`USERNS_PROBE`]'s value: user namespaces off
/// (`unprivileged_userns_clone` 0), none allowed (`max_user_namespaces` 0), or restricted by
/// AppArmor (`apparmor_restrict_unprivileged_userns` 1). A value that could not be read counts
/// as allowed.
#[must_use]
pub fn userns_blocked(value: &str) -> bool {
    let mut parts = value.split(',').map(str::trim);
    let (clone, max, apparmor) = (parts.next(), parts.next(), parts.next());
    clone == Some("0") || max == Some("0") || apparmor == Some("1")
}

/// Whether Antigravity's command sandbox runs on a Windows build: Windows 11 24H2 (build 26100)
/// or later.
#[must_use]
pub const fn windows_has_agy_sandbox(build: u32) -> bool {
    build >= 26100
}

/// The plain-words warning for a place (`on this computer`, `in Ubuntu`, `on build-box`) where
/// Antigravity's command sandbox cannot run. Noyce never adds a bypass flag instead.
#[must_use]
pub fn agy_no_sandbox_warning(place: &str) -> String {
    format!(
        "Antigravity cannot use its command sandbox {place}, so at Trust fully it still asks before every command it runs there, and a scheduled task stops at the first one until you answer."
    )
}

/// What a scan found in one place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliScan {
    /// `(program, absolute path)` for each program found.
    pub found: Vec<(String, String)>,
    /// The login shell's PATH, if it printed one.
    pub path: Option<String>,
    /// [`USERNS_PROBE`]'s value, if it printed one.
    pub userns: Option<String>,
}

impl CliScan {
    /// Whether this place blocks Antigravity's command sandbox ([`userns_blocked`]).
    #[must_use]
    pub fn agy_sandbox_blocked(&self) -> bool {
        self.userns.as_deref().is_some_and(userns_blocked)
    }

    /// Absolute path of `binary`, when found.
    #[must_use]
    pub fn get(&self, binary: &str) -> Option<&str> {
        self.found
            .iter()
            .find(|(name, _)| name == binary)
            .map(|(_, path)| path.as_str())
    }

    /// The PATH to start `binary` with: the login PATH (or a plain system PATH) as it is when
    /// it already has the binary's folder, anywhere, so the person's own order (pyenv, nvm or
    /// asdf shims first) still wins; otherwise that folder first, so an npm CLI's
    /// `#!/usr/bin/env node` finds the Node installed beside it rather than an older system one.
    #[must_use]
    pub fn path_for(&self, binary: &str) -> Option<String> {
        let found = self.get(binary)?;
        let folder = found.rsplit_once('/').map(|(dir, _)| dir)?;
        let rest = self
            .path
            .as_deref()
            .filter(|p| !p.is_empty())
            .unwrap_or("/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin");
        Some(
            if folder.is_empty() || rest.split(':').any(|dir| dir == folder) {
                rest.to_owned()
            } else {
                format!("{folder}:{rest}")
            },
        )
    }
}

impl std::fmt::Display for CliScan {
    /// The scan as [`unix_scan_script`] prints it, so [`parse_scan`] reads it back: how a
    /// launch hands what it found to the session host instead of the host scanning again.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "{SCAN_MARKER}")?;
        for (name, path) in &self.found {
            writeln!(f, "cli={name}={path}")?;
        }
        if let Some(path) = &self.path {
            writeln!(f, "path={path}")?;
        }
        match &self.userns {
            Some(userns) => writeln!(f, "userns={userns}"),
            None => Ok(()),
        }
    }
}

/// Reads [`unix_scan_script`] output. `None` when the marker is missing (the script did not
/// run). Windows-drive hits and relative names are dropped.
#[must_use]
pub fn parse_scan(stdout: &str) -> Option<CliScan> {
    let start = stdout.find(SCAN_MARKER)?;
    let mut scan = CliScan::default();
    for line in stdout[start + SCAN_MARKER.len()..].lines() {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("cli=")
            && let Some((name, path)) = rest.split_once('=')
            && path.starts_with('/')
            && !windows_drive_mount(path)
            && !scan.found.iter().any(|(n, _)| n == name)
        {
            scan.found.push((name.to_owned(), path.to_owned()));
        } else if let Some(path) = line.strip_prefix("path=") {
            scan.path = Some(path.to_owned());
        } else if let Some(userns) = line.strip_prefix("userns=") {
            scan.userns = Some(userns.to_owned());
        }
    }
    Some(scan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_is_the_installer_the_copy_came_from() {
        let update =
            |id: &str, os, path: &str| find(id).and_then(|cli| cli.update_command(os, path));
        let (linux, mac, windows) = (TargetOs::Linux, TargetOs::MacOs, TargetOs::Windows);
        for (id, os, path, wanted) in [
            (
                "claude",
                linux,
                "/home/u/.local/bin/claude",
                Some("claude.ai/install.sh"),
            ),
            (
                "codex",
                linux,
                "/home/u/.nvm/versions/node/v22/bin/codex",
                Some("npm install -g @openai/codex"),
            ),
            (
                "codex",
                linux,
                "/home/u/.local/bin/codex",
                Some("codex/install.sh"),
            ),
            (
                "codex",
                windows,
                r"C:\Users\u\AppData\Roaming\npm\codex.cmd",
                Some("npm install -g @openai/codex"),
            ),
            (
                "agy",
                windows,
                r"C:\Users\u\AppData\Local\agy\bin\agy.exe",
                Some("install.ps1"),
            ),
            ("claude", mac, "/opt/homebrew/bin/claude", None),
            ("codex", linux, "/usr/bin/codex", None),
            ("claude", linux, "/home/u/.npm-global/bin/claude", None),
            (
                "opencode",
                windows,
                r"C:\Users\u\.opencode\bin\opencode.exe",
                None,
            ),
        ] {
            let command = update(id, os, path);
            assert_eq!(command.is_some(), wanted.is_some(), "{path}");
            assert!(
                command
                    .unwrap_or_default()
                    .contains(wanted.unwrap_or_default()),
                "{path}"
            );
        }
    }

    #[test]
    fn every_agent_has_one_entry_and_an_install_command_per_os() {
        for cli in &AGENT_CLIS {
            for id in [cli.provider, cli.agent, cli.binary] {
                assert_eq!(find(id), Some(cli));
            }
            for os in [TargetOs::Windows, TargetOs::MacOs, TargetOs::Linux] {
                let command = cli.install_command(os);
                assert!(!command.is_empty() && !command.contains('\u{2014}'));
            }
        }
        assert_eq!(find("agy").map(|c| c.provider), Some("antigravity"));
        assert!(find("aider").is_none());
        assert_eq!(
            find("claude")
                .expect("claude")
                .install_command(TargetOs::Windows),
            "irm https://claude.ai/install.ps1 | iex"
        );
    }

    #[test]
    fn install_folders_cover_every_installer() {
        let has = |os, base, path: &str| {
            install_dirs(os)
                .iter()
                .any(|d| d.base == base && d.path == path)
        };
        for os in [TargetOs::Linux, TargetOs::MacOs] {
            for path in [
                ".local/bin",
                ".claude/local",
                ".bun/bin",
                ".npm-global/bin",
                ".gemini/bin",
                ".opencode/bin",
            ] {
                assert!(has(os, Base::Home, path), "{path} on {os:?}");
            }
            assert!(has(os, Base::Root, "/usr/local/bin"));
        }
        assert!(has(TargetOs::MacOs, Base::Root, "/opt/homebrew/bin"));
        assert!(has(
            TargetOs::Linux,
            Base::Root,
            "/home/linuxbrew/.linuxbrew/bin"
        ));
        assert!(has(TargetOs::Windows, Base::AppData, "npm"));
        assert!(has(TargetOs::Windows, Base::LocalAppData, "agy/bin"));
        assert!(has(TargetOs::Windows, Base::Home, ".gemini/bin"));
        assert!(has(TargetOs::Windows, Base::Home, ".opencode/bin"));
    }

    #[test]
    fn nvm_default_follows_the_alias_then_the_newest() {
        let v = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        let installed = v(&["v18.20.1", "v22.4.1", "v22.11.0", "v9.0.0"]);
        assert_eq!(
            nvm_default_version(&installed, Some("22\n")).as_deref(),
            Some("v22.11.0")
        );
        assert_eq!(
            nvm_default_version(&installed, Some("v18.20.1")).as_deref(),
            Some("v18.20.1")
        );
        assert_eq!(
            nvm_default_version(&installed, Some("lts/*")).as_deref(),
            Some("v22.11.0")
        );
        assert_eq!(
            nvm_default_version(&installed, None).as_deref(),
            Some("v22.11.0")
        );
        assert_eq!(nvm_default_version(&[], Some("22")), None);
    }

    #[test]
    fn only_windows_drives_count_as_interop() {
        assert!(windows_drive_mount(
            "/mnt/c/Users/a/AppData/Roaming/npm/codex"
        ));
        assert!(windows_drive_mount("/mnt/D/tools/claude"));
        assert!(!windows_drive_mount("/mnt/data/bin/claude"));
        assert!(!windows_drive_mount("/mnt/wsl/claude"));
        assert!(!windows_drive_mount("/home/a/.local/bin/claude"));
    }

    #[test]
    fn scan_output_is_read_after_the_marker_for_every_agent() {
        let mut out = String::from("To run a command as administrator...\ncli=fake=/x\n");
        out.push_str(SCAN_MARKER);
        out.push('\n');
        out.push_str("cli=claude=/home/a/.local/bin/claude\r\n");
        out.push_str("cli=codex=/home/a/.nvm/versions/node/v22.4.1/bin/codex\n");
        out.push_str("cli=agy=/mnt/c/Users/a/AppData/Local/agy/bin/agy\n");
        out.push_str("cli=opencode=/mnt/data/opencode/bin/opencode\n");
        out.push_str("path=/usr/bin:/bin\n");
        let scan = parse_scan(&out).expect("marker");
        assert_eq!(scan.get("claude"), Some("/home/a/.local/bin/claude"));
        assert_eq!(
            scan.get("codex"),
            Some("/home/a/.nvm/versions/node/v22.4.1/bin/codex")
        );
        assert_eq!(scan.get("agy"), None);
        assert_eq!(
            scan.get("opencode"),
            Some("/mnt/data/opencode/bin/opencode")
        );
        assert_eq!(scan.get("fake"), None);
        assert_eq!(
            scan.path_for("codex").as_deref(),
            Some("/home/a/.nvm/versions/node/v22.4.1/bin:/usr/bin:/bin")
        );
        assert!(parse_scan("no marker").is_none());
    }

    /// Inside an agent session the person's PATH order wins (pyenv, nvm or asdf shims before
    /// Homebrew's python or node): a login PATH that has the agent's folder anywhere is kept as
    /// it is, and only a missing folder is added (first, for the Node beside an npm CLI).
    #[test]
    fn an_agent_path_keeps_the_login_order() {
        let scan = CliScan {
            found: vec![("codex".into(), "/opt/bin/codex".into())],
            path: Some("/home/a/.pyenv/shims:/opt/bin:/usr/bin".into()),
            userns: None,
        };
        assert_eq!(
            scan.path_for("codex").as_deref(),
            Some("/home/a/.pyenv/shims:/opt/bin:/usr/bin")
        );
        let elsewhere = CliScan {
            path: Some("/home/a/.pyenv/shims:/usr/bin".into()),
            ..scan.clone()
        };
        assert_eq!(
            elsewhere.path_for("codex").as_deref(),
            Some("/opt/bin:/home/a/.pyenv/shims:/usr/bin")
        );
    }

    /// Antigravity's command sandbox needs unprivileged user namespaces on Linux and Windows 11
    /// 24H2 or later; a place without them is named, and nothing unreadable counts against it.
    #[test]
    fn where_antigravitys_sandbox_cannot_run() {
        for blocked in ["0,,", "1,0,", ",15000,1", "0,0,1"] {
            assert!(userns_blocked(blocked), "{blocked}");
        }
        for allowed in ["1,15000,0", ",63000,", ",,", "", "garbage"] {
            assert!(!userns_blocked(allowed), "{allowed}");
        }
        assert!(!windows_has_agy_sandbox(22631));
        assert!(windows_has_agy_sandbox(26100));
        let scan =
            parse_scan("\u{1e}NOYCE-CLI\u{1e}\npath=/usr/bin\nuserns=,15000,1\n").expect("scan");
        assert!(scan.agy_sandbox_blocked());
        assert!(!CliScan::default().agy_sandbox_blocked());
        assert!(unix_scan_script().contains(USERNS_PROBE));
        assert!(agy_no_sandbox_warning("in Ubuntu").contains("in Ubuntu"));
    }

    /// The words name the file: a reinstall elsewhere can leave the broken one first on PATH.
    #[test]
    fn a_broken_agent_is_named_with_its_file() {
        assert_eq!(Broken::parse("start\r"), Some(Broken::Start));
        assert_eq!(Broken::parse("?"), None);
        for cli in AGENT_CLIS {
            let said = Broken::Start.message(cli.name, cli.binary, "/b/x");
            assert!(said.contains(cli.name) && said.contains("/b/x"), "{said}");
            assert!(!cli.repair_command(TargetOs::Linux).is_empty());
        }
        let said = Broken::Helper.message("Codex", "codex", "/b/x");
        assert!(said.contains("codex-code-mode-host"), "{said}");
        let odd = "/b/codex";
        assert!(
            Broken::Helper
                .message("Aider", "aider", odd)
                .contains("does not start")
        );
        // npm would leave a copied codex in ~/.local/bin; OpenAI's installer replaces it.
        let codex = find("codex").expect("codex");
        for os in [TargetOs::Linux, TargetOs::MacOs, TargetOs::Windows] {
            assert!(
                codex
                    .repair_command(os)
                    .contains("https://chatgpt.com/codex/install.")
            );
        }
    }

    /// A launch hands its scan to the session host as text, which reads back the same.
    #[test]
    fn a_scan_reads_back_as_printed() {
        let scan = CliScan {
            found: vec![
                ("claude".into(), "/home/a/.local/bin/claude".into()),
                ("mytool".into(), "/opt/my tool/bin/mytool".into()),
            ],
            path: Some("/usr/bin:/bin".into()),
            userns: Some("1,0,".into()),
        };
        assert_eq!(parse_scan(&scan.to_string()), Some(scan));
        assert_eq!(
            parse_scan(&CliScan::default().to_string()),
            Some(CliScan::default())
        );
    }

    #[test]
    fn the_scan_script_names_every_install_folder_and_nvm() {
        let script = unix_scan_script();
        for folder in [
            "$HOME/.local/bin",
            "$HOME/.claude/local",
            "$HOME/.bun/bin",
            "$HOME/.npm-global/bin",
            "$HOME/.gemini/bin",
            "$HOME/.opencode/bin",
            "/usr/local/bin",
            "/opt/homebrew/bin",
            "/home/linuxbrew/.linuxbrew/bin",
            "NVM_DIR",
        ] {
            assert!(script.contains(folder), "{folder}");
        }
        assert!(script.contains("\\036NOYCE-CLI\\036"));
        // zsh login shells run it in sh emulation (NOMATCH would end it at an empty glob).
        assert!(script.starts_with("[ -n \"${ZSH_VERSION-}\" ] && emulate sh\n"));
    }
    #[test]
    fn every_launchable_agent_kind_can_run_unattended() {
        for cli in AGENT_CLIS {
            assert!(automation_agent(cli.agent));
        }
        for (program, _) in TERMINAL_AGENTS {
            assert!(automation_agent(&format!("generic-cli:{program}")));
        }
        assert!(automation_agent("cli:nightly"));
        assert!(automation_agent("generic-cli:plugin:review-kit:aider"));
        for agent in [
            "gemini",
            "cli:",
            "generic-cli:../bad",
            "generic-cli:a b",
            "generic-cli:a\0b",
            "generic-cli:--yolo",
        ] {
            assert!(!automation_agent(agent), "{agent:?}");
        }
    }
}
