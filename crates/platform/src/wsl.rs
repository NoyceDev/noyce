//! WSL discovery on Windows (ADR 0060). Distros come from the `Lxss` registry key and
//! only running ones are read; nothing here ever boots a distro. Any failure fails open
//! to "no WSL roots".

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

/// Parses `reg query HKCU\...\Lxss /s` output into distro names (registry order).
#[must_use]
pub fn parse_lxss_registry(output: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in output.lines() {
        let mut cols = line.split_whitespace();
        if cols.next() == Some("DistributionName") && cols.next() == Some("REG_SZ") {
            let name = cols.collect::<Vec<_>>().join(" ");
            if !name.is_empty() && !names.contains(&name) {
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

/// [`running_distros`] as seen at most 5 seconds ago, for checks made many times a minute: each
/// fresh answer runs `reg.exe` and `wsl.exe`.
#[must_use]
pub fn running_distros_recent() -> Vec<String> {
    #[cfg(windows)]
    {
        static CACHE: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
        let Ok(mut cache) = CACHE.lock() else {
            return running_distros();
        };
        if let Some((at, running)) = cache.as_ref()
            && at.elapsed() < Duration::from_secs(5)
        {
            return running.clone();
        }
        let running = running_distros();
        *cache = Some((Instant::now(), running.clone()));
        running
    }
    #[cfg(not(windows))]
    Vec::new()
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

/// Where a CLI agent is installed inside a distro, searched on that distro's share. Covers the
/// paths the official installers and the usual npm prefixes use.
#[cfg(windows)]
fn distro_cli_paths(home: &Path, binary: &str) -> Vec<PathBuf> {
    vec![
        home.join(".local").join("bin").join(binary),
        home.join(".claude").join("local").join(binary),
        home.join(".npm-global").join("bin").join(binary),
        home.join(".nvm").join("versions"),
        home.join("bin").join(binary),
    ]
}

/// Where an agent installed for the whole distro sits, read from the distro's share root. A
/// package manager, a `curl | sh` installer run with `sudo` and a snap all put the binary
/// outside any home folder, so a distro whose only copy is one of these is missed entirely
/// when just the homes are searched.
#[cfg(windows)]
fn distro_system_cli_paths(share: &Path, binary: &str) -> Vec<PathBuf> {
    vec![
        share.join("usr").join("bin").join(binary),
        share.join("usr").join("local").join("bin").join(binary),
        share.join("bin").join(binary),
        share.join("snap").join("bin").join(binary),
        share.join("usr").join("lib").join(binary).join(binary),
        share.join("opt").join(binary).join("bin").join(binary),
    ]
}

/// Whether `path` names an installed CLI. An `.nvm/versions` entry names a folder of versions,
/// so it is searched one level in for a `bin/<binary>` rather than expected to be the file.
#[cfg(windows)]
fn cli_at(path: &Path, binary: &str) -> bool {
    if path.ends_with("versions") {
        return std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| {
                std::fs::read_dir(entry.path())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .any(|v| v.path().join("bin").join(binary).is_file())
            });
    }
    path.is_file()
}

/// Running distros that have `binary` installed, found by reading each distro's share. Never
/// boots a distro: a distro that is not already running is not reported, because starting one
/// to answer a picker would be a surprising thing for opening a menu to do.
///
/// The host's own copy is not included; the caller checks that separately, so that the Windows
/// install and each distro's install are offered as the separate things they are.
#[must_use]
pub fn distros_with_cli(binary: &str) -> Vec<String> {
    #[cfg(windows)]
    {
        let mut found = Vec::new();
        for distro in running_distros() {
            let share = distro_share(&distro);
            let in_home = distro_homes(&share).into_iter().any(|home| {
                distro_cli_paths(&home, binary)
                    .iter()
                    .any(|path| cli_at(path, binary))
            });
            let installed = in_home
                || distro_system_cli_paths(&share, binary)
                    .iter()
                    .any(|path| cli_at(path, binary));
            if installed {
                found.push(distro);
            }
        }
        found
    }
    #[cfg(not(windows))]
    {
        let _ = binary;
        Vec::new()
    }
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

    /// Issue: Workers offered no WSL Claude at all on a machine running it, because the
    /// distro's only copy was `/usr/bin/claude`. A distro's agent is as often installed for
    /// the whole system (a package, a `sudo` installer, a snap) as into a home folder, and
    /// searching only the homes made those installs invisible.
    #[cfg(windows)]
    #[test]
    fn a_distro_agent_installed_for_the_whole_system_is_found() {
        let share = tempfile::tempdir().expect("share");
        let share = share.path();
        std::fs::create_dir_all(share.join("home").join("dev")).expect("home");
        std::fs::create_dir_all(share.join("root")).expect("root");
        // No copy in any home folder yet.
        assert!(!distro_homes(share).into_iter().any(|home| {
            distro_cli_paths(&home, "claude")
                .iter()
                .any(|path| cli_at(path, "claude"))
        }));
        for dir in ["usr/bin", "usr/local/bin", "snap/bin"] {
            let share2 = tempfile::tempdir().expect("share");
            let binary = share2.path().join(dir).join("claude");
            std::fs::create_dir_all(binary.parent().expect("parent")).expect("dirs");
            std::fs::write(
                &binary,
                b"#!/bin/sh
",
            )
            .expect("write");
            assert!(
                distro_system_cli_paths(share2.path(), "claude")
                    .iter()
                    .any(|path| cli_at(path, "claude")),
                "{dir} should count as installed"
            );
        }
        // A distro with the agent nowhere is still reported as not having it.
        assert!(
            !distro_system_cli_paths(share, "claude")
                .iter()
                .any(|path| cli_at(path, "claude"))
        );
    }

    #[test]
    fn parses_registry_distros() {
        assert_eq!(parse_lxss_registry(REG), vec!["Ubuntu-22.04", "Debian"]);
        assert!(parse_lxss_registry("").is_empty());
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
}
