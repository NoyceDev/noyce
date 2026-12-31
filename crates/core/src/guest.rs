//! Guests: other people the owner of this computer lets see chosen chats. What a level of access
//! allows, what an invitation link holds, and how what a guest writes is checked. Pure rules; the
//! daemon keeps the guests and talks to them.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Most guests one computer serves at a time.
pub const MAX_GUESTS: usize = 8;
/// Most suggestions of one guest that may wait for the owner.
pub const MAX_WAITING: usize = 20;
/// Longest suggestion, in UTF-16 units: the owner reads all of it before it is sent.
pub const MAX_SUGGESTION: usize = 8_000;
/// Longest an invitation may last, in hours.
pub const MAX_HOURS: i64 = 24 * 30;

/// How much a guest may do. The owner chooses it for each person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Read the chosen chats.
    #[default]
    View,
    /// Read them, and write prompts that wait for the owner's yes.
    Suggest,
}

impl Level {
    /// The level a stored or sent word names. An unknown word is no level, never a default one.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "view" => Some(Self::View),
            "suggest" => Some(Self::Suggest),
            _ => None,
        }
    }

    /// The word it is stored and sent as.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Suggest => "suggest",
        }
    }
}

/// Everything a guest can ask for. What is not here does not exist for a guest, whatever Noyce
/// learns to do for its owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ask {
    /// The chats they may see.
    Chats,
    /// The messages of one of them.
    Chat,
    /// The reply being written in one of them.
    Writing,
    /// Suggest a prompt.
    Suggest,
    /// Their own suggestions and what became of them.
    Suggestions,
    /// Take back a suggestion that still waits.
    TakeBack,
}

impl Ask {
    /// The request a message type names.
    #[must_use]
    pub fn parse(kind: &str) -> Option<Self> {
        match kind {
            "guest_chats" => Some(Self::Chats),
            "guest_chat" => Some(Self::Chat),
            "guest_writing" => Some(Self::Writing),
            "guest_suggest" => Some(Self::Suggest),
            "guest_suggestions" => Some(Self::Suggestions),
            "guest_take_back" => Some(Self::TakeBack),
            _ => None,
        }
    }

    /// Whether a guest with this level may ask it.
    #[must_use]
    pub const fn allowed(self, level: Level) -> bool {
        match self {
            Self::Chats | Self::Chat | Self::Writing => true,
            Self::Suggest | Self::Suggestions | Self::TakeBack => matches!(level, Level::Suggest),
        }
    }
}

fn is_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The link for a guest. What opens the chat is behind the `#`, which a browser keeps to itself:
/// the room (32 hex digits), the public key of this computer (64) and the one-time secret (64).
#[must_use]
pub fn link(website: &str, room: &str, key: &str, secret: &str) -> Option<String> {
    (is_hex(room, 32) && is_hex(key, 64) && is_hex(secret, 64)).then(|| {
        format!(
            "{}/join#{room}.{key}.{secret}",
            website.trim_end_matches('/')
        )
    })
}

