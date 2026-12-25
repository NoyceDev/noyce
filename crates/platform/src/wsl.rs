//! WSL discovery on Windows (ADR 0060). Distros come from the `Lxss` registry key and
//! only running ones are read; nothing here boots a distro, except [`agent_clis`] and
//! [`start_distro`] when an explicit launch asks. Any failure fails open to "no WSL roots".

use crate::AgentRoot;
use noyce_core::AgentId;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::Mutex;
#[cfg(windows)]
use std::time::{Duration, Instant};

/// How often the running-distro list is rechecked, so a distro started later is
/// picked up without calling `wsl.exe` on every ingest pass.
#[cfg(windows)]
const RECHECK: Duration = Duration::from_secs(60);

/// Docker Desktop's own distros (`docker-desktop`, `docker-desktop-data`): they hold its engine,
/// not a user's projects, so no picker lists them.
fn docker_internal(name: &str) -> bool {
    ["docker-desktop", "docker-desktop-data"]
        .iter()
        .any(|d| name.eq_ignore_ascii_case(d))
}

/// Parses `reg query HKCU\...\Lxss /s` output into distro names (registry order), leaving out
/// Docker Desktop's own distros.
#[must_use]
pub fn parse_lxss_registry(output: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in output.lines() {
        let mut cols = line.split_whitespace();
        if cols.next() == Some("DistributionName") && cols.next() == Some("REG_SZ") {
            let name = cols.collect::<Vec<_>>().join(" ");
            if !name.is_empty() && !docker_internal(&name) && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// Decodes `wsl.exe -l --running -q` output (UTF-16LE, or UTF-8 on some builds).
#[must_use]
pub fn parse_running_list(bytes: &[u8]) -> Vec<String> {
    let text = if bytes.len() >= 2 && bytes.len().is_multiple_of(2) && bytes[1] == 0 {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    text.lines()
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}' || c == '\0'))
        .filter(|l| !l.is_empty() && !l.contains(' '))
        .map(str::to_owned)
        .collect()
}

/// Registered distros that are also running. A stopped distro is skipped so its share is
/// never touched (reading it would boot it).
#[must_use]
pub fn running_registered(registered: &[String], running: &[String]) -> Vec<String> {
    registered
        .iter()
        .filter(|d| running.iter().any(|r| r.eq_ignore_ascii_case(d)))
        .cloned()
        .collect()
}

/// `\\wsl.localhost\<distro>`.
#[must_use]
pub fn distro_share(distro: &str) -> PathBuf {
    PathBuf::from(format!(r"\\wsl.localhost\{distro}"))
}

/// Agent log roots under one Linux home directory (same layout as the Windows ones).
#[must_use]
pub fn home_roots(home: &Path) -> Vec<(AgentId, PathBuf)> {
    let gemini = home.join(".gemini");
    vec![
        (AgentId::ClaudeCode, home.join(".claude").join("projects")),
        (AgentId::Codex, home.join(".codex").join("sessions")),
        (
            AgentId::Codex,
            home.join(".codex").join("archived_sessions"),
        ),
        (
            AgentId::Antigravity,
            gemini.join("antigravity").join("brain"),
        ),
        (
            AgentId::Antigravity,
            gemini.join("antigravity-ide").join("brain"),
        ),
        (
            AgentId::Antigravity,
            gemini.join("antigravity-cli").join("brain"),
        ),
    ]
}

/// Linux home folders inside a running distro's share: `/root` and each `/home/<user>`.
#[must_use]
pub fn distro_homes(share: &Path) -> Vec<PathBuf> {
    let mut homes = vec![share.join("root")];
    homes.extend(
        std::fs::read_dir(share.join("home"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir()),
    );
    homes
}

const CHECKOUTS: &str = "/.noyce/worktrees/checkouts";

/// The home folder a path inside a distro is in: `/root` or `/home/<user>`.
fn home_of(linux: &str) -> Option<&str> {
    if linux == "/root" || linux.starts_with("/root/") {
        return Some("/root");
    }
    let user = linux.strip_prefix("/home/")?.split('/').next()?;
    (!user.is_empty()).then(|| &linux[.."/home/".len() + user.len()])
}

/// Where the worktrees of a project inside a distro go: in the home folder there. Windows cannot
/// open its own drives through the distro (`\\wsl.localhost\<distro>\mnt\c`), so a folder on them
/// could be made and read by one of the two sides only.
#[must_use]
pub fn checkouts_for(workspace: &Path) -> Option<PathBuf> {
    let (distro, linux) = noyce_core::wsl::unc_to_linux(&workspace.to_string_lossy())?;
    if linux.starts_with("/mnt/") {
        return None;
    }
    let base = match home_of(&linux) {
        Some(home) => home.to_owned(),
        None => {
            let homes = distro_homes(&distro_share(&distro));
            let user = homes.get(1)?.file_name()?.to_string_lossy().into_owned();
            format!("/home/{user}")
        }
    };
    noyce_core::wsl::linux_to_unc(&distro, &format!("{base}{CHECKOUTS}")).map(PathBuf::from)
}

/// The part after [`checkouts_for`] of a path in there, as Linux spells it.
#[must_use]
pub fn in_checkouts(path: &Path) -> Option<String> {
    let (_, linux) = noyce_core::wsl::unc_to_linux(&path.to_string_lossy())?;
    let rest = linux.strip_prefix(home_of(&linux)?)?;
    let rest = rest.strip_prefix(CHECKOUTS)?.strip_prefix('/')?;
    // Never out of there again: what is in there may be deleted.
    let inside = !rest.is_empty() && rest.split('/').all(|it| it != "..");
    inside.then(|| rest.to_owned())
}

/// Drops roots already listed under another spelling (`wsl$` vs `wsl.localhost`, case).
#[must_use]
pub fn dedupe_roots(roots: Vec<AgentRoot>) -> Vec<AgentRoot> {
    let mut seen: Vec<String> = Vec::new();
    roots
        .into_iter()
        .filter(|r| {
            let key = root_key(&r.path);
            if seen.contains(&key) {
                false
            } else {
                seen.push(key);
                true
            }
        })
        .collect()
}

fn root_key(path: &Path) -> String {
    let s = path.to_string_lossy();
    match noyce_core::wsl::unc_to_linux(&s) {
        Some((d, l)) => format!("wsl:{}:{l}", d.to_lowercase()),
        None => s.into_owned(),
    }
}

/// Whether a path lives on a WSL share. 9P change events are unreliable there, so such
/// roots are polled instead of watched.
#[must_use]
pub fn is_wsl_path(path: &Path) -> bool {
    noyce_core::wsl::distro_of(&path.to_string_lossy()).is_some()
}

/// Agent roots of every running distro, cached for 60 s. Empty off Windows, when WSL is
/// absent, when `NOYCE_DISABLE_WSL` is set, or when
/// `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `GEMINI_HOME` are all set.
#[must_use]
pub fn discover_wsl_roots() -> Vec<AgentRoot> {
    #[cfg(windows)]
    {
        static CACHE: Mutex<Option<(Instant, Vec<AgentRoot>)>> = Mutex::new(None);
        // Pinning every agent home (as hermetic tests do) means "only these roots".
        let pinned = ["CLAUDE_CONFIG_DIR", "CODEX_HOME", "GEMINI_HOME"]
            .iter()
            .all(|k| std::env::var_os(k).is_some());
        if pinned || noyce_core::env::var_os("DISABLE_WSL").is_some() {
            return Vec::new();
        }
        let Ok(mut cache) = CACHE.lock() else {
            return Vec::new();
        };
        if let Some((at, roots)) = cache.as_ref()
            && at.elapsed() < RECHECK
        {
            return roots.clone();
        }
        let roots = scan_windows();
        *cache = Some((Instant::now(), roots.clone()));
        roots
    }
    #[cfg(not(windows))]
    Vec::new()
}

/// Running distros now (uncached). Empty when WSL is absent or nothing runs.
#[must_use]
pub fn running_distros() -> Vec<String> {
    #[cfg(windows)]
    {
        if noyce_core::env::var_os("DISABLE_WSL").is_some() {
            return Vec::new();
        }
        let registered = registry_distros();
        if registered.is_empty() {
            return Vec::new();
        }
        running_registered(&registered, &wsl_running())
    }
    #[cfg(not(windows))]
    Vec::new()
}

#[cfg(windows)]
static RUNNING: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);

/// [`running_distros`] as seen at most 5 seconds ago, for checks made many times a minute: each
/// fresh answer runs `reg.exe` and `wsl.exe`.
#[must_use]
pub fn running_distros_recent() -> Vec<String> {
    #[cfg(windows)]
    if let Ok(cache) = RUNNING.lock()
        && let Some((at, running)) = cache.as_ref()
        && at.elapsed() < Duration::from_secs(5)
    {
        return running.clone();
    }
    refresh_running_distros()
}

/// [`running_distros`] read now, and kept as the answer of [`running_distros_recent`], so a
/// launch that just found or started a distro is not refused by an older answer.
#[must_use]
pub fn refresh_running_distros() -> Vec<String> {
    let running = running_distros();
    #[cfg(windows)]
    if let Ok(mut cache) = RUNNING.lock() {
        *cache = Some((Instant::now(), running.clone()));
    }
    running
}

/// Starts `distro` and waits until it answers (at most the scan timeout), then refreshes the
/// running list. Only an explicit launch calls it (ADR 0060): a worktree launch checks the
/// folder with git inside the distro, which a stopped distro would refuse. Blocking. Does
/// nothing off Windows.
pub fn start_distro(distro: &str) {
    if cfg!(windows) && safe_distro(distro) {
        let _ = run_bounded(&["-d", distro, "--exec", "true"].map(str::to_owned));
    }
    let _ = refresh_running_distros();
}

/// Every registered distro, running or not (registry only, never boots anything).
#[must_use]
pub fn registered_distros() -> Vec<String> {
    #[cfg(windows)]
    {
        if noyce_core::env::var_os("DISABLE_WSL").is_some() {
            return Vec::new();
        }
        registry_distros()
    }
    #[cfg(not(windows))]
    Vec::new()
}

/// Whether Claude `settings.json` text already carries a Noyce hook.
#[must_use]
pub fn settings_has_noyce_hook(settings: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(settings) else {
        return false;
    };
    // Integrated means the hooks and a status line that tags limits with this distro, so a
    // distro's readings never land on the Windows host's card.
    value.get("hooks").is_some_and(|hooks| {
        let text = hooks.to_string();
        text.contains("noyce") || text.contains("gnomcode")
    }) && value
        .pointer("/statusLine/command")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|command| command.contains("statusline --origin wsl:"))
}

/// Programs the Noyce hook and status-line commands run, as written in Claude `settings.json`.
/// A program moved or uninstalled since integration fails every tool call with ENOENT, so
/// "integrated" also needs each of these to exist.
#[must_use]
pub fn noyce_hook_programs(settings: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(settings) else {
        return Vec::new();
    };
    fn commands(value: &serde_json::Value, out: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, item) in map {
                    match item {
                        serde_json::Value::String(text) if key == "command" => {
                            out.push(text.clone());
                        }
                        _ => commands(item, out),
                    }
                }
            }
            serde_json::Value::Array(items) => items.iter().for_each(|item| commands(item, out)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    if let Some(hooks) = value.get("hooks") {
        commands(hooks, &mut found);
    }
    if let Some(line) = value
        .pointer("/statusLine/command")
        .and_then(serde_json::Value::as_str)
    {
        found.push(line.to_owned());
    }
    let mut programs: Vec<String> = found
        .iter()
        .filter(|command| command.contains("noyce") || command.contains("gnomcode"))
        .filter_map(|command| {
            let command = command.trim_start();
            let program =
                if let Some(quote) = command.chars().next().filter(|c| *c == '"' || *c == '\'') {
                    let quoted = &command[1..];
                    &quoted[..quoted.find(quote)?]
                } else {
                    // Unquoted, a path with spaces still ends at the first space after its own name.
                    let lower = command.to_ascii_lowercase();
                    let name = lower.find("noyce").or_else(|| lower.find("gnomcode"))?;
                    let end = command[name..]
                        .find(' ')
                        .map_or(command.len(), |i| name + i);
                    &command[..end]
                };
            (!program.is_empty()).then(|| program.to_owned())
        })
        .collect();
    programs.sort();
    programs.dedup();
    programs
}

/// Where a program path from a distro's settings lives as seen from Windows: `/mnt/c/x` is
/// `C:\x`, any other absolute Linux path is inside the distro's share, and a Windows path
/// stays as it is.
#[must_use]
pub fn distro_program_path(share: &Path, program: &str) -> Option<PathBuf> {
    if let Some(rest) = program.strip_prefix("/mnt/") {
        let mut parts = rest.splitn(2, '/');
        let drive = parts.next().filter(|d| d.len() == 1)?;
        let tail = parts.next().unwrap_or("").replace('/', "\\");
        return Some(PathBuf::from(format!(
            "{}:\\{tail}",
            drive.to_ascii_uppercase()
        )));
    }
    if let Some(rest) = program.strip_prefix('/') {
        return Some(share.join(rest.replace('/', "\\")));
    }
    let bytes = program.as_bytes();
    (bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        .then(|| PathBuf::from(program))
}

/// `C:\Program Files\G\noyce.exe` as seen from inside a distro: `/mnt/c/Program Files/G/noyce.exe`.
#[must_use]
pub fn windows_to_wsl_path(path: &str) -> Option<String> {
    let mut chars = path.chars();
    let drive = chars.next().filter(char::is_ascii_alphabetic)?;
    if chars.next() != Some(':') {
        return None;
    }
    let rest = chars.as_str().replace('\\', "/");
    Some(format!("/mnt/{}{rest}", drive.to_ascii_lowercase()))
}

/// The `wsl.exe` arguments of the shared agent scan (`noyce_core::agent_cli::unix_scan_script`)
/// in `distro`: run in the user's own login shell (bash, zsh or another POSIX shell; `sh`
/// otherwise), so PATH is what they get in a terminal there, plus the install folders and nvm.
/// `None` for an unsafe distro name.
#[must_use]
pub fn agent_scan_args(distro: &str) -> Option<Vec<String>> {
    scan_args(distro, noyce_core::agent_cli::scan_programs())
}

/// [`agent_scan_args`] for any `programs` (names or absolute Linux paths).
#[must_use]
pub fn scan_args<'a>(
    distro: &str,
    programs: impl IntoIterator<Item = &'a str>,
) -> Option<Vec<String>> {
    login_shell_args(distro, &noyce_core::agent_cli::unix_scan_script(), programs)
}

/// The `wsl.exe` arguments that run `script` with `extra` arguments in the user's own login shell in
/// `distro` (bash, zsh or another POSIX shell; `sh` otherwise), so it sees the PATH and
/// variables (such as `DOCKER_HOST`) they get in a terminal there. `None` for an unsafe distro
/// name.
#[must_use]
pub fn login_shell_args<'a>(
    distro: &str,
    script: &str,
    extra: impl IntoIterator<Item = &'a str>,
) -> Option<Vec<String>> {
    if !safe_distro(distro) {
        return None;
    }
    const LOGIN: &str = r#"S=$(getent passwd "$(id -un)" 2>/dev/null | cut -d: -f7); case "$S" in */bash|*/zsh|*/sh|*/dash|*/ksh|*/mksh|*/ash) ;; *) S=/bin/sh ;; esac; [ -x "$S" ] || S=/bin/sh; exec "$S" -lc "$0" noyce "$@""#;
    let mut args: Vec<String> = ["-d", distro, "--exec", "sh", "-c", LOGIN]
        .map(str::to_owned)
        .to_vec();
    args.push(script.to_owned());
    args.extend(extra.into_iter().map(str::to_owned));
    Some(args)
}

/// A distro name safe to pass to `wsl.exe -d`: letters, digits, `-`, `_` and `.`, not
/// starting with `-`.
fn safe_distro(distro: &str) -> bool {
    !distro.is_empty()
        && !distro.starts_with('-')
        && distro
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// How long one scan answers for a distro. Short, so installing an agent shows up quickly.
const SCAN_TTL: std::time::Duration = std::time::Duration::from_secs(10);
/// A login shell that does not answer in time (a profile waiting for input) counts as no answer.
const SCAN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

type ScanCache = Vec<(
    String,
    std::time::Instant,
    Option<std::sync::Arc<noyce_core::agent_cli::CliScan>>,
)>;
static SCANS: std::sync::Mutex<ScanCache> = std::sync::Mutex::new(Vec::new());
static SCAN_RUN: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// [`cli_scan`]'s own scans of programs the shared scan skips, per distro and program.
type ProgramScans = Vec<(
    String,
    String,
    std::time::Instant,
    Option<std::sync::Arc<noyce_core::agent_cli::CliScan>>,
)>;
static PROGRAM_SCANS: std::sync::Mutex<ProgramScans> = std::sync::Mutex::new(Vec::new());

/// Where each agent CLI is inside `distro`, the one detection every WSL caller uses (launch,
/// setup, the picker, model lists, sign-in checks). Cached for a few seconds. A stopped distro
/// is scanned only when `boot` is set (an explicit launch); otherwise `None`, as when WSL does
/// not answer. Blocking.
#[must_use]
pub fn agent_clis(
    distro: &str,
    boot: bool,
) -> Option<std::sync::Arc<noyce_core::agent_cli::CliScan>> {
    let cached = || {
        SCANS
            .lock()
            .ok()?
            .iter()
            .find(|(name, at, _)| name.eq_ignore_ascii_case(distro) && at.elapsed() < SCAN_TTL)
            .map(|(_, _, scan)| scan.clone())
    };
    if let Some(hit) = cached() {
        return hit;
    }
    if !boot
        && !running_distros_recent()
            .iter()
            .any(|running| running.eq_ignore_ascii_case(distro))
    {
        return None;
    }
    let _one_at_a_time = SCAN_RUN.lock();
    if let Some(hit) = cached() {
        return hit;
    }
    let scan = run_scan(&agent_scan_args(distro)?).map(std::sync::Arc::new);
    if let Ok(mut cache) = SCANS.lock() {
        cache.retain(|(name, _, _)| !name.eq_ignore_ascii_case(distro));
        cache.push((distro.to_owned(), std::time::Instant::now(), scan.clone()));
    }
    scan
}

/// One uncached scan of `distro` for `programs` (a CLI profile's command, by name or Linux
/// path). It may start a stopped distro, so only an explicit launch calls it. Blocking.
#[must_use]
pub fn find_programs(distro: &str, programs: &[&str]) -> Option<noyce_core::agent_cli::CliScan> {
    run_scan(&scan_args(distro, programs.iter().copied())?)
}

/// The scan that says whether `program` is installed in `distro`: the shared scan
/// ([`agent_clis`], cached) for the programs it looks for, one uncached scan for that program
/// otherwise (a terminal agent Noyce has no preset for), cached like the shared one so a launch
/// and its preflight check scan once. It may start a stopped distro, so only an explicit launch
/// calls it. Blocking.
#[must_use]
pub fn cli_scan(
    distro: &str,
    program: &str,
) -> Option<std::sync::Arc<noyce_core::agent_cli::CliScan>> {
    if noyce_core::agent_cli::scan_programs().any(|known| known == program) {
        return agent_clis(distro, true);
    }
    let this = |d: &String, p: &String| d.eq_ignore_ascii_case(distro) && p == program;
    let cached = PROGRAM_SCANS.lock().ok().and_then(|scans| {
        scans
            .iter()
            .find(|(d, p, at, _)| this(d, p) && at.elapsed() < SCAN_TTL)
            .map(|(.., scan)| scan.clone())
    });
    if let Some(hit) = cached {
        return hit;
    }
    let scan = find_programs(distro, &[program]).map(std::sync::Arc::new);
    if let Ok(mut scans) = PROGRAM_SCANS.lock() {
        scans.retain(|(d, p, at, _)| !this(d, p) && at.elapsed() < SCAN_TTL);
        scans.push((
            distro.to_owned(),
            program.to_owned(),
            std::time::Instant::now(),
            scan.clone(),
        ));
    }
    scan
}

/// The last scan of `distro`, however old, without scanning: for showing what is known about a
/// place that may be stopped now.
#[must_use]
pub fn last_scan(distro: &str) -> Option<std::sync::Arc<noyce_core::agent_cli::CliScan>> {
    SCANS
        .lock()
        .ok()?
        .iter()
        .find(|(name, _, _)| name.eq_ignore_ascii_case(distro))
        .and_then(|(_, _, scan)| scan.clone())
}

/// Drops the cached scan of `distro`, so the next check looks again (a Refresh button).
pub fn forget_agent_clis(distro: &str) {
    if let Ok(mut cache) = SCANS.lock() {
        cache.retain(|(name, _, _)| !name.eq_ignore_ascii_case(distro));
    }
    if let Ok(mut scans) = PROGRAM_SCANS.lock() {
        scans.retain(|(name, ..)| !name.eq_ignore_ascii_case(distro));
    }
}

/// Why the agent `program` at `path` in a running `distro` cannot work, or `None` when it can
/// or did not answer. Blocking.
#[must_use]
pub fn agent_broken(
    distro: &str,
    program: &str,
    path: &str,
) -> Option<noyce_core::agent_cli::Broken> {
    read_broken(&run_bounded(&broken_args(distro, program, path)?)?)
}

fn broken_args(distro: &str, program: &str, path: &str) -> Option<Vec<String>> {
    use noyce_core::agent_cli::{BROKEN_FUNCTION, TIME_LIMIT, find};
    let helper = find(program).and_then(|cli| cli.helper).unwrap_or_default();
    login_shell_args(
        distro,
        &format!(
            "[ -n \"${{ZSH_VERSION-}}\" ] && emulate sh\n{BROKEN_FUNCTION}\n{TIME_LIMIT}\nnoyce_broken \"$@\""
        ),
        [program, path, helper],
    )
}

fn read_broken(stdout: &str) -> Option<noyce_core::agent_cli::Broken> {
    stdout
        .lines()
        .filter_map(|line| line.strip_prefix("broken=")?.split_once('='))
        .find_map(|(_, reason)| noyce_core::agent_cli::Broken::parse(reason))
}

fn run_scan(args: &[String]) -> Option<noyce_core::agent_cli::CliScan> {
    noyce_core::agent_cli::parse_scan(&run_bounded(args)?)
}

/// Runs `wsl.exe args` hidden and returns what it printed, or `None` when it could not start or
/// did not finish within the scan timeout (it is stopped then).
fn run_bounded(args: &[String]) -> Option<String> {
    use std::io::Read as _;
    let mut command = std::process::Command::new("wsl.exe");
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = (&mut stdout).take(256 * 1024).read_to_string(&mut text);
        text
    });
    let deadline = std::time::Instant::now() + SCAN_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    reader.join().ok()
}

