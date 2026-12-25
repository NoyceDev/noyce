//! Agents that speak the Agent Client Protocol (ACP): which command lines do, and what is known
//! about the ones that say so in their own documentation. Pure: no I/O.
//!
//! Noyce never starts a program just to find out. Many command-line agents take whatever arrives
//! on standard input as a prompt, so a trial would cost the person money. The command says it
//! instead, and the agent's answer to `initialize` confirms it.

/// An agent whose own documentation says how to start it as an ACP server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownAcp {
    /// Program name.
    pub program: &'static str,
    /// Arguments that start its ACP server on standard input and output.
    pub args: &'static [&'static str],
    /// Display name.
    pub name: &'static str,
}

/// ACP agents offered by name. Each start command is the one in the agent's own documentation
/// (read 2026-12-25); an agent whose documentation does not say it is not listed.
pub const KNOWN: [KnownAcp; 6] = [
    KnownAcp {
        program: "copilot",
        args: &["--acp", "--stdio"],
        name: "GitHub Copilot",
    },
    KnownAcp {
        program: "kiro-cli",
        args: &["acp"],
        name: "Kiro",
    },
    KnownAcp {
        program: "kimi",
        args: &["acp"],
        name: "Kimi Code",
    },
    KnownAcp {
        program: "qwen",
        args: &["--acp"],
        name: "Qwen Code",
    },
    KnownAcp {
        program: "auggie",
        args: &["--acp"],
        name: "Auggie",
    },
    KnownAcp {
        program: "grok",
        args: &["agent", "stdio"],
        name: "Grok Build",
    },
];

/// The known ACP agent started by `program`.
#[must_use]
pub fn known(program: &str) -> Option<&'static KnownAcp> {
    KNOWN.iter().find(|agent| agent.program == program)
}

/// The program's name without its folder and Windows extension.
fn program_name(program: &str) -> &str {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    [".exe", ".cmd", ".bat", ".ps1"]
        .iter()
        .find_map(|end| {
            let at = name.len().checked_sub(end.len())?;
            (name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(end)).then(|| &name[..at])
        })
        .unwrap_or(name)
}

/// Whether this command line starts an ACP server: `acp` stands as a word of its own in the
/// program's name or in an argument (`x acp`, `x --acp`, `x-acp`), or it is the documented
/// command of a [`KNOWN`] agent.
#[must_use]
pub fn speaks(program: &str, args: &[String]) -> bool {
    // `npx @scope/name-acp@1.2.3`: the package's own name.
    fn package(arg: &str) -> &str {
        let name = arg.strip_prefix('@').and_then(|it| it.split_once('/'));
        name.map_or(arg, |(_, name)| name.split('@').next().unwrap_or(name))
    }
    let word = |text: &str| {
        text.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|part| part.eq_ignore_ascii_case("acp"))
    };
    let name = program_name(program);
    word(name)
        // A path or a value that only contains the word is not the option.
        || args.iter().map(|arg| package(arg)).any(|arg| !arg.contains(['/', '\\', '=', ' ', '.']) && word(arg))
        || known(name).is_some_and(|agent| args.iter().map(String::as_str).eq(agent.args.iter().copied()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acp(line: &str) -> bool {
        let mut words = line.split(' ').map(str::to_owned);
        let program = words.next().expect("program");
        speaks(&program, &words.collect::<Vec<_>>())
    }

    #[test]
    fn a_command_says_that_it_speaks_acp() {
        for line in [
            "copilot --acp --stdio",
            "gemini --acp",
            "gemini --experimental-acp",
            "cline --acp",
            "kimi acp",
            "/opt/tools/claude-code-acp",
            r"C:\Tools\vibe-acp.EXE",
            "npx -y @zed-industries/codex-acp",
            "npx @zed-industries/codex-acp@1.2.3",
            "grok agent stdio",
            "/usr/bin/grok agent stdio",
        ] {
            assert!(acp(line), "{line}");
        }
        for line in [
            "aider",
            "goose session",
            "gemini",
            "copilot",
            "grok",
            "tool --file /work/acp/readme",
            "tool --title=acp",
            "backpack --acpi",
            "macpilot",
            "npx @acp/other",
        ] {
            assert!(!acp(line), "{line}");
        }
    }

    #[test]
    fn every_known_agent_is_found_by_its_own_command() {
        for agent in KNOWN {
            let args: Vec<String> = agent.args.iter().map(|arg| (*arg).to_owned()).collect();
            assert!(speaks(agent.program, &args), "{}", agent.name);
            assert_eq!(known(agent.program).map(|it| it.name), Some(agent.name));
        }
        assert_eq!(known("cursor-agent"), None);
    }
}
