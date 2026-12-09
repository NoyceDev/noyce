//! Claude Code keeps each chat under `projects/<encoded start folder>/`, and `claude --resume`
//! finds a chat only when started in that folder. The folder a log reports changes when the agent
//! runs `cd`, so Noyce maps it back to the folder the chat started in.

/// Claude Code's project directory name for `folder`: every character other than an ASCII letter
/// or digit becomes `-`. A WSL share folder is encoded as the Linux path Claude saw.
#[must_use]
pub fn claude_folder_key(folder: &str) -> String {
    let linux = crate::wsl::unc_to_linux(folder).map(|(_, linux)| linux);
    linux
        .as_deref()
        .unwrap_or(folder)
        .trim_end_matches(['/', '\\'])
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// The folder a Claude chat stored under `projects/<encoded>/` started in: `folder` itself or the
/// nearest parent whose encoding is `encoded`. `None` when the agent moved somewhere unrelated.
#[must_use]
pub fn claude_start_folder<'a>(folder: &'a str, encoded: &str) -> Option<&'a str> {
    let mut candidate = folder.trim_end_matches(['/', '\\']);
    loop {
        if claude_folder_key(candidate).eq_ignore_ascii_case(encoded) {
            return Some(candidate);
        }
        candidate = &candidate[..candidate.rfind(['/', '\\'])?];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_a_reported_folder_back_to_where_the_chat_started() {
        let fytt = r"\\wsl.localhost\Ubuntu-22.04\home\wahaj\FYTT";
        assert_eq!(claude_folder_key(fytt), "-home-wahaj-FYTT");
        assert_eq!(
            claude_start_folder(&format!(r"{fytt}\backend"), "-home-wahaj-FYTT"),
            Some(fytt)
        );
        assert_eq!(
            claude_start_folder(
                r"\\wsl.localhost\Ubuntu-22.04\mnt\c\Users\Wahaj\GitHub\gnomcode",
                "-home-wahaj-FYTT"
            ),
            None
        );
        assert_eq!(
            claude_start_folder(r"C:\repo\app\src", "c--repo-app"),
            Some(r"C:\repo\app")
        );
        assert_eq!(
            claude_start_folder("/home/a/x", "-home-a-x"),
            Some("/home/a/x")
        );
    }
}
