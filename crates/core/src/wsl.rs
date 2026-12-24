//! Pure WSL path helpers (ADR 0060): distro tags and Linux-to-UNC folder mapping.

fn parts(path: &str) -> impl Iterator<Item = &str> {
    path.split(['\\', '/'])
        .filter(|s| !s.is_empty() && *s != "?" && !s.eq_ignore_ascii_case("UNC"))
}

/// Returns the distro named by a `\\wsl.localhost\<distro>\...` or `\\wsl$\<distro>\...`
/// path (either separator, with or without a `\\?\UNC\` prefix).
#[must_use]
pub fn distro_of(path: &str) -> Option<&str> {
    if !(path.starts_with("\\\\") || path.starts_with("//")) {
        return None;
    }
    let mut it = parts(path);
    let host = it.next()?;
    if !(host.eq_ignore_ascii_case("wsl.localhost") || host.eq_ignore_ascii_case("wsl$")) {
        return None;
    }
    it.next()
}

/// Quota origin for a workspace path: `wsl:<distro>` inside a distro share, else empty (host).
#[must_use]
pub fn origin_of(path: &str) -> String {
    distro_of(path).map_or_else(String::new, |distro| format!("wsl:{distro}"))
}

/// A quota origin read from a file or argument: `wsl:<distro>` with a plain distro name.
/// Anything else (including path tricks) is rejected, and the caller treats it as the host.
#[must_use]
pub fn valid_origin(origin: &str) -> bool {
    origin.strip_prefix("wsl:").is_some_and(|distro| {
        !distro.is_empty()
            && distro.len() <= 64
            && !distro.contains("..")
            && distro
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    })
}

/// Display tag for a WSL source, e.g. `WSL: Ubuntu`.
#[must_use]
pub fn distro_label(distro: &str) -> String {
    format!("WSL: {distro}")
}

/// Maps an absolute Linux folder seen inside `distro` to its Windows UNC spelling.
/// Returns `None` for anything that is not an absolute Linux path.
#[must_use]
pub fn linux_to_unc(distro: &str, linux: &str) -> Option<String> {
    if !linux.starts_with('/') || linux.starts_with("//") || distro.is_empty() {
        return None;
    }
    let rest = linux.trim_end_matches('/').replace('/', "\\");
    Some(format!("\\\\wsl.localhost\\{distro}{rest}"))
}

/// Maps a `\\wsl.localhost\<distro>\...` folder back to `(distro, linux path)`.
#[must_use]
pub fn unc_to_linux(path: &str) -> Option<(String, String)> {
    let distro = distro_of(path)?.to_owned();
    let mut out = String::new();
    for part in parts(path).skip(2) {
        out.push('/');
        out.push_str(part);
    }
    if out.is_empty() {
        out.push('/');
    }
    Some((distro, out))
}

/// A folder an agent named, as the computer Noyce runs on spells it. An agent in a distro names
/// Linux folders, which Windows can open only through that distro (or, for `/mnt/c`, on its own
/// drive). `workspace` is the folder of the agent's chat; outside a distro nothing changes.
#[must_use]
pub fn folder_named_in(workspace: &str, folder: &str) -> String {
    let Some(distro) = distro_of(workspace) else {
        return folder.to_owned();
    };
    let mut drive = folder.strip_prefix("/mnt/").unwrap_or("").splitn(2, '/');
    if let Some(letter) = drive
        .next()
        .filter(|it| it.len() == 1 && it.chars().all(|c| c.is_ascii_alphabetic()))
    {
        let rest = drive.next().unwrap_or("").replace('/', "\\");
        return format!("{}:\\{rest}", letter.to_ascii_uppercase());
    }
    linux_to_unc(distro, folder).unwrap_or_else(|| folder.to_owned())
}

/// Where a worker may run: the Windows host (an empty origin) or one WSL distro (`wsl:<distro>`).
/// Workers run in whichever environment holds the agent the person picked, and a repository is
/// not always reachable from there, so the two are checked against each other before a run.
///
/// Returns how the folder is spelled inside that environment, or why it cannot be worked in.
///
/// # Errors
/// Returns a message for the person when the folder cannot be reached from `origin`.
pub fn workspace_in_origin(path: &str, origin: &str) -> Result<String, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("This worker has no folder to work in.".to_owned());
    }
    let in_distro = distro_of(trimmed);
    let Some(target) = origin.strip_prefix("wsl:") else {
        // The host this copy of Noyce runs on. A Windows host reaches its own drives and a
        // distro's files over the WSL share, but never a bare Linux path: that names a folder
        // only the distro itself can see. On a macOS or Linux host the very same path is just
        // a local folder, so the rule is about the host, not about the shape of the path.
        if cfg!(windows) && trimmed.starts_with('/') {
            return Err(format!(
                "{trimmed} is a Linux folder, and this agent runs on Windows. Pick the agent in the WSL distro that holds the folder, or choose a folder on a Windows drive."
            ));
        }
        return Ok(trimmed.to_owned());
    };
    if let Some(distro) = in_distro {
        // One distro cannot read another's files; they are separate filesystems.
        if !distro.eq_ignore_ascii_case(target) {
            return Err(format!(
                "That folder is in WSL: {distro}, and this agent runs in WSL: {target}. Pick the agent in {distro}, or choose a folder that {target} can see."
            ));
        }
        return unc_to_linux(trimmed)
            .map(|(_, linux)| linux)
            .ok_or_else(|| format!("Noyce could not read a Linux path out of {trimmed}."));
    }
    if trimmed.starts_with('/') {
        return Ok(trimmed.to_owned());
    }
    // A Windows drive, reached inside the distro through /mnt.
    drive_to_mnt(trimmed)
        .ok_or_else(|| format!("Noyce could not work out how WSL: {target} would reach {trimmed}."))
}

