//! Every destination Noyce itself contacts, for `noyce doctor --network`.
//!
//! Agents, the embedded browser and commands you run yourself use their own connections and are
//! not listed. Keep this list in step with the privacy page (`web/app/privacy/page.tsx`).

use crate::connections::Provider;
use noyce_core::jake::EventSource;
use noyce_store::Database;
use serde::Serialize;
use std::path::Path;

/// Whether Noyce contacts a destination on this install.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Use {
    /// Turned on: Noyce contacts it on its own schedule.
    On,
    /// Turned off or not connected: Noyce does not contact it.
    Off,
    /// Contacted only when you ask for it.
    OnRequest,
}

impl Use {
    /// Plain-text badge for the CLI.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::On => "ON",
            Self::Off => "OFF",
            Self::OnRequest => "ON REQUEST",
        }
    }

    const fn from(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }
}

/// One network destination with what it is for and whether this install uses it.
#[derive(Debug, Clone, Serialize)]
pub struct Destination {
    /// Feature name as Settings and the privacy page call it.
    pub name: &'static str,
    /// Host names contacted.
    pub hosts: Vec<String>,
    /// What is sent and when, in one line.
    pub purpose: &'static str,
    /// Whether this install uses it.
    pub state: Use,
}

/// Service locations this build talks to.
#[derive(Debug, Clone)]
pub struct Endpoints {
    /// Website origin (update manifest, downloads, notification service).
    pub website: String,
    /// Binary releases repository on GitHub.
    pub releases_repository: String,
    /// Supabase project URL.
    pub supabase: String,
    /// Remote relay WebSocket URL.
    pub relay: String,
}

impl Endpoints {
    /// Bundled branding with the same environment overrides the daemon honours.
    #[must_use]
    pub fn current() -> Self {
        let brand = noyce_core::branding::branding();
        let pick = |value: fn(&noyce_core::branding::Branding) -> &String| {
            brand.map(value).cloned().unwrap_or_default()
        };
        Self {
            website: pick(|b| &b.base_url),
            releases_repository: pick(|b| &b.releases_repository),
            supabase: crate::sync::cloud_config().0,
            relay: noyce_core::env::var("REMOTE_RELAY_URL")
                .unwrap_or_else(|_| pick(|b| &b.remote_relay_url)),
        }
    }
}

/// What this install has turned on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Setup {
    /// The update check is on.
    pub update_check: bool,
    /// The daily model price download is on.
    pub price_list: bool,
    /// The desktop is signed in to an account.
    pub signed_in: bool,
    /// Use this desktop from your phone (Remote) is on, or an older pairing is saved.
    pub remote: bool,
    /// Somebody has access to a chat, or an invitation to one.
    pub guests: bool,
    /// Publish usage to your account is on.
    pub desktop_summary: bool,
    /// Back up usage history is on.
    pub usage_backup: bool,
    /// Sign-in sync is on, or still withdrawing this computer's key after it was turned off.
    pub sign_in_sync: bool,
    /// This computer has Jake's key or asked for it, so he is kept in the account.
    pub jake_devices: bool,
    /// Exact Claude limits are enabled.
    pub claude_limits: bool,
    /// Exact Codex limits are enabled.
    pub codex_limits: bool,
    /// A GitLab sign-in or token is saved.
    pub gitlab: bool,
    /// A Bitbucket sign-in or token is saved.
    pub bitbucket: bool,
    /// A Jira sign-in or token is saved.
    pub jira: bool,
    /// A Linear sign-in is saved or `LINEAR_API_KEY` is set.
    pub linear: bool,
    /// Hosts Jake asks for news: the services he was told to watch, while he is on.
    pub jake: Vec<&'static str>,
    /// Servers of the calendars and mailboxes the person connected for Jake.
    pub desk: Vec<String>,
    /// Slack is set up.
    pub slack: bool,
    /// A Discord bot is listening.
    pub discord: bool,
    /// Spotify OAuth credentials are saved.
    pub spotify: bool,
    /// A GitHub, GitLab, Linear, Jira or Bitbucket sign-in through Noyce's sign-in service is
    /// saved, so the service renews it.
    pub sign_in_service: bool,
}

