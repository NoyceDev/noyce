//! Talking to Jake in Slack and Discord, through the bot the person already has there. A place is
//! linked at the computer with a code they send the bot themselves, so nobody else who can write
//! to the bot reaches him.

use super::chat;
use crate::automation::store;
use crate::bot_inbound::{
    Creds, DISCORD_TOKEN_KEY, Endpoints, Inbound, SLACK_APP_TOKEN_KEY, reply_for_profile,
};
use crate::bots::{BotOrigin, ConnectorKind};
use noyce_core::jake::{BriefKind, OutboxState, TalkPlace, ThreadMessage};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::{Database, Error};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// How a bot names the place of a message only the two of them see.
pub(crate) const DIRECT: &str = "a direct message";
/// What was sent there already, newest last.
const SENT_KEY: &str = "jake_sent_to_places";
const KEEP_SENT: usize = 400;
const CODE_LASTS: Duration = Duration::from_secs(10 * 60);
const TRIES: u8 = 5;

struct Code {
    code: String,
    until: Instant,
    tries: u8,
}

/// Codes that wait to be sent, by place.
static CODES: LazyLock<StdMutex<HashMap<String, Code>>> = LazyLock::new(StdMutex::default);

fn codes() -> std::sync::MutexGuard<'static, HashMap<String, Code>> {
    let mut codes = CODES.lock().unwrap_or_else(PoisonError::into_inner);
    codes.retain(|_, it| it.until > Instant::now() && it.tries < TRIES);
    codes
}

const fn name(kind: ConnectorKind) -> Option<&'static str> {
    match kind {
        ConnectorKind::Slack => Some("slack"),
        ConnectorKind::Discord => Some("discord"),
        ConnectorKind::Github | ConnectorKind::Linear => None,
    }
}

/// A code for the person to send their bot in `place`.
pub(super) async fn link(db: &Arc<Mutex<Database>>, place: &str) -> Result<String, String> {
    let ready = match place {
        "slack" => {
            let creds = saved(db, ConnectorKind::Slack).await;
            creds.slack_app.is_some() && creds.slack_bot.is_some()
        }
        "discord" => saved(db, ConnectorKind::Discord).await.discord.is_some(),
        _ => return Err("Jake can be in Slack and in Discord.".to_owned()),
    };
    if !ready {
        let named = if place == "slack" { "Slack" } else { "Discord" };
        return Err(format!(
            "Noyce has no {named} bot yet. Set one up in Settings > {named} first."
        ));
    }
    code(place)
}

fn code(place: &str) -> Result<String, String> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|_| "Noyce could not make a code.".to_owned())?;
    let code = format!("{:06}", u64::from_le_bytes(bytes) % 1_000_000);
    codes().insert(
        place.to_owned(),
        Code {
            code: code.clone(),
            until: Instant::now() + CODE_LASTS,
            tries: 0,
        },
    );
    Ok(code)
}

/// The bots that have to listen for him, whatever else they do.
pub(crate) fn listens(db: &Database) -> Vec<ConnectorKind> {
    let places = db.jake_settings().map(|it| it.talks_in).unwrap_or_default();
    let waiting = codes();
    [ConnectorKind::Slack, ConnectorKind::Discord]
        .into_iter()
        .filter(|kind| {
            name(*kind).is_some_and(|it| {
                places.iter().any(|at| at.place == it) || waiting.contains_key(it)
            })
        })
        .collect()
}

/// Takes a message that is for him. False when it is for the bots.
pub(crate) async fn receive(
    db: &Arc<Mutex<Database>>,
    profile: &str,
    endpoints: &Endpoints,
    creds: &Creds,
    it: &Inbound,
) -> Result<bool, String> {
    let Some(place) = name(it.kind) else {
        return Ok(false);
    };
    if profile != DEFAULT_PROFILE_ID || it.origin.place_label != DIRECT {
        return Ok(false);
    }
    let here = TalkPlace {
        place: place.to_owned(),
        user: it.origin.user_id.clone(),
        channel: it.origin.place.clone(),
    };
    if let Some(code) = said_code(&it.text)
        && let Some(right) = try_code(place, code)
    {
        let said = if right {
            let linked = here.clone();
            store(db, move |db| {
                let mut settings = db.jake_settings()?;
                settings.talks_in.retain(|it| it.place != linked.place);
                settings.talks_in.push(linked);
                db.jake_set_settings(&settings)?;
                // Only what he says from now on.
                let old = lately(db, false)?.into_iter().map(|it| it.id).collect();
                save_sent(db, &here.place, old)
            })
            .await?;
            crate::changes::notify(&["jake"], Vec::new());
            "Got it, it\u{2019}s you. Text me here whenever you like."
        } else {
            "That is not the code. Look at it again in Noyce."
        };
        say(endpoints, creds, it.kind, &it.origin.place, said).await?;
        return Ok(true);
    }
    let settings = store(db, Database::jake_settings).await?;
    if !settings.talks_in.contains(&here) {
        return Ok(false);
    }
    let id: String = it
        .event_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    chat::say(db, &id, &it.text, None).await?;
    Ok(true)
}