/// `C:\work\app` as a distro sees it: `/mnt/c/work/app`. `None` unless the path starts with a
/// drive letter.
#[must_use]
pub fn drive_to_mnt(path: &str) -> Option<String> {
    let mut chars = path.chars();
    let drive = chars.next().filter(char::is_ascii_alphabetic)?;
    if chars.next() != Some(':') {
        return None;
    }
    let rest = chars.as_str().replace('\\', "/");
    let rest = rest.strip_suffix('/').unwrap_or(&rest);
    Some(format!("/mnt/{}{rest}", drive.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distro_from_unc_spellings() {
        assert_eq!(distro_of(r"\\wsl.localhost\Ubuntu\home\a"), Some("Ubuntu"));
        assert_eq!(distro_of("//wsl$/Debian/x"), Some("Debian"));
        assert_eq!(
            distro_of(r"\\?\UNC\wsl.localhost\Ubuntu-22.04\h"),
            Some("Ubuntu-22.04")
        );
        assert_eq!(origin_of(r"\\wsl.localhost\Ubuntu\home\a"), "wsl:Ubuntu");
        assert_eq!(origin_of(r"C:\Users\a"), "");
        assert_eq!(distro_of(r"C:\Users\a"), None);
        assert_eq!(distro_of(r"\\server\share"), None);
        assert_eq!(distro_of("/home/wsl.localhost/x"), None);
        assert_eq!(distro_label("Ubuntu"), "WSL: Ubuntu");
    }

    #[test]
    fn linux_and_unc_round_trip() {
        let unc = linux_to_unc("Ubuntu", "/home/a/proj/").expect("abs");
        assert_eq!(unc, r"\\wsl.localhost\Ubuntu\home\a\proj");
        assert_eq!(
            unc_to_linux(&unc),
            Some(("Ubuntu".into(), "/home/a/proj".into()))
        );
        assert_eq!(
            unc_to_linux(r"\\wsl$\Ubuntu"),
            Some(("Ubuntu".into(), "/".into()))
        );
        assert_eq!(linux_to_unc("Ubuntu", "relative"), None);
        assert_eq!(linux_to_unc("Ubuntu", r"C:\x"), None);
    }

    #[test]
    fn a_folder_an_agent_in_a_distro_names_is_found_from_windows() {
        let chat = r"\\wsl.localhost\Ubuntu\home\a\proj";
        assert_eq!(
            folder_named_in(chat, "/home/a/shop"),
            r"\\wsl.localhost\Ubuntu\home\a\shop"
        );
        assert_eq!(folder_named_in(chat, "/mnt/c/work/shop"), r"C:\work\shop");
        assert_eq!(folder_named_in(chat, r"C:\work"), r"C:\work");
        assert_eq!(folder_named_in(chat, chat), chat);
        assert_eq!(
            folder_named_in("/home/a/proj", "/home/a/shop"),
            "/home/a/shop"
        );
        assert_eq!(folder_named_in(r"C:\work", "/home/a"), "/home/a");
    }

    #[test]
    fn a_worker_folder_is_checked_against_the_environment_its_agent_runs_in() {
        // The Windows host.
        assert_eq!(
            workspace_in_origin(r"C:\work\app", ""),
            Ok(r"C:\work\app".to_owned())
        );
        assert_eq!(
            workspace_in_origin(r"\\wsl.localhost\Ubuntu\home\a", ""),
            Ok(r"\\wsl.localhost\Ubuntu\home\a".to_owned())
        );
        // A bare Linux path is out of reach from a Windows host, and is an ordinary local
        // folder on a macOS or Linux one. The host decides, not the shape of the path.
        if cfg!(windows) {
            assert!(workspace_in_origin("/home/a/proj", "").is_err());
        } else {
            assert_eq!(
                workspace_in_origin("/home/a/proj", ""),
                Ok("/home/a/proj".to_owned())
            );
        }

        // Inside a distro: its own share becomes a Linux path, a Windows drive becomes /mnt.
        assert_eq!(
            workspace_in_origin(r"\\wsl.localhost\Ubuntu\home\a", "wsl:Ubuntu"),
            Ok("/home/a".to_owned())
        );
        assert_eq!(
            workspace_in_origin(r"C:\work\app", "wsl:Ubuntu"),
            Ok("/mnt/c/work/app".to_owned())
        );
        assert_eq!(
            workspace_in_origin("/home/a/proj", "wsl:Ubuntu"),
            Ok("/home/a/proj".to_owned())
        );

        // Another distro's files are not reachable, and the message says which to pick.
        let other = workspace_in_origin(r"\\wsl.localhost\Debian\home\a", "wsl:Ubuntu")
            .expect_err("a distro cannot read another distro");
        assert!(
            other.contains("Debian") && other.contains("Ubuntu"),
            "{other}"
        );

        // Case differences in a distro name are still the same distro.
        assert!(workspace_in_origin(r"\\wsl$\ubuntu\srv", "wsl:Ubuntu").is_ok());
        assert!(workspace_in_origin("   ", "").is_err());
    }

    #[test]
    fn windows_drives_map_onto_the_distro_mount_point() {
        assert_eq!(drive_to_mnt(r"D:\a\b"), Some("/mnt/d/a/b".to_owned()));
        assert_eq!(drive_to_mnt(r"C:\"), Some("/mnt/c".to_owned()));
        assert_eq!(drive_to_mnt("relative"), None);
        assert_eq!(drive_to_mnt("/already/linux"), None);
    }
}
