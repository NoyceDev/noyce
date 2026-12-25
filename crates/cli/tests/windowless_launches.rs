//! Every program Noyce starts on Windows runs without a console window: a console child of the
//! windowless daemon or desktop app otherwise flashes a terminal on screen (issue #806). Each
//! `Command::new` outside tests must set `CREATE_NO_WINDOW` (directly or through `hide_window`,
//! `background_command` or `background_agent_command`), run only off Windows, or be listed in
//! `ALLOWED` with the reason it needs no flag.
#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

/// How many lines after `Command::new` the builder may set its flag.
const BUILDER_LINES: usize = 30;

const HIDES: &[&str] = &[
    "creation_flags",
    "CREATE_NO_WINDOW",
    "hide_window",
    "background_command",
    "background_agent_command",
];

/// Launches that need no flag, by file and the text of their line.
const ALLOWED: &[(&str, &str, &str)] = &[
    (
        "cli/src/bin/gnomcode.rs",
        "Command::new(&engine)",
        "the old console command name: it shares its caller's console",
    ),
    (
        "cli/src/turn.rs",
        "Command::new(resolved)",
        "`noyce turn` runs the command in its caller's console, where its output belongs",
    ),
    (
        "platform/src/secrets.rs",
        "Command::new(\"secret-tool\")",
        "Linux only",
    ),
    (
        "platform/src/editor.rs",
        "Command::new(\"explorer.exe\")",
        "a windowed program, and open_path sets CREATE_NO_WINDOW on it",
    ),
    (
        "platform/src/editor.rs",
        "Command::new(\"wslpath\")",
        "runs only when Noyce itself runs inside WSL, on Linux",
    ),
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn programs_noyce_starts_never_open_a_console_window() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates folder")
        .to_path_buf();
    let mut files = Vec::new();
    for member in fs::read_dir(&crates).expect("crates").flatten() {
        let src = member.path().join("src");
        if src.is_dir() {
            rust_files(&src, &mut files);
        }
    }
    let mut missing = Vec::new();
    for file in files {
        let name = file
            .strip_prefix(&crates)
            .expect("inside crates")
            .to_string_lossy()
            .replace('\\', "/");
        // Test-only files: `tests.rs`, `*_tests.rs`, and modules declared only under cfg(test).
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if stem == "tests" || stem.ends_with("_tests") || stem == "e2e" {
            continue;
        }
        let text = fs::read_to_string(&file).expect("read source");
        let lines: Vec<&str> = text.lines().collect();
        let shipped = lines
            .iter()
            .position(|line| line.trim() == "#[cfg(test)]" && !line.starts_with(' '))
            .unwrap_or(lines.len());
        for (index, line) in lines[..shipped].iter().enumerate() {
            if !line.contains("Command::new(") || line.trim_start().starts_with("//") {
                continue;
            }
            let after = lines[index..lines.len().min(index + BUILDER_LINES)].join("\n");
            let before = lines[index.saturating_sub(25)..index].join("\n");
            let off_windows = [
                "cfg(not(windows))",
                "cfg(not(target_os = \"windows\"))",
                "cfg(unix)",
                "cfg(all(unix",
                "target_os = \"macos\")]",
                "target_os = \"linux\")]",
            ]
            .iter()
            .any(|gate| before.contains(gate));
            let allowed = ALLOWED
                .iter()
                .any(|(path, call, _)| name == *path && line.contains(call));
            if !(HIDES.iter().any(|hide| after.contains(hide)) || off_windows || allowed) {
                missing.push(format!("{name}:{}: {}", index + 1, line.trim()));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "these launches can flash a console window on Windows; set CREATE_NO_WINDOW or use \
         noyce_platform::executables::background_command:\n{}",
        missing.join("\n")
    );
}