/// `jake 123456`, or only the number.
fn said_code(text: &str) -> Option<&str> {
    let text = text.trim();
    let first = text.split_whitespace().next()?;
    let rest = if first.eq_ignore_ascii_case("jake") {
        text[first.len()..].trim()
    } else {
        text
    };
    (rest.len() == 6 && rest.bytes().all(|it| it.is_ascii_digit())).then_some(rest)
}

/// Whether it is the code for this place. `None` when none is waited for.
fn try_code(place: &str, said: &str) -> Option<bool> {
    let mut codes = codes();
    let it = codes.get_mut(place)?;
    let right = it.code == said;
    it.tries += 1;
    if right {
        codes.remove(place);
    }
    Some(right)
}

async fn say(
    endpoints: &Endpoints,
    creds: &Creds,
    kind: ConnectorKind,
    channel: &str,
    text: &str,
) -> Result<(), String> {
    let origin = BotOrigin {
        place: channel.to_owned(),
        place_label: DIRECT.to_owned(),
        // In the conversation itself, not in a thread under one message.
        thread: match kind {
            ConnectorKind::Discord => channel.to_owned(),
            _ => String::new(),
        },
        user_id: String::new(),
        user_name: String::new(),
    };
    let profile = DEFAULT_PROFILE_ID;
    // Slack shows the name of the app, Discord that of the bot.
    let sent = reply_for_profile(profile, endpoints, creds, kind, &origin, "", text, None);
    sent.await.map(|_| ())
}

