//! The apps a person can start from the system's own list (the Start menu, the Applications
//! folders, desktop entries), and starting one.

use crate::Error;
use crate::executables::background_command;

/// An app the person can start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledApp {
    /// The name the system shows for it.
    pub name: String,
    /// What the system starts it by: an app id, a path or a desktop entry.
    pub id: String,
}

/// The apps the system lists for the person, by name.
///
/// # Errors
/// Fails when the system's list cannot be read.
pub fn installed_apps() -> Result<Vec<InstalledApp>, Error> {
    let mut apps = list()?;
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    Ok(apps)
}

/// Starts an app from [`installed_apps`]. Returns once the start was handed to the system; the
/// app's window comes later.
///
/// # Errors
/// Fails when the system cannot start it.
pub fn open_app(app: &InstalledApp) -> Result<(), Error> {
    let status = opener(app).status()?;
    if status.success() || cfg!(target_os = "windows") {
        // Explorer hands the start over and answers with a code of its own either way.
        Ok(())
    } else {
        Err(Error::Io(std::io::Error::other(format!(
            "The system could not start {}.",
            app.name
        ))))
    }
}

/// The Start menu's lines, each `name<TAB>id`.
#[cfg(any(target_os = "windows", test))]
fn parse_start_apps(text: &str) -> Vec<InstalledApp> {
    text.lines()
        .filter_map(|line| {
            let (name, id) = line.trim_end_matches('\r').split_once('\t')?;
            let (name, id) = (name.trim(), id.trim());
            (!name.is_empty() && !id.is_empty()).then(|| InstalledApp {
                name: name.to_owned(),
                id: id.to_owned(),
            })
        })
        .collect()
}

#[cfg(target_os = "windows")]
fn list() -> Result<Vec<InstalledApp>, Error> {
    // The Start menu's own list: Store apps and classic programs alike.
    let out = background_command("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; Get-StartApps | ForEach-Object { $_.Name + \"`t\" + $_.AppID }",
        ])
        .output()?;
    Ok(parse_start_apps(&String::from_utf8_lossy(&out.stdout)))
}

#[cfg(target_os = "windows")]
fn opener(app: &InstalledApp) -> std::process::Command {
    let mut command = background_command("explorer.exe");
    command.arg(format!("shell:AppsFolder\\{}", app.id));
    command
}

#[cfg(target_os = "macos")]
fn list() -> Result<Vec<InstalledApp>, Error> {
    let mut folders: Vec<std::path::PathBuf> = [
        "/Applications",
        "/Applications/Utilities",
        "/System/Applications",
        "/System/Applications/Utilities",
    ]
    .iter()
    .map(std::path::PathBuf::from)
    .collect();
    folders.push(noyce_core::env::home_dir().join("Applications"));
    let mut apps = Vec::new();
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "app")
                && let (Some(name), Some(id)) = (path.file_stem(), path.to_str())
            {
                apps.push(InstalledApp {
                    name: name.to_string_lossy().into_owned(),
                    id: id.to_owned(),
                });
            }
        }
    }
    Ok(apps)
}

#[cfg(target_os = "macos")]
fn opener(app: &InstalledApp) -> std::process::Command {
    let mut command = background_command("open");
    command.arg("-a").arg(&app.id);
    command
}

/// The name a desktop entry shows, or none for one that is hidden or no app.
#[cfg(any(not(any(target_os = "windows", target_os = "macos")), test))]
fn desktop_entry_name(text: &str) -> Option<String> {
    let mut name = None;
    let mut in_main = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
        } else if in_main && let Some((key, value)) = line.split_once('=') {
            match (key.trim(), value.trim()) {
                ("Name", value) if name.is_none() => name = Some(value.to_owned()),
                ("NoDisplay" | "Hidden", "true") => return None,
                ("Type", kind) if kind != "Application" => return None,
                _ => {}
            }
        }
    }
    name.filter(|name| !name.is_empty())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn list() -> Result<Vec<InstalledApp>, Error> {
    let shared = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    let own = noyce_core::env::user_dir("XDG_DATA_HOME")
        .unwrap_or_else(|| noyce_core::env::home_dir().join(".local").join("share"));
    let folders = std::iter::once(own).chain(std::env::split_paths(&shared));
    let mut apps = Vec::new();
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder.join("applications")) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "desktop")
                && let Some(id) = path.file_stem().and_then(|s| s.to_str())
                && let Ok(text) = std::fs::read_to_string(&path)
                && let Some(name) = desktop_entry_name(&text)
            {
                apps.push(InstalledApp {
                    name,
                    id: id.to_owned(),
                });
            }
        }
    }
    Ok(apps)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn opener(app: &InstalledApp) -> std::process::Command {
    let mut command = background_command("gtk-launch");
    command.arg(&app.id);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_menu_lines_become_apps() {
        let apps = parse_start_apps(
            "Calculator\tMicrosoft.WindowsCalculator_8wekyb3d8bbwe!App\r\n\r\nno tab here\r\nAdobe Photoshop 2025\t{6D80}\\Adobe\\Photoshop.exe\r\n\t\r\n",
        );
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "Calculator");
        assert_eq!(apps[1].id, "{6D80}\\Adobe\\Photoshop.exe");
    }

    #[test]
    fn a_desktop_entry_gives_its_name_unless_hidden() {
        let entry = "[Desktop Entry]\nType=Application\nName=Text Editor\nName[de]=Texteditor\nExec=gedit %U\n\n[Desktop Action new]\nName=New Window\n";
        assert_eq!(desktop_entry_name(entry).as_deref(), Some("Text Editor"));
        assert_eq!(
            desktop_entry_name("[Desktop Entry]\nName=X\nNoDisplay=true\n"),
            None
        );
        assert_eq!(
            desktop_entry_name("[Desktop Entry]\nType=Link\nName=X\n"),
            None
        );
        assert_eq!(desktop_entry_name("[Other]\nName=X\n"), None);
    }
}