/// What is stored of an invitation's secret: enough to know it again, not to use it.
#[must_use]
pub fn hash_secret(secret: &str) -> Option<String> {
    is_hex(secret, 64).then(|| {
        Sha256::digest(secret.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    })
}

/// A character that is not seen, or that moves the ones around it. The owner has to see all they
/// say yes to, so a suggestion may hold none.
const fn hides(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// The name a guest gave, as the owner sees it: one line, 40 characters, nothing hidden.
#[must_use]
pub fn clean_name(raw: &str) -> Option<String> {
    let name: String = raw
        .chars()
        .filter(|c| !c.is_control() && !hides(*c))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(40)
        .collect();
    let name = name.trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// The suggestion as it is stored, or why it cannot be.
///
/// # Errors
/// Returns what to tell the guest.
pub fn check_suggestion(raw: &str) -> Result<String, &'static str> {
    let text = raw.replace("\r\n", "\n");
    let text = text.trim();
    if text.is_empty() {
        return Err("Write something first.");
    }
    if text.encode_utf16().count() > MAX_SUGGESTION {
        return Err("This is too long. A suggestion can have 8,000 characters.");
    }
    if text
        .chars()
        .any(|c| (c.is_control() && !matches!(c, '\n' | '\t')) || hides(c))
    {
        return Err("This holds characters that cannot be seen. Remove them and try again.");
    }
    Ok(text.to_owned())
}

/// A message without the folders of its attached files: they name the owner's account on the
/// computer. Noyce lists the files as `- <path>` under a line of their own.
#[must_use]
pub fn without_folders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut listed = false;
    for line in text.split_inclusive('\n') {
        let path = line.strip_prefix("- ").filter(|_| listed);
        listed = path.is_some() || line.trim_end() == "Attached files:";
        if let Some(path) = path {
            out.push_str("- ");
            out.push_str(path.rfind(['/', '\\']).map_or(path, |at| &path[at + 1..]));
        } else {
            out.push_str(line);
        }
    }
    out
}

/// When access ends, in seconds since 1970, or `None` for a length that is not offered.
#[must_use]
pub fn ends_at(now: i64, hours: i64) -> Option<i64> {
    (1..=MAX_HOURS)
        .contains(&hours)
        .then(|| now.saturating_add(hours * 3600))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_level_is_no_level() {
        for level in [Level::View, Level::Suggest] {
            assert_eq!(Level::parse(level.word()), Some(level));
        }
        for word in ["", "View", "work", "full", "owner", "suggest "] {
            assert_eq!(Level::parse(word), None, "{word}");
        }
        assert_eq!(Level::default(), Level::View, "the least comes first");
    }

    #[test]
    fn who_may_only_view_cannot_suggest() {
        for ask in [Ask::Chats, Ask::Chat, Ask::Writing] {
            assert!(ask.allowed(Level::View) && ask.allowed(Level::Suggest));
        }
        for ask in [Ask::Suggest, Ask::Suggestions, Ask::TakeBack] {
            assert!(!ask.allowed(Level::View), "{ask:?}");
            assert!(ask.allowed(Level::Suggest), "{ask:?}");
        }
    }

    #[test]
    fn what_the_owner_can_ask_is_nothing_a_guest_can() {
        for kind in [
            "prompt",
            "launch",
            "approval",
            "chat",
            "sessions",
            "repo_file",
            "terminal_input",
            "task_output",
            "running",
            "jake",
            "devices",
            "push_key",
            "upload_chunk",
            "guests",
            "",
            "GUEST_CHAT",
        ] {
            assert_eq!(Ask::parse(kind), None, "{kind}");
        }
    }

    #[test]
    fn the_secret_is_behind_the_hash_of_the_link() {
        let (room, key, secret) = ("a".repeat(32), "b".repeat(64), "c".repeat(64));
        let link = link("https://noyce.dev/", &room, &key, &secret).expect("link");
        assert_eq!(
            link,
            format!("https://noyce.dev/join#{room}.{key}.{secret}")
        );
        let (sent, _) = link.split_once('#').expect("fragment");
        assert!(!sent.contains(&secret) && !sent.contains(&room));
        assert_eq!(
            super::link("https://noyce.dev", "short", &key, &secret),
            None
        );
        assert_eq!(
            super::link("https://noyce.dev", &room, &key, &"C".repeat(64)),
            None
        );
    }

    #[test]
    fn a_stored_secret_cannot_be_used() {
        let secret = "c".repeat(64);
        let stored = hash_secret(&secret).expect("hash");
        assert_eq!(stored.len(), 64);
        assert_ne!(stored, secret);
        assert_ne!(hash_secret(&stored), Some(stored));
        assert_eq!(hash_secret("not a secret"), None);
        assert_eq!(hash_secret(""), None);
    }

    #[test]
    fn a_name_is_one_short_line_with_nothing_hidden() {
        assert_eq!(
            clean_name("  Ada \n Lovelace\t").as_deref(),
            Some("Ada Lovelace")
        );
        assert_eq!(clean_name("A\u{202E}da\u{200B}").as_deref(), Some("Ada"));
        assert_eq!(clean_name(&"x".repeat(90)).map(|it| it.len()), Some(40));
        assert_eq!(
            clean_name("\u{4F60}\u{597D}").as_deref(),
            Some("\u{4F60}\u{597D}")
        );
        for empty in ["", "   ", "\u{200B}\u{FEFF}", "\n\0"] {
            assert_eq!(clean_name(empty), None);
        }
    }

    #[test]
    fn the_owner_sees_all_of_a_suggestion() {
        assert_eq!(check_suggestion(" a\r\n\tb ").as_deref(), Ok("a\n\tb"));
        for hidden in [
            "\u{202E}",
            "\u{2066}",
            "\u{200B}",
            "\u{E0041}",
            "\u{FEFF}",
            "\u{0}",
            "\u{1b}[2J",
            "\r",
            "\u{3164}",
            "\u{2028}",
        ] {
            let text = format!("Fix the tests{hidden}and more");
            assert!(check_suggestion(&text).is_err(), "{hidden:?}");
        }
        // Languages and emojis that join characters stay possible.
        for fine in [
            "\u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}",
            "\u{1F468}\u{200D}\u{1F4BB}",
        ] {
            assert_eq!(check_suggestion(fine).as_deref(), Ok(fine));
        }
        assert!(check_suggestion(" \n ").is_err());
        assert!(check_suggestion(&"x".repeat(MAX_SUGGESTION)).is_ok());
        assert!(check_suggestion(&"x".repeat(MAX_SUGGESTION + 1)).is_err());
    }

    #[test]
    fn a_guest_sees_the_names_of_attached_files_and_not_their_folders() {
        let text = "Look at C:\\work\\a.txt\n- one/two\n\nAttached files:\n- C:\\Users\\Ann\\plan b.pdf\r\n- /home/ann/x.png\n- bare.md\n\n- a/b stays";
        assert_eq!(
            without_folders(text),
            "Look at C:\\work\\a.txt\n- one/two\n\nAttached files:\n- plan b.pdf\r\n- x.png\n- bare.md\n\n- a/b stays"
        );
        assert_eq!(
            without_folders("Attached files:\n- C:\\Users\\Ann\\"),
            "Attached files:\n- "
        );
        assert_eq!(without_folders(""), "");
    }

    #[test]
    fn access_always_ends() {
        assert_eq!(ends_at(1_000, 24), Some(1_000 + 86_400));
        for hours in [0, -1, MAX_HOURS + 1, i64::MAX, i64::MIN] {
            assert_eq!(ends_at(1_000, hours), None, "{hours}");
        }
    }
}