/// Running distros that have `binary` installed, from the shared scan ([`agent_clis`]). Never
/// boots a distro: one that is not already running is not reported.
///
/// The host's own copy is not included; the caller checks that separately, so that the Windows
/// install and each distro's install are offered as the separate things they are.
#[must_use]
pub fn distros_with_cli(binary: &str) -> Vec<String> {
    running_distros_recent()
        .into_iter()
        .filter(|distro| agent_clis(distro, false).is_some_and(|scan| scan.get(binary).is_some()))
        .collect()
}

/// Claude config folders (`~/.claude`) of a running distro, with whether each has the
/// Noyce hook. Reads only; empty for a stopped distro (never boots it).
#[must_use]
pub fn claude_hook_states(distro: &str) -> Vec<(PathBuf, bool)> {
    if !running_distros()
        .iter()
        .any(|d| d.eq_ignore_ascii_case(distro))
    {
        return Vec::new();
    }
    distro_homes(&distro_share(distro))
        .into_iter()
        .map(|home| home.join(".claude"))
        .filter(|dir| dir.is_dir())
        .map(|dir| {
            let share = distro_share(distro);
            let hooked = std::fs::read_to_string(dir.join("settings.json")).is_ok_and(|text| {
                // A hook whose program was moved or removed fails every tool call: it needs
                // setting up again, the same as a missing one.
                settings_has_noyce_hook(&text)
                    && noyce_hook_programs(&text).iter().all(|program| {
                        distro_program_path(&share, program).is_none_or(|path| path.is_file())
                    })
            });
            (dir, hooked)
        })
        .collect()
}

