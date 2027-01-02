//! Who may do what in which app. The default for every app is to ask each time; some apps
//! never go above looking, and some are never touched at all.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::node::AppId;
use super::plan::{Action, is_navigation_key};

/// How far an agent may go in an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Read the window.
    View,
    /// Also press, choose and move around; no typing.
    Click,
    /// Everything, typing included.
    Full,
}

impl Level {
    /// The word used in tool results.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Click => "click",
            Self::Full => "full",
        }
    }
}

/// Who a grant is for. Jake's grants are his own: what agents may do says nothing about him.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grantee {
    /// Agents in the person's own chats.
    Agents,
    /// Jake, working while the person is away.
    Jake,
}

/// How long a grant lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GrantScope {
    /// This one tool call.
    Once,
    /// Until a time.
    Minutes {
        /// When it ends.
        expires_at: DateTime<Utc>,
    },
    /// Until the person takes it back.
    Always,
}

/// Minutes a "for now" grant lasts.
pub const SESSION_GRANT_MINUTES: i64 = 10;

/// One thing the person allowed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppGrant {
    /// The app.
    pub app: AppId,
    /// Who may use it.
    pub grantee: Grantee,
    /// How far.
    pub level: Level,
    /// For how long.
    pub scope: GrantScope,
    /// When the person said so.
    pub granted_at: DateTime<Utc>,
}

/// Why an app stays at looking only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum CapReason {
    PasswordManager,
    Banking,
    Terminal,
    AgentApp,
    MarkedByUser,
}

impl CapReason {
    /// The reason in plain words, for the agent and the person.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::PasswordManager => "it holds passwords",
            Self::Banking => "it is a banking or payment app",
            Self::Terminal => {
                "it is a terminal, which would let an agent run commands outside its own limits"
            }
            Self::AgentApp => "it is an agent's own app, where an agent could approve itself",
            Self::MarkedByUser => "the person marked it sensitive",
        }
    }
}

/// Why an app is never touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum RefuseReason {
    OsSecurity,
    Noyce,
}

impl RefuseReason {
    /// The reason in plain words.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::OsSecurity => "Noyce never reads or uses the system's security prompts.",
            Self::Noyce => "Noyce never controls its own window.",
        }
    }
}

/// What kind of app a window belongs to, as far as safety goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "class", content = "reason", rename_all = "snake_case")]
pub enum AppClass {
    /// Whatever the person grants.
    Normal,
    /// Never above [`Level::View`], whatever is granted.
    CappedView(CapReason),
    /// Not even read.
    Refused(RefuseReason),
}

const NOYCE: &[&str] = &["noyce", "dev.noyce.app"];
const OS_SECURITY: &[&str] = &[
    "consent",
    "credentialuibroker",
    "lockapp",
    "logonui",
    "com.apple.securityagent",
    "polkit-gnome-authentication-agent-1",
    "polkit-kde-authentication-agent-1",
];
const OS_SECURITY_WORDS: &[&str] = &["sudo", "uac", "polkit", "user account control"];
// Matched anywhere in the app id or the window title.
const PASSWORD_PARTS: &[&str] = &[
    "1password",
    "bitwarden",
    "keepass",
    "lastpass",
    "dashlane",
    "enpass",
    "keeper",
    "proton pass",
    "protonpass",
    "keychain",
    "credential",
    "password",
    "seahorse",
];
// Whole words in the app id or the window title.
const BANKING_WORDS: &[&str] = &[
    "bank", "banking", "paypal", "venmo", "wise", "revolut", "wallet",
];
const TERMINALS: &[&str] = &[
    "windowsterminal",
    "wt",
    "cmd",
    "powershell",
    "pwsh",
    "conhost",
    "openconsole",
    "mintty",
    "alacritty",
    "wezterm",
    "wezterm-gui",
    "hyper",
    "kitty",
    "konsole",
    "xterm",
    "tilix",
    "gnome-terminal-server",
    "ghostty",
    "warp",
    "kgx",
    "org.gnome.console",
    "ptyxis",
    "org.gnome.ptyxis",
    "gnome-terminal",
    "org.gnome.terminal",
    "org.kde.konsole",
    "xfce4-terminal",
    "terminator",
    "foot",
    "footclient",
    "lxterminal",
    "mate-terminal",
    "qterminal",
    "urxvt",
    "rxvt",
    "st",
    "tabby",
    "com.apple.terminal",
    "com.googlecode.iterm2",
    "com.mitchellh.ghostty",
    "dev.warp.warp-stable",
    "net.kovidgoyal.kitty",
    "org.alacritty",
    "io.alacritty",
    "com.github.wez.wezterm",
    "co.zeit.hyper",
    "org.tabby",
];
const AGENT_APPS: &[&str] = &[
    "claude",
    "chatgpt",
    "codex",
    "antigravity",
    "cursor",
    "com.anthropic.claudefordesktop",
    "com.openai.chat",
    "com.openai.codex",
    "com.google.antigravity",
    "com.todesktop.230313mzl4w4u92",
];

