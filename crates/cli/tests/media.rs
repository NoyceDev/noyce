//! `noyce media` with the real `ffmpeg` and a small stand-in for whisper.cpp that speaks its
//! command line. The tests that need `ffmpeg` are ignored where it may be missing; CI runs them
//! on Linux with `--include-ignored`.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;
use std::process::Output;

fn media(home: &Path, args: &[&str]) -> Output {
    common::noyce(home)
        .env_remove("NOYCE_WHISPER_MODEL")
        .arg("media")
        .args(args)
        .output()
        .unwrap()
}

/// Two seconds of a tone.
#[cfg(unix)]
fn tone(folder: &Path) -> std::path::PathBuf {
    let path = folder.join("tone.wav");
    let done = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-f", "lavfi", "-i"])
        .arg("sine=440:d=2")
        .arg(&path)
        .status();
    assert!(done.unwrap().success());
    path
}

#[cfg(unix)]
fn read(home: &Path, file: &Path) -> String {
    let out = home.join("out");
    let done = media(
        home,
        &[
            "read",
            file.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
    );
    assert!(done.status.success(), "{done:?}");
    std::fs::read_to_string(String::from_utf8(done.stdout).unwrap().trim()).unwrap()
}

#[test]
fn a_missing_file_or_program_is_said_with_what_to_do() {
    let home = tempfile::tempdir().unwrap();
    let done = media(home.path(), &["frame", "nothing.mp4", "0:01"]);
    assert!(!done.status.success());
    let said = String::from_utf8(done.stderr).unwrap();
    assert!(said.contains("There is no file nothing.mp4"), "{said}");

    let file = home.path().join("clip.mp4");
    std::fs::write(&file, "x").unwrap();
    // Where Homebrew or winget put ffmpeg it is found without PATH; then the file is refused.
    let done = common::noyce(home.path())
        .env("PATH", home.path())
        .args(["media", "frame", file.to_str().unwrap(), "0:01"])
        .output()
        .unwrap();
    assert!(!done.status.success());
    let said = String::from_utf8(done.stderr).unwrap();
    assert!(
        said.contains("ffmpeg is not installed") || said.contains("damaged"),
        "{said}"
    );
    if cfg!(target_os = "linux") && said.contains("not installed") {
        assert!(said.contains("sudo "), "{said}");
    }
}

#[cfg(unix)]
#[test]
#[ignore = "needs ffmpeg"]
fn speech_is_written_down_by_whisper_when_program_and_model_are_there() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let file = tone(home);

    let none = read(home, &file);
    assert!(none.contains("whisper.cpp"), "{none}");
    assert!(none.contains("brew install whisper.cpp"), "{none}");
    assert!(none.contains("ggml-base.bin"), "{none}");

    let bin = home.join("whisper.cpp").join("build").join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let whisper = bin.join("whisper-cli");
    let fake = r#"#!/bin/sh
while [ $# -gt 0 ]; do
  case "$1" in -m) model=$2; shift;; -f) wav=$2; shift;; -of) out=$2; shift;; -l) lang=$2; shift;; esac
  shift
done
[ -s "$wav" ] || exit 3
echo "whisper_print_progress_callback: progress =  50%" >&2
case "$model" in *broken*) exit 1;; esac
printf 'WEBVTT\n\n00:00:00.000 --> 00:00:01.000\n [Music]\n\n00:00:01.000 --> 00:00:02.000\n Press the %s button.\n' "$lang" > "$out.vtt"
"#;
    std::fs::write(&whisper, fake).unwrap();
    std::fs::set_permissions(&whisper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program_only = read(home, &file);
    assert!(program_only.contains("no speech model"), "{program_only}");

    let models = home.join(".noyce").join("models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("ggml-tiny.en.bin"), "x").unwrap();
    let text = read(home, &file);
    assert!(text.contains("Press the en button."), "{text}");
    assert!(!text.contains("[Music]"), "{text}");
    assert!(
        text.contains("tiny.en") && text.contains("mistakes"),
        "{text}"
    );

    std::fs::remove_file(models.join("ggml-tiny.en.bin")).unwrap();
    std::fs::write(models.join("ggml-broken.bin"), "x").unwrap();
    let text = read(home, &file);
    assert!(text.contains("could not write down what is said"), "{text}");

    // Subtitles beside it come first.
    let subtitles = "WEBVTT\n\n00:00.000 --> 00:01.000\nWritten by hand\n";
    std::fs::write(home.join("tone.vtt"), subtitles).unwrap();
    let text = read(home, &file);
    assert!(text.contains("Written by hand"), "{text}");
    assert!(!text.contains("could not write down"), "{text}");
}
