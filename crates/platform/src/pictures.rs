//! Pictures only the computer's own tools can open: HEIC, HEIF and AVIF. macOS uses `sips` and
//! Windows its imaging components, which are part of the system; Linux needs a tool that the
//! person installed. Nothing goes through a shell and nothing connects to a network.

use crate::executables::background_command;
use std::path::Path;
use std::process::{Command, Stdio};

/// Programs for Linux, and for macOS and Windows where the system's own cannot, best first.
const TOOLS: [&str; 5] = ["heif-dec", "heif-convert", "avifdec", "magick", "convert"];

/// Said when nothing on this computer opens the picture.
pub const HOW_TO_OPEN: &str = if cfg!(target_os = "windows") {
    "Install \"HEIF Image Extensions\" and \"HEVC Video Extensions\" (for AVIF, \"AV1 Video Extension\") from the Microsoft Store, or save the picture as JPEG or PNG and use that."
} else if cfg!(target_os = "macos") {
    "Open it in Preview, export it as JPEG or PNG, and use that."
} else {
    "Install libheif's tools (Debian and Ubuntu: sudo apt install libheif-examples; Fedora: sudo dnf install libheif-tools), or save the picture as JPEG or PNG and use that."
};

/// Runs a helper to its end. The process that reads files is stopped as a whole when it takes
/// too long, so this one waits.
fn run(command: &mut Command) -> bool {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|it| it.success())
}

#[cfg(target_os = "windows")]
fn system(picture: &Path, png: &Path) -> bool {
    const SCRIPT: &str = include_str!("pictures.ps1");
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
    command.env("NOYCE_PICTURE", picture);
    run(command.env("NOYCE_PICTURE_PNG", png))
}

#[cfg(target_os = "macos")]
fn system(picture: &Path, png: &Path) -> bool {
    let mut command = background_command("/usr/bin/sips");
    command.args(["-s", "format", "png"]).arg(picture);
    run(command.arg("--out").arg(png))
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn system(_picture: &Path, _png: &Path) -> bool {
    false
}

/// Writes the picture at `picture` as a PNG to `png`; false when nothing here can. Both are full
/// paths in a folder of the caller's own, which is why no tool takes them for an option.
#[must_use]
pub fn to_png(picture: &Path, png: &Path) -> bool {
    let made = || std::fs::metadata(png).is_ok_and(|it| it.len() > 0);
    if system(picture, png) && made() {
        return true;
    }
    TOOLS.iter().any(|name| {
        // Windows has a convert.exe of its own, for file systems.
        if cfg!(windows) && *name == "convert" {
            return false;
        }
        let Some(tool) = crate::executables::resolve_terminal_executable(name) else {
            return false;
        };
        let mut command = background_command(tool);
        run(command.arg(picture).arg(png)) && made()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_no_tool_can_open_is_no_picture() {
        let folder = tempfile::tempdir().unwrap();
        let picture = folder.path().join("a.heic");
        std::fs::write(&picture, "not a picture").unwrap();
        assert!(!to_png(&picture, &folder.path().join("a.png")));
        assert!(!to_png(
            &folder.path().join("gone.heic"),
            &folder.path().join("b.png")
        ));
    }

    /// macOS opens these itself, so this runs everywhere the tests do on a Mac.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_makes_a_png_of_a_phone_picture() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["photo.heic", "photo.avif"] {
            let picture = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/files")
                .join(name);
            let png = folder.path().join(name).with_extension("png");
            assert!(system(&picture, &png), "{name}");
            assert!(std::fs::read(&png).unwrap().starts_with(b"\x89PNG"));
        }
    }
}