fn has_word(hay: &str, wanted: &str) -> bool {
    let words: Vec<&str> = hay
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let wanted: Vec<&str> = wanted.split(' ').collect();
    words.windows(wanted.len()).any(|w| w == wanted.as_slice())
}

/// Sorts an app into its class from its id and the window's title.
#[must_use]
pub fn classify_app(app: &AppId, title: &str, marked_sensitive: &[AppId]) -> AppClass {
    let id = app.0.to_lowercase();
    let stem = id.strip_suffix(".exe").unwrap_or(&id);
    let hay = format!("{stem} {}", title.to_lowercase());
    let is = |list: &[&str]| list.contains(&stem);
    // The console open in a browser (this computer's, or the one on noyce.dev) is Noyce too: its
    // cards and settings are the person's.
    let lower = title.trim().to_lowercase();
    let console = lower == "noyce"
        || lower.contains(" | noyce")
        || ["noyce - ", "noyce \u{2013} ", "noyce \u{2014} "]
            .iter()
            .any(|start| lower.starts_with(start));
    if console || is(NOYCE) || stem.starts_with("noyce-") || stem.starts_with("noyce ") {
        AppClass::Refused(RefuseReason::Noyce)
    } else if is(OS_SECURITY) || OS_SECURITY_WORDS.iter().any(|w| has_word(&hay, w)) {
        AppClass::Refused(RefuseReason::OsSecurity)
    } else if PASSWORD_PARTS.iter().any(|p| hay.contains(p)) {
        AppClass::CappedView(CapReason::PasswordManager)
    } else if BANKING_WORDS.iter().any(|w| has_word(&hay, w)) {
        AppClass::CappedView(CapReason::Banking)
    } else if is(TERMINALS) {
        AppClass::CappedView(CapReason::Terminal)
    } else if is(AGENT_APPS) {
        AppClass::CappedView(CapReason::AgentApp)
    } else if marked_sensitive.iter().any(|m| m.0.to_lowercase() == id) {
        AppClass::CappedView(CapReason::MarkedByUser)
    } else {
        AppClass::Normal
    }
}

/// Which of the installed apps a request to open one means: the one with exactly that name, else
/// the only one whose name contains it. Otherwise the names that come close (none when nothing
/// does), for the agent to choose from.
///
/// # Errors
/// The candidates, when the request does not name exactly one app.
pub fn pick_app(wanted: &str, names: &[String]) -> Result<usize, Vec<String>> {
    let wanted = wanted.trim().to_lowercase();
    if wanted.is_empty() {
        return Err(Vec::new());
    }
    if let Some(exact) = names.iter().position(|name| name.to_lowercase() == wanted) {
        return Ok(exact);
    }
    let close: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, name)| name.to_lowercase().contains(&wanted))
        .map(|(index, _)| index)
        .collect();
    match close.as_slice() {
        [one] => Ok(*one),
        many => Err(many.iter().take(8).map(|i| names[*i].clone()).collect()),
    }
}

/// The level an action needs. Reading a window needs [`Level::View`].
#[must_use]
pub fn needed_level(action: &Action) -> Level {
    match action {
        Action::Invoke
        | Action::Toggle
        | Action::Select
        | Action::Expand(_)
        | Action::Scroll(_)
        | Action::Focus
        | Action::ClickAt { .. }
        | Action::Click { .. }
        | Action::Hover { .. }
        | Action::Drag { .. }
        | Action::ScrollAt { .. }
        | Action::CloseWindow => Level::Click,
        Action::Key(chord) if is_navigation_key(chord) => Level::Click,
        Action::SetValue(_) | Action::TypeText(_) | Action::Key(_) => Level::Full,
    }
}

/// The most an app of this class allows when `level` is granted; none when it is refused.
#[must_use]
pub fn cap(class: &AppClass, level: Level) -> Option<Level> {
    match class {
        AppClass::Normal => Some(level),
        AppClass::CappedView(_) => Some(Level::View),
        AppClass::Refused(_) => None,
    }
}

/// The answer to "may this be done now?".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// Yes, up to this level.
    Allowed(Level),
    /// Only the person can say.
    Ask,
    /// No, and asking would not change it. The text says why.
    Denied(String),
}

