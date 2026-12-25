//! Reads the words in pictures with what this computer has for it: Windows and macOS bring text
//! recognition, Linux needs `tesseract`, which the others can use too. All of it works without a
//! network, and nothing goes through a shell.

use crate::executables::{background_command, resolve_terminal_executable};
use std::path::Path;
use std::process::{Command, Stdio};

/// Longest side of a picture that every version of Windows takes.
pub const SIDE: u32 = 2_600;

/// Said when this computer cannot read words in pictures.
pub const HOW_TO_READ: &str = if cfg!(target_os = "windows") {
    "In Windows Settings > Time & language > Language & region, add your language with optical character recognition, or install Tesseract."
} else if cfg!(target_os = "macos") {
    "Update macOS to 10.15 or newer, or install Tesseract (brew install tesseract)."
} else {
    "Install Tesseract (Debian and Ubuntu: sudo apt install tesseract-ocr; Fedora: sudo dnf install tesseract)."
};

/// Most languages Tesseract looks for at once: every one makes it slower.
const LANGUAGES: usize = 4;

fn said(command: &mut Command) -> Option<String> {
    let out = command.stdin(Stdio::null()).stderr(Stdio::null()).output();
    let out = out.ok().filter(|it| it.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The words of each picture, which a form feed ends.
#[cfg(any(windows, target_os = "macos", test))]
fn pages(said: &str, count: usize) -> Option<Vec<String>> {
    let mut pages: Vec<_> = said.split('\u{c}').map(|it| it.trim().to_owned()).collect();
    pages.pop();
    (pages.len() == count).then_some(pages)
}

#[cfg(windows)]
fn system(pictures: &[&Path]) -> Option<Vec<String>> {
    const SCRIPT: &str = include_str!("ocr.ps1");
    let script: Vec<u8> = SCRIPT.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let script = noyce_core::file_preview::encode_base64(&script);
    let mut command = background_command("powershell.exe");
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
    ]);
    command.args(["-EncodedCommand", &script]);
    // No path on Windows has this character.
    let all: Vec<_> = pictures.iter().map(|it| it.to_string_lossy()).collect();
    command.env("NOYCE_PICTURES", all.join("|"));
    pages(&said(&mut command)?, pictures.len())
}

#[cfg(target_os = "macos")]
fn system(pictures: &[&Path]) -> Option<Vec<String>> {
    let mut command = background_command("/usr/bin/osascript");
    command.args(["-l", "JavaScript", "-e", include_str!("ocr.js")]);
    pages(&said(command.args(pictures))?, pictures.len())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system(_pictures: &[&Path]) -> Option<Vec<String>> {
    None
}

/// English first, then the others that are installed.
fn languages(list: &str) -> String {
    // The first line says where they are, and `osd` and `equ` are not languages.
    let list = list.lines().skip(1).map(str::trim);
    let mut list: Vec<_> = list
        .filter(|it| !it.is_empty() && *it != "osd" && *it != "equ")
        .collect();
    list.sort_by_key(|it| *it != "eng");
    list.truncate(LANGUAGES);
    list.join("+")
}

/// The words in each of these pictures, PNG files with full paths; `None` when this computer has
/// nothing that reads them.
#[must_use]
pub fn words(pictures: &[&Path]) -> Option<Vec<String>> {
    if let Some(read) = system(pictures) {
        return Some(read);
    }
    let tool = resolve_terminal_executable("tesseract")?;
    let known = languages(&said(background_command(&tool).arg("--list-langs"))?);
    if known.is_empty() {
        return None;
    }
    let read = pictures.iter().map(|picture| {
        let mut command = background_command(&tool);
        command.arg(picture).args(["stdout", "-l", &known]);
        said(&mut command).unwrap_or_default().trim().to_owned()
    });
    Some(read.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_comes_first_and_only_languages_count() {
        let list =
            "List of available languages in \"/usr/share\" (5):\ndeu\neng\nosd\nfra\nita\nspa\n";
        assert_eq!(languages(list), "eng+deu+fra+ita");
        assert_eq!(languages("List of available languages (1):\nosd\n"), "");
    }

    /// macOS brings Vision, so this runs everywhere the tests do on a Mac.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_reads_the_words_in_a_picture() {
        let picture = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/files/sign.png"
        ));
        let read = system(&[picture, picture]).unwrap();
        assert_eq!(read.len(), 2);
        assert!(read.iter().all(|it| it == "Closed on Monday"), "{read:?}");
    }

    #[test]
    fn every_picture_has_its_words_or_none_do() {
        let read = pages("one\ntwo\n\u{c}\u{c}", 2).unwrap();
        assert_eq!(read, ["one\ntwo", ""]);
        assert_eq!(pages("one\n", 1), None);
    }
}
