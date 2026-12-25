//! The programs that read video and speech, which people install themselves: `ffmpeg` and
//! `ffprobe`, and whisper.cpp with a speech model. Noyce ships and downloads none of them.

use crate::executables::{current_os, locate_program};
use noyce_core::agent_cli::TargetOs;
use noyce_core::env::{user_dir, user_path};
use std::path::{Path, PathBuf};

/// The speech model a person is told to get: small, quick and for many languages.
const MODEL: &str = "ggml-base.bin";
/// Larger models take longer than the video on most computers; they are used only when named.
const LARGEST: u64 = 600 * 1024 * 1024;

/// `ffmpeg` or `ffprobe`.
#[must_use]
pub fn ffmpeg(name: &str) -> Option<PathBuf> {
    let more = match current_os() {
        TargetOs::Windows => vec![
            PathBuf::from(r"C:\ffmpeg\bin"),
            PathBuf::from(r"C:\ProgramData\chocolatey\bin"),
        ],
        TargetOs::MacOs => vec![PathBuf::from("/opt/local/bin")],
        TargetOs::Linux => vec![PathBuf::from("/snap/bin")],
    };
    locate_program(name, more)
}

/// The command that installs `ffmpeg` and `ffprobe` on this computer.
#[must_use]
pub fn ffmpeg_install() -> String {
    let command = match current_os() {
        TargetOs::Windows => "winget install Gyan.FFmpeg",
        TargetOs::MacOs => "brew install ffmpeg",
        TargetOs::Linux => [
            ("apt-get", "sudo apt install ffmpeg"),
            ("dnf", "sudo dnf install ffmpeg-free"),
            ("pacman", "sudo pacman -S ffmpeg"),
            ("zypper", "sudo zypper install ffmpeg"),
            ("apk", "sudo apk add ffmpeg"),
        ]
        .into_iter()
        .find(|(tool, _)| crate::executables::on_path(tool))
        .map_or("sudo apt install ffmpeg", |(_, command)| command),
    };
    command.to_owned()
}

/// Folders whisper.cpp is in when somebody unpacked or built it in their home folder.
fn whisper_folders() -> Vec<PathBuf> {
    let home = crate::user_home_dir().join("whisper.cpp");
    vec![
        home.join("build").join("bin"),
        home.join("build").join("bin").join("Release"),
        home.join("Release"),
        home.clone(),
    ]
}

/// The command line program of whisper.cpp.
#[must_use]
pub fn whisper() -> Option<PathBuf> {
    locate_program("whisper-cli", whisper_folders())
}

/// The command that installs whisper.cpp on this computer.
#[must_use]
pub fn whisper_install() -> String {
    match current_os() {
        TargetOs::Windows => "scoop install whisper-cpp",
        TargetOs::MacOs | TargetOs::Linux => "brew install whisper.cpp",
    }
    .to_owned()
}

/// Where a person is told to put the speech model.
fn model_folder() -> PathBuf {
    crate::noyce_home().join("models")
}

/// The commands that put a speech model where Noyce looks.
#[must_use]
pub fn model_install() -> Vec<String> {
    let folder = model_folder();
    let from = format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{MODEL}");
    let to = folder.join(MODEL);
    let curl = format!("-L --create-dirs -o \"{}\" {from}", to.display());
    vec![match current_os() {
        // In PowerShell `curl` alone may be another command.
        TargetOs::Windows => format!("curl.exe {curl}"),
        TargetOs::MacOs | TargetOs::Linux => format!("curl {curl}"),
    }]
}

/// The speech model that is used: the file named by `NOYCE_WHISPER_MODEL`, else the largest one
/// that is quick enough in the usual folders. A file that is named but not there is an error.
///
/// # Errors
/// Returns the path that was named.
pub fn whisper_model() -> Result<Option<PathBuf>, PathBuf> {
    if let Some(named) = noyce_core::env::var_os("WHISPER_MODEL").filter(|it| !it.is_empty()) {
        let named = PathBuf::from(named);
        return if named.is_file() {
            Ok(Some(named))
        } else {
            Err(named)
        };
    }
    let home = crate::user_home_dir();
    let mut folders = vec![
        model_folder(),
        home.join(".cache").join("whisper.cpp"),
        home.join("whisper.cpp").join("models"),
    ];
    if let Some(cache) = user_dir("XDG_CACHE_HOME") {
        folders.push(cache.join("whisper.cpp"));
    }
    if let Some(local) = user_dir("LOCALAPPDATA") {
        folders.push(local.join("whisper.cpp").join("models"));
    }
    // Beside the program, as in a folder that was unpacked or built.
    if let Some(folder) = whisper().and_then(|it| it.parent().map(Path::to_path_buf)) {
        folders.push(folder.join("models"));
        folders.extend(folder.parent().map(|it| it.join("models")));
    }
    let folders = folders.into_iter().filter_map(user_path);
    Ok(folders
        .filter_map(|it| std::fs::read_dir(it).ok())
        .find_map(|entries| best_model(entries.flatten().map(|it| it.path()))))
}

fn best_model(files: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    let models = files.filter_map(|path| {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        // whisper.cpp's other models, such as the one that only finds where there is speech.
        let other = ["silero", "vad", "parakeet"]
            .iter()
            .any(|it| name.contains(it));
        let size = path
            .metadata()
            .ok()
            .filter(std::fs::Metadata::is_file)?
            .len();
        (name.starts_with("ggml-") && name.ends_with(".bin") && !other && size > 0)
            .then_some((size, path))
    });
    // The largest that is quick enough, else the smallest there is.
    models
        .max_by_key(|(size, _)| {
            if *size <= LARGEST {
                (1, *size)
            } else {
                (0, u64::MAX - size)
            }
        })
        .map(|(_, path)| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_largest_quick_model_is_used_and_other_files_are_not() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, size: u64| {
            let path = folder.path().join(name);
            std::fs::File::create(&path).unwrap().set_len(size).unwrap();
            path
        };
        let all = || {
            std::fs::read_dir(folder.path())
                .unwrap()
                .flatten()
                .map(|it| it.path())
        };
        assert_eq!(best_model(all()), None);
        file("ggml-silero-v6.bin", 900);
        file("notes.bin", 900);
        file("ggml-empty.bin", 0);
        assert_eq!(best_model(all()), None);
        let large = file("ggml-large-v3.bin", LARGEST + 1);
        assert_eq!(best_model(all()), Some(large));
        file("ggml-tiny.bin", 70);
        let base = file("ggml-base.bin", 140);
        assert_eq!(best_model(all()), Some(base));
    }

    #[test]
    fn every_system_is_told_a_command() {
        assert!(ffmpeg_install().contains("install") || ffmpeg_install().contains("-S"));
        assert!(whisper_install().contains("whisper"));
        assert!(model_install()[0].contains("ggml-base.bin"));
    }
}