/// Decides from the grants the person has given. Grants that ran out are ignored, and a grant
/// to agents never covers Jake.
#[must_use]
pub fn decide(
    grants: &[AppGrant],
    app: &AppId,
    class: &AppClass,
    grantee: Grantee,
    needed: Level,
    now: DateTime<Utc>,
) -> Access {
    match class {
        AppClass::Refused(reason) => return Access::Denied(reason.words().to_string()),
        AppClass::CappedView(reason) if needed > Level::View => {
            return Access::Denied(format!(
                "This app stays at View because {}. Nothing was done.",
                reason.words()
            ));
        }
        _ => {}
    }
    let live = |g: &&AppGrant| {
        g.grantee == grantee
            && g.app.0.eq_ignore_ascii_case(&app.0)
            && match g.scope {
                GrantScope::Minutes { expires_at } => expires_at > now,
                GrantScope::Once | GrantScope::Always => true,
            }
    };
    match grants.iter().filter(live).map(|g| g.level).max() {
        Some(level) if level >= needed => Access::Allowed(cap(class, level).unwrap_or(Level::View)),
        _ => Access::Ask,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::parse_key;
    use chrono::Duration;

    fn app(id: &str) -> AppId {
        AppId(id.to_string())
    }

    fn class(id: &str, title: &str) -> AppClass {
        classify_app(&app(id), title, &[])
    }

    #[test]
    fn an_app_is_picked_by_its_name_or_the_only_close_one() {
        let names: Vec<String> = ["Adobe Photoshop 2025", "Photos", "Paint", "Paint 3D"]
            .iter()
            .map(|name| (*name).to_owned())
            .collect();
        assert_eq!(pick_app("photoshop", &names), Ok(0));
        assert_eq!(pick_app(" Paint ", &names), Ok(2));
        assert_eq!(
            pick_app("photo", &names),
            Err(vec![names[0].clone(), names[1].clone()])
        );
        assert_eq!(pick_app("gimp", &names), Err(Vec::new()));
        assert_eq!(pick_app("", &names), Err(Vec::new()));
    }

    #[test]
    fn classify_app_cases() {
        use AppClass::{CappedView, Normal, Refused};
        // The console in a browser is Noyce.
        for title in [
            "Noyce",
            "Noyce - Google Chrome",
            "Noyce - Personal - Microsoft Edge",
            "Noyce \u{2014} Mozilla Firefox",
            "Remote | Noyce - Google Chrome",
        ] {
            assert_eq!(
                class("chrome.exe", title),
                Refused(RefuseReason::Noyce),
                "{title}"
            );
        }
        assert_eq!(class("chrome.exe", "Noyce pull requests - GitHub"), Normal);
        assert_eq!(class("chrome.exe", "Robert Noyce - Wikipedia"), Normal);
        assert_eq!(
            class("bitwarden.exe", "Vault"),
            CappedView(CapReason::PasswordManager)
        );
        assert_eq!(
            class("KeePassXC.exe", "db.kdbx"),
            CappedView(CapReason::PasswordManager)
        );
        assert_eq!(
            class("msedge.exe", "Chase Bank - Edge"),
            CappedView(CapReason::Banking)
        );
        assert_eq!(
            class("msedge.exe", "PayPal: Summary"),
            CappedView(CapReason::Banking)
        );
        assert_eq!(
            class("pwsh.exe", "PowerShell 7"),
            CappedView(CapReason::Terminal)
        );
        assert_eq!(
            class("WindowsTerminal.exe", "wahaj@pc"),
            CappedView(CapReason::Terminal)
        );
        assert_eq!(
            class("com.apple.Terminal", "zsh"),
            CappedView(CapReason::Terminal)
        );
        for terminal in [
            "kgx",
            "org.gnome.Ptyxis",
            "foot",
            "net.kovidgoyal.kitty",
            "org.alacritty",
        ] {
            assert_eq!(
                class(terminal, "~"),
                CappedView(CapReason::Terminal),
                "{terminal}"
            );
        }
        assert_eq!(
            class("claude.exe", "Claude"),
            CappedView(CapReason::AgentApp)
        );
        assert_eq!(class("consent.exe", ""), Refused(RefuseReason::OsSecurity));
        assert_eq!(
            class("com.apple.SecurityAgent", ""),
            Refused(RefuseReason::OsSecurity)
        );
        assert_eq!(class("Noyce.exe", "Noyce"), Refused(RefuseReason::Noyce));
        assert_eq!(
            class("dev.noyce.app", "Noyce"),
            Refused(RefuseReason::Noyce)
        );
        assert_eq!(class("notepad.exe", "Untitled - Notepad"), Normal);
        // Whole words only: these are not a bank, a wallet or sudo.
        assert_eq!(class("notepad.exe", "Otherwise - Notepad"), Normal);
        assert_eq!(class("notepad.exe", "riverbanks.txt - Notepad"), Normal);
        assert_eq!(class("notepad.exe", "guacamole.txt - Notepad"), Normal);
        assert_eq!(
            classify_app(&app("Notepad.exe"), "notes", &[app("notepad.exe")]),
            CappedView(CapReason::MarkedByUser)
        );
    }

    #[test]
    fn every_old_sensitive_keyword_is_classified() {
        for kw in [
            "1password",
            "bitwarden",
            "keepass",
            "lastpass",
            "keychain",
            "credential",
            "password",
            "sudo",
            "uac",
            "consent.exe",
            "lockapp",
        ] {
            assert_ne!(class(kw, ""), AppClass::Normal, "app {kw}");
            // The last two are program names, never titles.
            if !matches!(kw, "consent.exe" | "lockapp") {
                assert_ne!(class("someapp.exe", kw), AppClass::Normal, "title {kw}");
            }
        }
    }

    #[test]
    fn needed_levels() {
        let key = |k: &str| Action::Key(parse_key(k).unwrap());
        for click in [
            Action::Invoke,
            Action::Toggle,
            Action::Select,
            Action::Expand(true),
            Action::Focus,
            Action::ClickAt { x: 1, y: 1 },
            key("tab"),
            key("shift+tab"),
            key("enter"),
        ] {
            assert_eq!(needed_level(&click), Level::Click, "{click:?}");
        }
        for full in [
            Action::SetValue("x".into()),
            Action::TypeText("x".into()),
            key("ctrl+v"),
            key("a"),
            key("delete"),
        ] {
            assert_eq!(needed_level(&full), Level::Full, "{full:?}");
        }
    }

    #[test]
    fn decide_cases() {
        let now = Utc::now();
        let notepad = app("notepad.exe");
        let grant = |level, scope, grantee| AppGrant {
            app: notepad.clone(),
            grantee,
            level,
            scope,
            granted_at: now,
        };
        let ask = |grants: &[AppGrant], grantee, needed| {
            decide(grants, &notepad, &AppClass::Normal, grantee, needed, now)
        };
        assert_eq!(ask(&[], Grantee::Agents, Level::View), Access::Ask);
        let full = [grant(Level::Full, GrantScope::Always, Grantee::Agents)];
        assert_eq!(
            ask(&full, Grantee::Agents, Level::Full),
            Access::Allowed(Level::Full)
        );
        // What agents may do says nothing about Jake.
        assert_eq!(ask(&full, Grantee::Jake, Level::View), Access::Ask);
        let click = [grant(Level::Click, GrantScope::Always, Grantee::Agents)];
        assert_eq!(
            ask(&click, Grantee::Agents, Level::Click),
            Access::Allowed(Level::Click)
        );
        assert_eq!(ask(&click, Grantee::Agents, Level::Full), Access::Ask);
        let scope = |minutes| GrantScope::Minutes {
            expires_at: now + Duration::minutes(minutes),
        };
        let live = [grant(Level::Full, scope(5), Grantee::Agents)];
        assert_eq!(
            ask(&live, Grantee::Agents, Level::Full),
            Access::Allowed(Level::Full)
        );
        let over = [grant(Level::Full, scope(-1), Grantee::Agents)];
        assert_eq!(ask(&over, Grantee::Agents, Level::View), Access::Ask);
        // Another app's grant does not count.
        assert_eq!(
            decide(
                &full,
                &app("calc.exe"),
                &AppClass::Normal,
                Grantee::Agents,
                Level::View,
                now
            ),
            Access::Ask
        );

        let capped = AppClass::CappedView(CapReason::PasswordManager);
        assert_eq!(
            decide(&full, &notepad, &capped, Grantee::Agents, Level::View, now),
            Access::Allowed(Level::View)
        );
        let click = decide(&full, &notepad, &capped, Grantee::Agents, Level::Click, now);
        assert!(
            matches!(&click, Access::Denied(why) if why.contains("stays at View")),
            "{click:?}"
        );
        let refused = AppClass::Refused(RefuseReason::Noyce);
        assert!(matches!(
            decide(&full, &notepad, &refused, Grantee::Agents, Level::View, now),
            Access::Denied(_)
        ));
        assert_eq!(cap(&refused, Level::Full), None);
        assert_eq!(cap(&capped, Level::Full), Some(Level::View));
    }

    #[test]
    fn grants_round_trip_as_json() {
        let g = AppGrant {
            app: app("notepad.exe"),
            grantee: Grantee::Jake,
            level: Level::Click,
            scope: GrantScope::Always,
            granted_at: DateTime::UNIX_EPOCH,
        };
        let json = serde_json::to_string(&g).unwrap();
        assert!(
            json.contains(r#""grantee":"jake""#) && json.contains(r#""kind":"always""#),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<AppGrant>(&json).unwrap(), g);
    }
}