/// Reads what is turned on from Noyce's data folder and database. Never reads token values.
#[must_use]
pub fn read_setup(home: &Path, db: Option<&Database>) -> Setup {
    let owner = std::fs::read(home.join("session.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|session| {
            session
                .pointer("/user/id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .filter(|id| !id.is_empty() && !id.contains(['/', '\\', '.']));
    let account_access = owner.as_ref().is_some_and(|owner| {
        std::fs::read(home.join("remote-devices").join(owner).join("devices.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .is_some_and(|devices| devices["account_access"] == true)
    });
    let toggles = db
        .and_then(|db| db.get_feature_toggles().ok())
        .unwrap_or_default();
    let signed_in = owner.is_some();
    Setup {
        update_check: noyce_core::env::var("AUTO_UPDATE").as_deref() != Ok("0")
            && db.is_none_or(|db| db.get_auto_update_enabled().unwrap_or(true)),
        price_list: db.map_or_else(crate::prices::allowed, crate::prices::enabled),
        signed_in,
        remote: (signed_in && account_access) || home.join("remote-device.json").exists(),
        guests: db
            .and_then(|db| db.guests().ok())
            .is_some_and(|guests| guests.iter().any(crate::guest_link::open_until)),
        desktop_summary: signed_in && toggles.account_sync_enabled,
        usage_backup: signed_in && toggles.usage_history_sync_enabled,
        sign_in_sync: signed_in && crate::credential_sync::enabled_in(home),
        jake_devices: signed_in && crate::jake::devices::used_in(home),
        claude_limits: crate::vendor_limits::enabled_in(&home.join("vendor-limits.json"), "claude"),
        codex_limits: crate::vendor_limits::enabled_in(&home.join("vendor-limits.json"), "codex"),
        gitlab: home.join("gitlab-forge.json").exists() || signed_in_to(db, Provider::Gitlab),
        bitbucket: home.join("bitbucket-forge.json").exists()
            || signed_in_to(db, Provider::Bitbucket),
        jira: home.join("jira-credentials.json").exists() || signed_in_to(db, Provider::Jira),
        linear: std::env::var_os("LINEAR_API_KEY").is_some_and(|key| !key.is_empty())
            || signed_in_to(db, Provider::Linear),
        jake: db
            .and_then(|db| db.jake_settings().ok())
            .filter(|jake| jake.enabled && !jake.paused)
            .map(|jake| watched_hosts(&jake.sources))
            .unwrap_or_default(),
        desk: db.map(crate::jake::hosts).unwrap_or_default(),
        slack: db.is_some_and(|db| {
            crate::bots::all_profile_ids(db).into_iter().any(|pid| {
                db.get_profile_pref(&pid, "slack_settings")
                    .ok()
                    .flatten()
                    .is_some()
            })
        }),
        discord: db.is_some_and(|db| {
            crate::jake::listens(db).contains(&crate::bots::ConnectorKind::Discord)
                || crate::bots::all_profile_ids(db).into_iter().any(|pid| {
                    crate::bots::load_json_for_profile::<crate::bots::BotConnector>(
                        db,
                        &pid,
                        crate::bots::CONNECTORS_KEY,
                    )
                    .unwrap_or_default()
                    .iter()
                    .any(|bot| {
                        bot.kind == crate::bots::ConnectorKind::Discord && bot.enabled && bot.intake
                    })
                })
        }),
        sign_in_service: Provider::ALL
            .into_iter()
            .any(|provider| signed_in_to(db, provider)),
        spotify: home.join("spotify-credentials.json").exists()
            || home
                .join("secrets")
                .join("spotify_oauth_tokens.dpapi")
                .exists()
            || db.is_some_and(|db| {
                db.conn_query_pref("spotify_config")
                    .ok()
                    .flatten()
                    .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                    .and_then(|v| v["client_id"].as_str().map(|s| !s.trim().is_empty()))
                    .unwrap_or(false)
            }),
    }
}

fn watched_hosts(sources: &[EventSource]) -> Vec<&'static str> {
    let on = |source| sources.contains(&source);
    let mut hosts = Vec::new();
    if on(EventSource::Github) || on(EventSource::Ci) {
        hosts.push("api.github.com");
    }
    if on(EventSource::Gitlab) || on(EventSource::Ci) {
        hosts.push("gitlab.com or your GitLab server");
    }
    if on(EventSource::Bitbucket) || on(EventSource::Ci) {
        hosts.push("api.bitbucket.org");
    }
    if on(EventSource::Linear) {
        hosts.push("api.linear.app");
    }
    if on(EventSource::Jira) {
        hosts.extend(["your-site.atlassian.net", "api.atlassian.com"]);
    }
    hosts
}

/// Whether any profile signed in to `provider` in Noyce (the connection record Settings lists;
/// the token itself is never read).
fn signed_in_to(db: Option<&Database>, provider: Provider) -> bool {
    db.is_some_and(|db| {
        crate::bots::all_profile_ids(db)
            .iter()
            .any(|profile| crate::connections::connection(db, profile, provider).is_some())
    })
}

fn host(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| url.to_owned())
}

/// Every destination Noyce itself may contact, with whether this install uses it.
#[must_use]
pub fn destinations(endpoints: &Endpoints, setup: &Setup) -> Vec<Destination> {
    let website = host(&endpoints.website);
    let supabase = host(&endpoints.supabase);
    let entry = |name, hosts: &[&str], purpose, state| Destination {
        name,
        hosts: hosts.iter().map(|host| (*host).to_owned()).collect(),
        purpose,
        state,
    };
    vec![
        entry(
            "Update check",
            &[&website],
            "Reads the update manifest at start-up and every six hours.",
            Use::from(setup.update_check),
        ),
        entry(
            "Update downloads",
            &[
                &website,
                &host(&endpoints.releases_repository),
                "objects.githubusercontent.com",
                "release-assets.githubusercontent.com",
            ],
            "Downloads a newer version when the update check finds one, or the version before when you choose to go back.",
            Use::from(setup.update_check),
        ),
        entry(
            "Phone app update check",
            &[&website],
            "Android app only: checks the same noyce.dev update manifest for a new version of the app.",
            Use::from(setup.remote && setup.update_check),
        ),
        entry(
            "Account",
            &[&supabase],
            "Sign-in and this desktop's entry in your device list (generic name, last seen). Phones save their push addresses here.",
            Use::from(setup.signed_in),
        ),
        entry(
            "Desktop summary",
            &[&supabase],
            "Usage, limits and recent session metadata for your phone, about once a minute. Never chat text.",
            Use::from(setup.desktop_summary),
        ),
        entry(
            "Usage history backup",
            &[&supabase],
            "Per-session and per-turn usage figures, so another device can restore them.",
            Use::from(setup.usage_backup),
        ),
        entry(
            "Sign-in sync",
            &[&supabase],
            "The agent sign-ins you chose, sealed on this computer for the hosts you approved, every two minutes. Your account stores only ciphertext it cannot open. After you turn it off, on until this computer's key is withdrawn from your account.",
            Use::from(setup.sign_in_sync),
        ),
        entry(
            "Jake in your account",
            &[&supabase],
            "Jake's conversation, memory, lists, reminders, tasks, settings, calendar and mail accounts and service sign-ins, sealed on this computer so only your devices can read them. With each change goes a proof that this computer has his key; your account keeps a hash of it. The account sees your devices and their names, which one runs him, and when and how much is written. Changes go within seconds; a second computer asks every 3 seconds, one computer alone only when something changes. Off unless this computer has Jake's key or asked for it.",
            Use::from(setup.jake_devices),
        ),
        entry(
            "Jake's projects",
            &["the Git hosts of your recent projects"],
            "The computer Jake lives on, and the next one, clone and fetch your most recent projects into Noyce's own folder so he can go on there. Nothing of a project goes to your account but its address. Turn it off in Settings, Jake.",
            Use::from(setup.jake_devices),
        ),
        entry(
            "Remote relay",
            &[&host(&endpoints.relay)],
            "End-to-end encrypted traffic with your phone or browser, and between your computers: Jake's steps, files, unfinished work and how much each used. Also with a guest you let see a chat: only that chat.",
            Use::from(setup.remote || setup.guests),
        ),
        entry(
            "Notification service",
            &[&website],
            "Which kind of event needs you, for which agent and chat, so your phone gets a push.",
            Use::from(setup.signed_in && setup.remote),
        ),
        entry(
            "Exact Claude limits",
            &["api.anthropic.com"],
            "Your Claude Code sign-in token here, in WSL and on your SSH machines, every minute, to read your usage limits.",
            Use::from(setup.claude_limits),
        ),
        entry(
            "Exact Codex limits",
            &["chatgpt.com"],
            "Your Codex sign-in token here and on your SSH machines, every minute, to read your usage limits.",
            Use::from(setup.codex_limits),
        ),
        entry(
            "Problem reports",
            &[&website],
            "The report you write in Settings, Report a problem, and only when you press Send. Logs and device details go only if you tick them.",
            Use::OnRequest,
        ),
        entry(
            "Price list",
            &[&website, "raw.githubusercontent.com"],
            "Once a day, downloads the public list of model prices. Nothing about you or your usage is sent. Turn it off in Settings or with NOYCE_AUTO_UPDATE=0.",
            Use::from(setup.price_list),
        ),
        entry(
            "Wi-Fi Android debugging",
            &["LAN (paired phone only)"],
            "Talks only to your own Android phone on your local network when you pair it over Wi-Fi.",
            Use::OnRequest,
        ),
        entry(
            "Sign-in service",
            &[&website],
            "Only when you press Sign in with GitHub, GitLab, Linear, Jira or Bitbucket in Settings, then to renew that sign-in before it expires and to revoke it when you sign out. Opening Settings does not contact it.",
            if setup.sign_in_service {
                Use::On
            } else {
                Use::OnRequest
            },
        ),
        entry(
            "GitHub",
            &["github.com", "api.github.com"],
            "Pull requests and tasks through your sign-in or gh (the open pull requests of your projects while the Pull requests page is open, at most once a minute), listing and cloning repositories when you start a chat from one, and the comments and new, closed or reopened issues your agents' GitHub tool makes (each one asks first unless you allow it).",
            Use::OnRequest,
        ),
        entry(
            "GitLab",
            &["gitlab.com or your GitLab host"],
            "Merge requests and pipelines (the open ones of your projects while the Pull requests page is open, at most once a minute), listing and cloning repositories for a new chat, and the comments and new, closed or reopened issues your agents' GitLab tool makes (each one asks first unless you allow it), with your sign-in or saved token.",
            Use::from(setup.gitlab),
        ),
        entry(
            "Bitbucket",
            &["api.bitbucket.org", "bitbucket.org"],
            "Pull requests and pipelines (the open ones of your projects while the Pull requests page is open, at most once a minute), and listing and cloning repositories for a new chat, with your sign-in or saved token.",
            Use::from(setup.bitbucket),
        ),
        entry(
            "Clone URL",
            &["the Git host you enter"],
            "Clones a repository from an address you type in New chat, with your own Git credentials.",
            Use::OnRequest,
        ),
        entry(
            "Jira",
            &["your-site.atlassian.net", "api.atlassian.com"],
            "Linked issues, and the comments, status changes and new issues you or your agents' Jira tool make (each one asks first unless you allow it), with your Jira sign-in or saved token.",
            Use::from(setup.jira),
        ),
        entry(
            "Linear",
            &["api.linear.app"],
            "Reads issues, and the comments, state changes and new issues your agents' Linear tool makes (each one asks first unless you allow it), with your Linear sign-in, a saved API key or LINEAR_API_KEY.",
            Use::from(setup.linear),
        ),
        entry(
            "Jake",
            if setup.jake.is_empty() {
                &["api.github.com", "api.linear.app", "api.atlassian.com"]
            } else {
                &setup.jake
            },
            "Looks for new tickets, reviews and failed checks at the services you told Jake to watch, every few minutes, with the sign-ins above. What he writes there waits for your yes unless you trust him with it.",
            Use::from(!setup.jake.is_empty()),
        ),
        entry(
            "Calendar and mail",
            &if setup.desk.is_empty() {
                vec!["servers of the accounts you add"]
            } else {
                setup.desk.iter().map(String::as_str).collect()
            },
            "Reads the calendars and mailboxes you connected for Jake when you ask him about them and for his good morning, with the app password or link you saved. What he adds or sends there waits for your yes.",
            Use::from(!setup.desk.is_empty()),
        ),
        entry(
            "Slack",
            &["slack.com", "hooks.slack.com"],
            "Project, agent and event names, with a pull request link. Chat text only when you link Jake there: then what you and he write in that direct message.",
            Use::from(setup.slack),
        ),
        entry(
            "Discord",
            &["discord.com", "gateway.discord.gg"],
            "Bot requests, replies and Approve or Deny clicks, and your direct messages with Jake when you link him there, with the bot token you saved.",
            Use::from(setup.discord),
        ),
        entry(
            "Spotify",
            &[
                "accounts.spotify.com",
                "api.spotify.com",
                "i.scdn.co",
                "mosaic.scdn.co",
                "image-cdn-*.spotifycdn.com",
            ],
            "OAuth sign-in, Spotify Connect playback control, and library browsing; the daemon fetches album art from the CDN hosts when connected.",
            Use::from(setup.spotify),
        ),
        entry(
            "SSH hosts",
            &["hosts you add"],
            "Chats, workspaces, port forwards and repository clones, scheduled tasks you run there, the containers the Running page lists, and sign-in sync copies for the machines you turn it on for, through your own ssh command.",
            Use::OnRequest,
        ),
        entry(
            "Kubernetes cluster",
            &["kubectl's current context (can be a remote cluster)"],
            "Lists pods with kubectl in its current context every 10 seconds while the Running page is open (on this computer or a phone over Remote), and on each SSH machine chats ran on with that machine's kubectl. Read only.",
            Use::OnRequest,
        ),
        entry(
            "Container engines",
            &[
                "your Docker or Podman engine (DOCKER_HOST, a Docker context or a Podman connection)",
            ],
            "Lists running containers with docker, or Podman, every 10 seconds while the Running page is open, and stops one when you press Stop and confirm. An engine on another computer, set through DOCKER_HOST, a Docker context or a Podman connection, is contacted then.",
            Use::OnRequest,
        ),
    ]
}

/// Destinations for this install, read from the data folder and database at `db_path`.
#[must_use]
pub fn for_cli(db_path: &Path) -> Vec<Destination> {
    let db = db_path
        .exists()
        .then(|| Database::open(db_path).ok())
        .flatten();
    destinations(
        &Endpoints::current(),
        &read_setup(&noyce_platform::noyce_home(), db.as_ref()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoints() -> Endpoints {
        Endpoints {
            website: "https://noyce.dev".into(),
            releases_repository: "https://github.com/mwahaj36/gnomcode".into(),
            supabase: "https://project.supabase.co".into(),
            relay: "wss://relay.noyce.dev/relay".into(),
        }
    }

    fn state(list: &[Destination], name: &str) -> Use {
        list.iter()
            .find(|destination| destination.name == name)
            .map(|destination| destination.state)
            .expect("destination is listed")
    }

    #[test]
    fn every_destination_noyce_contacts_is_listed() {
        let list = destinations(&endpoints(), &Setup::default());
        let hosts: Vec<&str> = list
            .iter()
            .flat_map(|destination| destination.hosts.iter().map(String::as_str))
            .collect();
        for expected in [
            "noyce.dev",
            "github.com",
            "objects.githubusercontent.com",
            "release-assets.githubusercontent.com",
            "project.supabase.co",
            "relay.noyce.dev",
            "api.anthropic.com",
            "chatgpt.com",
            "raw.githubusercontent.com",
            "api.github.com",
            "gitlab.com or your GitLab host",
            "api.bitbucket.org",
            "your-site.atlassian.net",
            "api.atlassian.com",
            "api.linear.app",
            "slack.com",
            "hooks.slack.com",
            "discord.com",
            "gateway.discord.gg",
        ] {
            assert!(hosts.contains(&expected), "{expected} is missing");
        }
        let bundled = noyce_core::branding::branding().expect("branding");
        assert_eq!(host(&bundled.remote_relay_url), "relay.noyce.dev");
        assert_eq!(host(&bundled.base_url), "noyce.dev");
    }

    #[test]
    fn states_follow_this_install() {
        let off = destinations(&endpoints(), &Setup::default());
        for name in [
            "Update check",
            "Price list",
            "Account",
            "Remote relay",
            "Desktop summary",
            "Slack",
        ] {
            assert_eq!(state(&off, name), Use::Off, "{name}");
        }
        let guests = Setup {
            guests: true,
            ..Setup::default()
        };
        let guests = destinations(&endpoints(), &guests);
        assert_eq!(state(&guests, "Remote relay"), Use::On);
        assert_eq!(state(&guests, "Notification service"), Use::Off);
        // Contacted only when you connect an account, then to renew that sign-in.
        assert_eq!(state(&off, "Sign-in service"), Use::OnRequest);
        let connected = Setup {
            sign_in_service: true,
            ..Setup::default()
        };
        assert_eq!(
            state(&destinations(&endpoints(), &connected), "Sign-in service"),
            Use::On
        );
        let on = destinations(
            &endpoints(),
            &Setup {
                update_check: true,
                signed_in: true,
                remote: true,
                desktop_summary: true,
                claude_limits: true,
                codex_limits: true,
                jira: true,
                ..Setup::default()
            },
        );
        for name in [
            "Update check",
            "Update downloads",
            "Account",
            "Remote relay",
            "Notification service",
            "Desktop summary",
            "Exact Claude limits",
            "Exact Codex limits",
            "Jira",
        ] {
            assert_eq!(state(&on, name), Use::On, "{name}");
        }
        assert_eq!(state(&on, "Usage history backup"), Use::Off);
        assert_eq!(state(&on, "Sign-in sync"), Use::Off);
        // Jake reaches the account, and his projects their Git hosts, only where this computer
        // takes part in him.
        let with_jake = Setup {
            jake_devices: true,
            ..Setup::default()
        };
        let with_jake = destinations(&endpoints(), &with_jake);
        for name in ["Jake in your account", "Jake's projects"] {
            assert_eq!(state(&on, name), Use::Off, "{name}");
            assert_eq!(state(&with_jake, name), Use::On, "{name}");
        }
    }

    #[test]
    fn phone_console_refresh_is_listed_with_same_manifest_note() {
        let list = destinations(&endpoints(), &Setup::default());
        let entry = list
            .iter()
            .find(|d| d.name == "Phone app update check")
            .expect("Phone app update check is listed");
        assert_eq!(entry.hosts, vec!["noyce.dev"]);
        assert!(entry.purpose.contains("noyce.dev"));
        assert_eq!(entry.state, Use::Off);
    }

    #[test]
    fn setup_is_read_from_the_data_folder_and_database() {
        let home = tempfile::tempdir().expect("home");
        let db = Database::open_in_memory().expect("db");
        assert_eq!(
            read_setup(home.path(), Some(&db)),
            Setup {
                update_check: read_setup(home.path(), None).update_check,
                price_list: read_setup(home.path(), None).price_list,
                linear: read_setup(home.path(), None).linear,
                ..Setup::default()
            },
            "a fresh install contacts nothing beyond the update check and the price list"
        );
        let owner = "80000000-0000-0000-0000-000000000008";
        std::fs::write(
            home.path().join("session.json"),
            format!(r#"{{"access_token":"x","user":{{"id":"{owner}"}}}}"#),
        )
        .expect("session");
        let devices = home.path().join("remote-devices").join(owner);
        std::fs::create_dir_all(&devices).expect("devices");
        std::fs::write(devices.join("devices.json"), r#"{"account_access":true}"#)
            .expect("consent");
        std::fs::write(home.path().join("vendor-limits.json"), r#"{"claude":true}"#)
            .expect("limits");
        std::fs::write(home.path().join("bitbucket-forge.json"), "{}").expect("bitbucket");
        std::fs::write(
            home.path().join("credential-sync.json"),
            r#"{"enabled":true}"#,
        )
        .expect("sign-in sync");
        db.set_feature_toggles(&noyce_core::FeatureToggles {
            usage_history_sync_enabled: true,
            ..noyce_core::FeatureToggles::default()
        })
        .expect("toggles");
        db.set_auto_update_enabled(false).expect("updates off");
        let setup = read_setup(home.path(), Some(&db));
        assert!(setup.signed_in && setup.remote && setup.usage_backup);
        assert!(setup.claude_limits && setup.bitbucket && setup.sign_in_sync);
        assert!(!setup.desktop_summary && !setup.update_check && !setup.gitlab && !setup.spotify);

        // Turned off but still withdrawing this computer's key from the account: still on.
        std::fs::write(
            home.path().join("credential-sync.json"),
            r#"{"enabled":false,"published":true}"#,
        )
        .expect("withdrawing");
        assert!(read_setup(home.path(), Some(&db)).sign_in_sync);
        std::fs::write(
            home.path().join("credential-sync.json"),
            r#"{"enabled":false,"published":false}"#,
        )
        .expect("off");
        assert!(!read_setup(home.path(), Some(&db)).sign_in_sync);
        std::fs::write(home.path().join("spotify-credentials.json"), "{}").expect("spotify");
        let setup_with_spotify = read_setup(home.path(), Some(&db));
        assert!(setup_with_spotify.spotify);
        let dests = destinations(&endpoints(), &setup_with_spotify);
        assert_eq!(state(&dests, "Spotify"), Use::On);
    }

    #[test]
    fn jake_is_listed_with_what_he_watches_only_while_he_does() {
        let home = tempfile::tempdir().expect("home");
        let db = Database::open_in_memory().expect("db");
        let mut jake = noyce_core::jake::JakeSettings::default();
        let row = |jake: &noyce_core::jake::JakeSettings| {
            db.jake_set_settings(jake).expect("settings");
            let list = destinations(&endpoints(), &read_setup(home.path(), Some(&db)));
            let row = list.into_iter().find(|it| it.name == "Jake");
            row.expect("listed")
        };
        jake.enabled = true;
        assert_eq!(row(&jake).state, Use::Off, "no source, no connection");
        jake.sources.extend([EventSource::Ci, EventSource::Linear]);
        let on = row(&jake);
        assert_eq!(on.state, Use::On);
        let checks = [
            "api.github.com",
            "gitlab.com or your GitLab server",
            "api.bitbucket.org",
        ];
        assert_eq!(on.hosts[..3], checks);
        assert_eq!(on.hosts[3..], ["api.linear.app"]);
        jake.paused = true;
        assert_eq!(row(&jake).state, Use::Off);
    }

    /// A sign-in made in Settings (no token file, no LINEAR_API_KEY) turns its row on, and the
    /// tracker rows say agents may write there.
    #[test]
    fn a_tracker_sign_in_turns_its_row_on() {
        let home = tempfile::tempdir().expect("home");
        let db = Database::open_in_memory().expect("db");
        let before = read_setup(home.path(), Some(&db));
        assert!(!before.gitlab && !before.bitbucket && !before.jira);
        // A profile of its own: the test secret store is shared between tests.
        let profile = "doctor-network-signin";
        let mut record = noyce_core::profiles::Profile::default_personal("2026-12-18T00:00:00Z");
        record.id = profile.to_owned();
        record.is_default = false;
        db.save_profile(&record).expect("profile");
        for provider in [
            Provider::Gitlab,
            Provider::Bitbucket,
            Provider::Jira,
            Provider::Linear,
        ] {
            crate::connections::connect_for_test(
                &db,
                profile,
                provider,
                &format!("doctor-{}-token", provider.id()),
                "ada",
                None,
            );
        }
        let setup = read_setup(home.path(), Some(&db));
        assert!(setup.gitlab && setup.bitbucket && setup.jira && setup.linear);
        let list = destinations(&endpoints(), &setup);
        for name in ["GitLab", "Bitbucket", "Jira", "Linear"] {
            assert_eq!(state(&list, name), Use::On, "{name}");
        }
        let purpose = |name: &str| {
            list.iter()
                .find(|d| d.name == name)
                .map(|d| d.purpose.to_owned())
                .expect("listed")
        };
        for name in ["GitHub", "GitLab", "Jira", "Linear"] {
            assert!(purpose(name).contains("new"), "{name}: new issues");
        }
        assert!(purpose("SSH hosts").contains("scheduled tasks"));
        assert!(purpose("SSH hosts").contains("sign-in sync"));
        for provider in [
            Provider::Gitlab,
            Provider::Bitbucket,
            Provider::Jira,
            Provider::Linear,
        ] {
            let _ = crate::profiles::delete_profile_secret_with(
                crate::profiles::integration_secrets(),
                profile,
                provider.secret_key(),
            );
        }
    }

    /// The Running page's kubectl and container engine reads can reach a remote cluster or
    /// engine, so they are listed with what is contacted and when.
    #[test]
    fn running_page_clusters_and_container_engines_are_listed() {
        let list = destinations(&endpoints(), &Setup::default());
        let row = |name: &str| {
            list.iter()
                .find(|d| d.name == name)
                .expect("the row is listed")
        };
        let kubernetes = row("Kubernetes cluster");
        assert_eq!(kubernetes.state, Use::OnRequest);
        for words in [
            "kubectl",
            "current context",
            "10 seconds",
            "Running page",
            "SSH",
        ] {
            assert!(kubernetes.purpose.contains(words), "{words}");
        }
        let engines = row("Container engines");
        assert_eq!(engines.state, Use::OnRequest);
        for words in ["DOCKER_HOST", "Podman", "Running page", "Stop"] {
            assert!(engines.purpose.contains(words), "{words}");
        }
    }

    #[test]
    fn spotify_destination_lists_all_art_proxy_hosts_and_daemon_fetch_note() {
        let dests = destinations(&endpoints(), &Setup::default());
        let spotify = dests
            .iter()
            .find(|d| d.name == "Spotify")
            .expect("Spotify destination");
        for host in [
            "accounts.spotify.com",
            "api.spotify.com",
            "i.scdn.co",
            "mosaic.scdn.co",
            "image-cdn-*.spotifycdn.com",
        ] {
            assert!(
                spotify.hosts.iter().any(|h| h == host),
                "missing host {host} in {:?}",
                spotify.hosts
            );
        }
        assert!(spotify.purpose.contains("daemon"));
        assert!(spotify.purpose.contains("album art"));
    }
}