#[cfg(windows)]
fn hidden(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new(program);
    c.creation_flags(0x0800_0000);
    c
}

#[cfg(windows)]
fn registry_distros() -> Vec<String> {
    hidden("reg.exe")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss",
            "/s",
        ])
        .output()
        .ok()
        .map(|o| parse_lxss_registry(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

/// `wsl.exe -l --running` lists without starting any distro.
#[cfg(windows)]
fn wsl_running() -> Vec<String> {
    hidden("wsl.exe")
        .args(["-l", "--running", "-q"])
        .output()
        .ok()
        .map(|o| parse_running_list(&o.stdout))
        .unwrap_or_default()
}

#[cfg(windows)]
fn scan_windows() -> Vec<AgentRoot> {
    let mut roots = Vec::new();
    for distro in running_distros() {
        for home in distro_homes(&distro_share(&distro)) {
            for (agent, path) in home_roots(&home) {
                roots.push(AgentRoot {
                    agent,
                    exists: path.is_dir(),
                    path,
                });
            }
        }
    }
    dedupe_roots(roots)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REG: &str = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Lxss\r\n    DefaultDistribution    REG_SZ    {8a}\r\n\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Lxss\\{8a}\r\n    State    REG_DWORD    0x1\r\n    DistributionName    REG_SZ    Ubuntu-22.04\r\n    BasePath    REG_SZ    C:\\x\r\n\r\nHKEY_CURRENT_USER\\Lxss\\{9b}\r\n    DistributionName    REG_SZ    Debian\r\n";

    /// A terminal agent Noyce has no preset for is looked for by its own scan: the shared scan
    /// does not look for it, so its answer ("not found") must not refuse the launch. A name
    /// `wsl.exe` would refuse keeps this test from starting anything.
    #[test]
    fn a_program_the_shared_scan_skips_gets_its_own_scan() {
        let distro = "Noyce Seed";
        let shared = noyce_core::agent_cli::CliScan {
            found: vec![("aider".into(), "/usr/bin/aider".into())],
            path: None,
            userns: None,
        };
        SCANS.lock().expect("scans").push((
            distro.to_owned(),
            std::time::Instant::now(),
            Some(std::sync::Arc::new(shared.clone())),
        ));
        assert_eq!(cli_scan(distro, "aider").as_deref(), Some(&shared));
        assert_eq!(cli_scan(distro, "mytool"), None);
        forget_agent_clis(distro);
    }

    /// A launch's own scan for a program with no preset answers the launch that follows the
    /// preflight check too, so the login shell runs once, until a Refresh forgets it.
    #[test]
    fn a_program_scan_is_reused_until_forgotten() {
        let distro = "Noyce Seed Two";
        let found = std::sync::Arc::new(noyce_core::agent_cli::CliScan {
            found: vec![("mytool".into(), "/opt/mytool".into())],
            path: None,
            userns: None,
        });
        PROGRAM_SCANS.lock().expect("scans").push((
            distro.to_owned(),
            "mytool".to_owned(),
            std::time::Instant::now(),
            Some(found.clone()),
        ));
        assert_eq!(cli_scan(distro, "mytool"), Some(found));
        assert_eq!(cli_scan(distro, "other"), None);
        forget_agent_clis(distro);
        assert_eq!(cli_scan(distro, "mytool"), None);
    }

    /// The scan runs the user's login shell with the shared script and every agent program as
    /// separate arguments (never spliced into the script), and refuses unsafe distro names.
    #[test]
    fn the_agent_scan_runs_a_login_shell_with_every_agent() {
        let args = agent_scan_args("Ubuntu-22.04").expect("safe");
        assert_eq!(args[..5], ["-d", "Ubuntu-22.04", "--exec", "sh", "-c"]);
        assert!(args[5].contains("getent passwd") && args[5].contains("-lc"));
        assert_eq!(args[6], noyce_core::agent_cli::unix_scan_script());
        assert_eq!(
            args[7..],
            [
                "claude", "codex", "agy", "opencode", "aider", "goose", "cline", "gemini",
                "copilot", "kiro-cli", "kimi", "qwen", "auggie", "grok"
            ]
        );
        assert!(agent_scan_args("-d").is_none());
        assert!(agent_scan_args("Ub untu").is_none());
    }

    /// The scan script itself, run in a real login shell with a temporary home laid out like
    /// Ubuntu (`~/.profile` adds `~/.local/bin`; nvm is set up only in `~/.bashrc`, which a
    /// login shell does not read): every agent is found wherever it was installed.
    #[cfg(unix)]
    #[test]
    fn the_scan_finds_local_bin_and_nvm_installs_in_a_login_shell() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().expect("home");
        let put = |dir: &Path, name: &str| {
            std::fs::create_dir_all(dir).expect("dir");
            std::fs::write(dir.join(name), "#!/bin/sh\n").expect("cli");
            std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o755))
                .expect("mode");
        };
        let local = home.path().join(".local").join("bin");
        let nvm = home
            .path()
            .join(".nvm")
            .join("versions")
            .join("node")
            .join("v22.4.1")
            .join("bin");
        put(&local, "claude");
        put(&nvm, "codex");
        put(&home.path().join(".gemini").join("bin"), "agy");
        put(&home.path().join(".opencode").join("bin"), "opencode");
        std::fs::create_dir_all(home.path().join(".nvm").join("alias")).expect("alias");
        std::fs::write(home.path().join(".nvm").join("alias").join("default"), "22")
            .expect("default");
        std::fs::write(
            home.path().join(".profile"),
            "if [ -d \"$HOME/.local/bin\" ] ; then PATH=\"$HOME/.local/bin:$PATH\"; fi\necho profile noise\n",
        )
        .expect("profile");
        std::fs::write(
            home.path().join(".bashrc"),
            "case $- in *i*) ;; *) return;; esac\nexport NVM_DIR=\"$HOME/.nvm\"\n",
        )
        .expect("bashrc");
        let args = agent_scan_args("Ubuntu").expect("args");
        let out = std::process::Command::new(&args[3])
            .args(&args[4..])
            .env("HOME", home.path())
            .env_remove("NVM_DIR")
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("sh");
        let text = String::from_utf8_lossy(&out.stdout);
        let scan = noyce_core::agent_cli::parse_scan(&text).expect("marker");
        let at = |dir: &Path, name: &str| dir.join(name).to_string_lossy().into_owned();
        assert_eq!(
            scan.get("claude"),
            Some(at(&local, "claude").as_str()),
            "{text}"
        );
        assert_eq!(
            scan.get("codex"),
            Some(at(&nvm, "codex").as_str()),
            "{text}"
        );
        assert!(
            scan.get("agy")
                .is_some_and(|p| p.ends_with("/.gemini/bin/agy")),
            "{text}"
        );
        assert!(
            scan.get("opencode")
                .is_some_and(|p| p.ends_with("/.opencode/bin/opencode")),
            "{text}"
        );
        assert!(
            scan.path
                .as_deref()
                .is_some_and(|p| p.contains("/.local/bin")),
            "{text}"
        );
        // An empty home finds nothing.
        let empty = tempfile::tempdir().expect("empty");
        let out = std::process::Command::new(&args[3])
            .args(&args[4..])
            .env("HOME", empty.path())
            .env_remove("NVM_DIR")
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("sh");
        let scan = noyce_core::agent_cli::parse_scan(&String::from_utf8_lossy(&out.stdout))
            .expect("marker");
        assert!(
            scan.found
                .iter()
                .all(|(_, p)| !p.starts_with(&*empty.path().to_string_lossy()))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_distros_broken_agent_is_found_out() {
        use noyce_core::agent_cli::Broken;
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("dir");
        let ask = |program: &str, body: &str| {
            let file = dir.path().join(program);
            std::fs::write(&file, body).expect("write");
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("mode");
            let args = broken_args("Ubuntu", program, &file.to_string_lossy()).expect("safe");
            let out = std::process::Command::new(&args[3])
                .args(&args[4..])
                .env("HOME", dir.path())
                .output()
                .expect("sh");
            read_broken(&String::from_utf8_lossy(&out.stdout))
        };
        assert_eq!(ask("claude", "#!/bin/sh\nexit 1\n"), Some(Broken::Start));
        assert_eq!(ask("claude", "#!/bin/sh\nexit 0\n"), None);
        let codex = "exit 0 # codex-code-mode-host\n";
        assert_eq!(ask("codex", codex), Some(Broken::Helper));
        std::fs::write(dir.path().join("codex-code-mode-host"), "x").expect("helper");
        assert_eq!(ask("codex", codex), None);
    }

    /// nvm's default alias is often `node`, `lts/*` or a major version. The scan picks the same
    /// Node folder as this computer's lookup (`nvm_default_version`: the newest match), in `sh`
    /// and in zsh, whose NOMATCH option used to end the whole scan at a glob that matched nothing.
    #[cfg(unix)]
    #[test]
    fn the_scan_picks_nvms_default_node_like_this_computer_in_sh_and_zsh() {
        use std::os::unix::fs::PermissionsExt;
        // Found on this PATH: the scan itself runs with a plain one.
        let shells: Vec<PathBuf> = ["sh", "zsh"]
            .into_iter()
            .filter_map(|shell| {
                std::env::split_paths(&std::env::var_os("PATH")?)
                    .map(|dir| dir.join(shell))
                    .find(|path| path.is_file())
            })
            .collect();
        let cases: [(Option<&str>, &[&str]); 6] = [
            (Some("node"), &["v16.20.2", "v22.4.1", "v9.11.2"]),
            (Some("lts/*"), &["v16.20.2", "v22.4.1", "v9.11.2"]),
            (Some("22"), &["v22.11.0", "v22.4.1", "v20.1.0"]),
            (Some("v20.1.0"), &["v22.11.0", "v20.1.0"]),
            (Some("18"), &["v16.20.2", "v20.1.0"]),
            (None, &["v16.20.2", "v20.1.0"]),
        ];
        for (alias, versions) in cases {
            let home = tempfile::tempdir().expect("home");
            let nvm = home.path().join(".nvm");
            for version in versions {
                let bin = nvm.join("versions").join("node").join(version).join("bin");
                std::fs::create_dir_all(&bin).expect("bin");
                std::fs::write(bin.join("codex"), "#!/bin/sh\n").expect("cli");
                std::fs::set_permissions(bin.join("codex"), std::fs::Permissions::from_mode(0o755))
                    .expect("mode");
            }
            if let Some(alias) = alias {
                std::fs::create_dir_all(nvm.join("alias")).expect("alias");
                std::fs::write(nvm.join("alias").join("default"), format!("{alias}\n"))
                    .expect("default");
            }
            let installed: Vec<String> = versions.iter().map(|v| (*v).to_owned()).collect();
            let expected =
                noyce_core::agent_cli::nvm_default_version(&installed, alias).expect("version");
            for shell in &shells {
                let out = std::process::Command::new(shell)
                    .args(["-lc", &noyce_core::agent_cli::unix_scan_script(), "noyce"])
                    .args(["codex", "claude"])
                    .env("HOME", home.path())
                    .env_remove("NVM_DIR")
                    .env("PATH", "/usr/bin:/bin")
                    .output()
                    .expect("shell");
                let text = String::from_utf8_lossy(&out.stdout);
                let scan = noyce_core::agent_cli::parse_scan(&text);
                assert!(
                    scan.as_ref()
                        .and_then(|scan| scan.get("codex"))
                        .is_some_and(|path| path.ends_with(&format!("/{expected}/bin/codex"))),
                    "{} {alias:?}: expected {expected}, got {text} {}",
                    shell.display(),
                    String::from_utf8_lossy(&out.stderr)
                );
                assert!(
                    scan.is_some_and(|scan| scan.path.is_some()),
                    "{}: {text}",
                    shell.display()
                );
            }
        }
        assert!(shells.iter().any(|shell| shell.ends_with("sh")));
    }

    /// Live, read-only: the real scan through `wsl.exe` in `NOYCE_LIVE_DISTRO`. Run by hand
    /// (`--ignored`) on a machine with WSL.
    #[test]
    #[ignore = "needs a real WSL distro"]
    fn live_agent_scan() {
        let distro = std::env::var("NOYCE_LIVE_DISTRO").unwrap_or_else(|_| "Ubuntu-22.04".into());
        let scan = agent_clis(&distro, true).expect("wsl.exe answered");
        println!("{scan:?}");
    }

    #[test]
    fn parses_registry_distros() {
        assert_eq!(parse_lxss_registry(REG), vec!["Ubuntu-22.04", "Debian"]);
        assert!(parse_lxss_registry("").is_empty());
    }

    #[test]
    fn registry_skips_docker_desktop_distros() {
        let reg = format!(
            "{REG}    DistributionName    REG_SZ    docker-desktop\r\n    DistributionName    REG_SZ    docker-desktop-data\r\n    DistributionName    REG_SZ    docker-desktop-dev\r\n"
        );
        assert_eq!(
            parse_lxss_registry(&reg),
            vec!["Ubuntu-22.04", "Debian", "docker-desktop-dev"]
        );
    }

    #[test]
    fn parses_utf16_and_utf8_running_lists() {
        let utf16: Vec<u8> = "Ubuntu-22.04\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(parse_running_list(&utf16), vec!["Ubuntu-22.04"]);
        assert_eq!(parse_running_list(b"Debian\n"), vec!["Debian"]);
        // The "nothing running" message is a sentence, not a distro.
        assert!(parse_running_list(b"There are no running distributions.\n").is_empty());
    }

    #[test]
    fn hook_detection_and_interop_paths() {
        assert!(settings_has_noyce_hook(
            r#"{"hooks":{"PreToolUse":[{"hooks":[{"command":"/mnt/c/x/noyce.exe hook"}]}]},"statusLine":{"command":"/mnt/c/x/noyce.exe statusline --origin wsl:Ubuntu"}}"#
        ));
        assert!(
            !settings_has_noyce_hook(
                r#"{"hooks":{"PreToolUse":[{"hooks":[{"command":"/mnt/c/x/noyce.exe hook"}]}]}}"#
            ),
            "hooks without a tagged status line still need setting up"
        );
        assert!(!settings_has_noyce_hook(r#"{"hooks":{}}"#));
        assert!(!settings_has_noyce_hook("not json"));
        assert_eq!(
            windows_to_wsl_path(r"C:\Program Files\G\noyce.exe").as_deref(),
            Some("/mnt/c/Program Files/G/noyce.exe")
        );
        assert_eq!(windows_to_wsl_path("/usr/bin/x"), None);
        assert!(claude_hook_states("NoSuchDistro").is_empty());
    }

    #[test]
    fn hook_programs_are_found_so_a_moved_install_reads_as_missing() {
        let settings = r#"{"hooks":{"PreToolUse":[{"hooks":[{"command":"'/mnt/c/Users/u/AppData/Local/Gnomcode/desktop/gnomcode.exe' hook"}]},{"hooks":[{"command":"other-tool run"}]}],"Stop":[{"hooks":[{"command":"\"/mnt/c/Program Files/Noyce/noyce.exe\" hook stop"}]}]},"statusLine":{"command":"/mnt/c/Program Files/Noyce/noyce.exe statusline --origin wsl:U"}}"#;
        let programs = noyce_hook_programs(settings);
        assert_eq!(
            programs,
            vec![
                "/mnt/c/Program Files/Noyce/noyce.exe".to_owned(),
                "/mnt/c/Users/u/AppData/Local/Gnomcode/desktop/gnomcode.exe".to_owned(),
            ]
        );
        assert!(!programs.iter().any(|p| p.contains("other-tool")));
        assert!(noyce_hook_programs("not json").is_empty());
        let share = distro_share("Ubuntu");
        assert_eq!(
            distro_program_path(&share, "/mnt/c/Program Files/Noyce/noyce.exe"),
            Some(PathBuf::from(r"C:\Program Files\Noyce\noyce.exe"))
        );
        assert_eq!(
            distro_program_path(&share, "/usr/local/bin/noyce"),
            Some(share.join(r"usr\local\bin\noyce"))
        );
        assert_eq!(distro_program_path(&share, "noyce"), None);
    }

    #[test]
    fn stopped_distro_is_skipped() {
        let reg = vec!["Ubuntu-22.04".to_owned(), "Debian".to_owned()];
        assert_eq!(
            running_registered(&reg, &["ubuntu-22.04".to_owned()]),
            vec!["Ubuntu-22.04"]
        );
        assert!(running_registered(&reg, &[]).is_empty());
    }

    #[test]
    fn builds_home_roots_under_share() {
        let home = distro_share("Ubuntu").join("home").join("a");
        let roots = home_roots(&home);
        assert_eq!(roots.len(), 6);
        assert!(roots[0].1.ends_with(Path::new(".claude").join("projects")));
        assert!(roots.iter().all(|(_, p)| is_wsl_path(p)));
        assert!(!is_wsl_path(Path::new("relative/.claude")));
    }

    #[test]
    fn dedupes_two_spellings() {
        let r = |p: &str| AgentRoot {
            agent: AgentId::ClaudeCode,
            path: PathBuf::from(p),
            exists: true,
        };
        let out = dedupe_roots(vec![
            r(r"\\wsl.localhost\Ubuntu\home\a\.claude\projects"),
            r(r"\\wsl$\ubuntu\home\a\.claude\projects"),
            r("other"),
        ]);
        assert_eq!(out.len(), 2);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "reads this machine's WSL state; run manually"]
    fn live_discovery_is_read_only() {
        let before = running_distros();
        let roots = discover_wsl_roots();
        assert_eq!(
            running_distros(),
            before,
            "discovery must not start a distro"
        );
        eprintln!(
            "registered={:?} running={before:?} existing_roots={:?}",
            registered_distros(),
            roots
                .iter()
                .filter(|r| r.exists)
                .map(|r| &r.path)
                .collect::<Vec<_>>()
        );
    }

    /// Windows refuses `\\wsl.localhost\<distro>\mnt\c`, so a worktree there cannot be made.
    #[test]
    fn worktrees_of_a_project_in_a_distro_stay_in_the_distro() {
        let of = |path: &str| {
            checkouts_for(Path::new(path)).map(|it| it.to_string_lossy().replace('\\', "/"))
        };
        assert_eq!(
            of(r"\\wsl.localhost\Ubuntu\home\ada\code\shop").as_deref(),
            Some("//wsl.localhost/Ubuntu/home/ada/.noyce/worktrees/checkouts")
        );
        assert_eq!(
            of(r"\\wsl.localhost\Ubuntu\root\shop").as_deref(),
            Some("//wsl.localhost/Ubuntu/root/.noyce/worktrees/checkouts")
        );
        for native in [
            r"C:\code\shop",
            "/home/ada/shop",
            r"\\wsl.localhost\Ubuntu\mnt\c\shop",
        ] {
            assert_eq!(of(native), None, "{native}");
        }
        let rest = |path: &str| in_checkouts(Path::new(path));
        let home = r"\\wsl.localhost\Ubuntu\home\ada";
        assert_eq!(
            rest(&format!(r"{home}\.noyce\worktrees\checkouts\codex-1\shop")).as_deref(),
            Some("codex-1/shop")
        );
        // Nothing else counts as one: what is in there may be deleted.
        for other in [
            format!(r"{home}\.noyce\worktrees\checkouts"),
            format!(r"{home}\code\.noyce\worktrees\checkouts\codex-1\shop"),
            format!(r"{home}\.noyce\worktrees\checkouts\codex-1\..\..\..\..\code"),
            format!(r"{home}\code\shop"),
            "/home/ada/.noyce/worktrees/checkouts/codex-1/shop".to_owned(),
        ] {
            assert_eq!(rest(&other), None, "{other}");
        }
    }
}