/// Brings what he says to the places, for as long as Noyce runs.
pub(super) async fn serve(db: Arc<Mutex<Database>>) {
    loop {
        let linked = store(&db, |db| Ok(db.jake_settings()?.talks_in)).await;
        let linked = linked.unwrap_or_default();
        // An answer is there within seconds; without a place this reads one setting.
        let wait = if linked.is_empty() { 15 } else { 3 };
        for it in linked {
            if let Err(error) = bring(&db, &Endpoints::default(), &it, None).await {
                tracing::warn!("Jake could not say something in {}: {error}", it.place);
            }
        }
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

/// Sends what is new to one place.
async fn bring(
    db: &Arc<Mutex<Database>>,
    endpoints: &Endpoints,
    to: &TalkPlace,
    creds: Option<Creds>,
) -> Result<(), String> {
    let kind = match to.place.as_str() {
        "slack" => ConnectorKind::Slack,
        _ => ConnectorKind::Discord,
    };
    // Another computer runs this bot.
    if !crate::bot_lease::may_reply(DEFAULT_PROFILE_ID, kind) {
        return Ok(());
    }
    let chat = store(db, Database::jake_chat).await?;
    let busy = chat::is_busy(db, chat.as_ref()).await;
    let place = to.place.clone();
    let (mut sent, new) = store(db, move |db| {
        let sent = sent(db, &place)?;
        let mut new = lately(db, busy)?;
        new.retain(|it| !sent.contains(&it.id));
        new.retain_mut(|it| match (it.mine, it.error.take()) {
            (false, _) => true,
            // Why there is no answer to what they wrote there.
            (true, Some(why)) if it.id.starts_with(&place) => {
                it.text = why;
                true
            }
            _ => false,
        });
        for it in &mut new {
            add_drafts(db, it)?;
        }
        Ok((sent, new))
    })
    .await?;
    if new.is_empty() {
        return Ok(());
    }
    let creds = match creds {
        Some(creds) => creds,
        None => saved(db, kind).await,
    };
    for it in new {
        say(endpoints, &creds, kind, &to.channel, &it.text).await?;
        sent.push(it.id);
        let (place, sent) = (to.place.clone(), sent.clone());
        store(db, move |db| save_sent(db, &place, sent)).await?;
    }
    Ok(())
}

/// The bot's sign-in, and nothing else of the person's.
async fn saved(db: &Arc<Mutex<Database>>, kind: ConnectorKind) -> Creds {
    let load = |key| crate::bot_inbound::load_profile_secret_async(DEFAULT_PROFILE_ID, key);
    let mut creds = Creds::default();
    if kind == ConnectorKind::Discord {
        creds.discord = load(DISCORD_TOKEN_KEY).await;
        return creds;
    }
    let mode = store(db, |db| {
        db.get_slack_settings_for_profile(DEFAULT_PROFILE_ID)
    })
    .await;
    if mode.is_ok_and(|it| it.mode == noyce_store::SlackMode::BotToken) {
        creds.slack_bot = load(crate::slack::SLACK_SECRET_KEY).await;
        creds.slack_app = load(SLACK_APP_TOKEN_KEY).await;
    }
    creds
}

/// The last day of the conversation. Older news is no news there.
fn lately(db: &Database, busy: bool) -> Result<Vec<ThreadMessage>, Error> {
    let from = chrono::Utc::now() - chrono::Duration::days(1);
    Ok(chat::read_from(db, busy, from)?.0)
}

fn sent(db: &Database, place: &str) -> Result<Vec<String>, Error> {
    let kept = db.conn_query_pref(&format!("{SENT_KEY}_{place}"))?;
    Ok(kept
        .and_then(|it| serde_json::from_str(&it).ok())
        .unwrap_or_default())
}

fn save_sent(db: &Database, place: &str, mut ids: Vec<String>) -> Result<(), Error> {
    ids.drain(..ids.len().saturating_sub(KEEP_SENT));
    db.conn_execute_pref(
        &format!("{SENT_KEY}_{place}"),
        &serde_json::to_string(&ids)?,
    )
}

/// There are no cards there, so what waits for a yes is written out in full.
fn add_drafts(db: &Database, it: &mut ThreadMessage) -> Result<(), Error> {
    use std::fmt::Write as _;
    let (Some(task), Some(BriefKind::DraftReady)) =
        (&it.task_id, it.about.as_deref().and_then(BriefKind::parse))
    else {
        return Ok(());
    };
    let drafts = db.jake_outbox(task)?;
    let mut drafts = drafts
        .iter()
        .filter(|it| it.state == OutboxState::Draft)
        .peekable();
    if drafts.peek().is_none() {
        return Ok(());
    }
    for draft in drafts {
        let _ = write!(it.text, "\n\n---\n{}", draft.body.trim());
    }
    it.text
        .push_str("\n\n---\nWrite \u{201c}send it\u{201d} and this goes out as it is.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot_inbound::tests::SERIAL;

    fn dm(user: &str, id: &str, text: &str) -> Inbound {
        let mut it = Inbound {
            kind: ConnectorKind::Slack,
            event_id: format!("slack:D1:{id}"),
            origin: BotOrigin {
                user_id: user.to_owned(),
                user_name: String::new(),
                place: "D1".to_owned(),
                place_label: DIRECT.to_owned(),
                thread: id.to_owned(),
            },
            text: text.to_owned(),
            bot_hint: None,
            posted_at: None,
            caught_up: false,
        };
        if user != "U1" {
            it.origin.place = format!("D-{user}");
        }
        it
    }

    struct There {
        db: Arc<Mutex<Database>>,
        endpoints: Endpoints,
        log: Arc<StdMutex<Vec<String>>>,
    }

    impl There {
        fn new() -> Self {
            CODES.lock().unwrap().clear();
            let log = Arc::new(StdMutex::new(Vec::new()));
            Self {
                db: Arc::new(Mutex::new(Database::open_in_memory().unwrap())),
                endpoints: Endpoints {
                    dry_run: Some(log.clone()),
                    ..Endpoints::default()
                },
                log,
            }
        }

        async fn gets(&self, it: Inbound) -> bool {
            let creds = Creds::default();
            receive(&self.db, DEFAULT_PROFILE_ID, &self.endpoints, &creds, &it)
                .await
                .unwrap()
        }

        async fn brings(&self) {
            let settings = self.db.lock().await.jake_settings().unwrap();
            for to in settings.talks_in {
                bring(&self.db, &self.endpoints, &to, Some(Creds::default()))
                    .await
                    .unwrap();
            }
        }

        async fn mine(&self) -> Vec<String> {
            let db = self.db.lock().await;
            let all = db.jake_messages(chrono::DateTime::UNIX_EPOCH).unwrap();
            all.into_iter()
                .filter(|it| it.mine)
                .map(|it| it.text)
                .collect()
        }

        fn said(&self) -> Vec<String> {
            std::mem::take(&mut *self.log.lock().unwrap())
        }
    }

    #[tokio::test]
    async fn only_who_sent_the_code_reaches_him_and_only_in_that_conversation() {
        let _one = SERIAL.lock().await;
        let at = There::new();
        assert!(!at.gets(dm("U1", "1", "hi")).await, "off until linked");
        assert!(listens(&*at.db.lock().await).is_empty());
        let right = code("slack").unwrap();
        assert_eq!(listens(&*at.db.lock().await), [ConnectorKind::Slack]);
        let wrong = if right == "000000" {
            "000001"
        } else {
            "000000"
        };
        assert!(at.gets(dm("U2", "2", wrong)).await);
        assert!(at.said()[0].contains("not the code"));
        assert!(at.gets(dm("U1", "3", &format!("jake {right}"))).await);
        assert!(at.said()[0].contains("it\u{2019}s you"));
        assert!(!at.gets(dm("U2", "4", &right)).await, "a code works once");

        assert!(at.gets(dm("U1", "5", "What is on today?")).await);
        assert!(!at.gets(dm("U2", "6", "What is on today?")).await);
        let mut channel = dm("U1", "7", "In front of everyone");
        channel.origin.place_label = "#eng".to_owned();
        assert!(!at.gets(channel).await);
        // The same message again, as after a reconnect.
        assert!(at.gets(dm("U1", "5", "What is on today?")).await);
        assert_eq!(at.mine().await, ["What is on today?"]);
    }

    #[tokio::test]
    async fn guessing_ends_after_a_few_tries() {
        let _one = SERIAL.lock().await;
        let at = There::new();
        let right = code("slack").unwrap();
        let wrong = if right == "000000" {
            "000001"
        } else {
            "000000"
        };
        for _ in 0..TRIES {
            assert!(at.gets(dm("U2", "1", wrong)).await);
        }
        assert!(!at.gets(dm("U2", "2", &right)).await);
        assert!(
            at.db
                .lock()
                .await
                .jake_settings()
                .unwrap()
                .talks_in
                .is_empty()
        );
    }

    #[tokio::test]
    async fn what_he_says_arrives_once_with_what_waits_for_a_yes_in_full() {
        let _one = SERIAL.lock().await;
        let at = There::new();
        let now = chrono::Utc::now();
        let remind = async |id: &str, text: &str| {
            let db = at.db.lock().await;
            db.jake_add_own(id, noyce_core::jake::REMINDER, text, now)
                .unwrap();
        };
        remind("r1", "Before the link").await;
        let right = code("slack").unwrap();
        at.gets(dm("U1", "1", &right)).await;
        at.said();
        remind("r2", "Call the bank").await;
        at.brings().await;
        at.brings().await;
        let said = at.said();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("Call the bank"));

        let body = {
            let db = at.db.lock().await;
            super::super::tools_tests::drafted(&db, "NOY-1");
            let body = "Fixes the cart total.\n\nChecked with the tests.";
            db.jake_add_outbox(&noyce_store::OutboxRow {
                id: "o1".into(),
                task_id: "NOY-1".into(),
                seq: 0,
                kind: noyce_core::jake::TrustedAction::PrReady,
                target: "acme/shop".into(),
                body: body.into(),
                state: OutboxState::Draft,
                commit: None,
                external_ref: None,
                error: None,
                created_at: now,
                approved_at: None,
                published_at: None,
            })
            .unwrap();
            body
        };
        let mut it = ThreadMessage {
            text: "Done.".to_owned(),
            about: Some(BriefKind::DraftReady.as_str().to_owned()),
            task_id: Some("NOY-1".to_owned()),
            ..ThreadMessage::default()
        };
        add_drafts(&*at.db.lock().await, &mut it).unwrap();
        assert!(
            it.text.contains(body) && it.text.contains("send it"),
            "{}",
            it.text
        );
    }
}
