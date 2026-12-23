//! Tells the person that Jake wrote, when they are not looking at his chat.

use super::{chat, hop};
use crate::automation::store;
use chrono::{DateTime, Local, Utc};
use noyce_core::jake::{BriefKind, MORNING, REMINDER, ThreadMessage};
use noyce_core::notifications::{excerpt, sanitize_push_id};
use noyce_store::{Database, JAKE};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// How often he is looked at, here and when he works on another computer.
const LOOK: Duration = Duration::from_secs(5);
const LOOK_AWAY: Duration = Duration::from_secs(30);
/// A message on the screen is read within this.
const UNREAD: chrono::Duration = chrono::Duration::seconds(8);
/// Older than this it is no news: Noyce was closed, or he was not to be heard.
const OLD: chrono::Duration = chrono::Duration::hours(12);

/// What has a notification of its own, and "On it": nothing waits for the person then.
const SILENT: [&str; 4] = [
    REMINDER,
    MORNING,
    BriefKind::Working.as_str(),
    BriefKind::QuotaReset.as_str(),
];

/// Looks for as long as Noyce runs.
pub(super) async fn serve(db: Arc<Mutex<Database>>) {
    loop {
        tokio::time::sleep(if hop::here() { LOOK } else { LOOK_AWAY }).await;
        if let Err(why) = look(&db).await {
            tracing::debug!("Jake's messages could not be looked at: {why}");
        }
    }
}

async fn look(db: &Arc<Mutex<Database>>) -> Result<(), String> {
    let from = store(db, |db| {
        let read = db.jake_read_until()?;
        if read.is_none() {
            db.jake_read(Utc::now())?;
        }
        let settings = db.get_notification_settings()?;
        let may = settings.jake && !settings.is_quiet(Local::now().time());
        Ok(read.filter(|_| may))
    });
    let Some(from) = from.await? else {
        return Ok(());
    };
    let asked = json!({"type": "jake", "op": "thread", "since": from});
    let (messages, typing) = match hop::elsewhere(db, &asked, false).await {
        Some(reply) => {
            let mut reply = reply?;
            let messages = serde_json::from_value(reply["messages"].take());
            let messages: Vec<ThreadMessage> = messages.map_err(|error| error.to_string())?;
            (messages, reply["typing"] == true)
        }
        None => {
            let read = store(db, move |db| {
                Ok((chat::read_from(db, false, from)?.0, db.jake_chat()?))
            });
            let (messages, his) = read.await?;
            // Most of the time there is nothing, and nobody has to be asked.
            let typing = unread(&messages, from, Utc::now()).is_some()
                && chat::is_busy(db, his.as_ref()).await;
            (messages, typing)
        }
    };
    // What he says on the way ("On it") is no news before he is done.
    let Some((id, text, at)) = unread(&messages, from, Utc::now()).filter(|_| !typing) else {
        return Ok(());
    };
    store(db, move |db| {
        // The person may have looked meanwhile.
        if db.jake_read_until()?.is_some_and(|read| read < at) {
            let id = sanitize_push_id(&format!("jake-said:{id}"));
            db.automation_notice(&id, JAKE, &text)?;
            db.jake_read(at)?;
        }
        Ok(())
    })
    .await
}

/// What he wrote after `read`, once he wrote nothing more for a moment: the id and time of the
/// last message, and the start of all of them.
fn unread(
    messages: &[ThreadMessage],
    read: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<(String, String, DateTime<Utc>)> {
    let news = messages.iter().filter(|it| {
        !it.mine
            && it.at > read
            && now - it.at < OLD
            && !SILENT.contains(&it.about.as_deref().unwrap_or_default())
    });
    let news: Vec<&ThreadMessage> = news.collect();
    let last = news.last().filter(|it| now - it.at >= UNREAD)?;
    let texts: Vec<&str> = news.iter().map(|it| it.text.as_str()).collect();
    Some((last.id.clone(), excerpt(&texts.join("\n")), last.at))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(id: &str, text: &str, about: Option<&str>, at: DateTime<Utc>) -> ThreadMessage {
        ThreadMessage {
            id: id.into(),
            text: text.into(),
            about: about.map(Into::into),
            at,
            ..ThreadMessage::default()
        }
    }

    #[test]
    fn several_messages_are_one_notification_and_small_news_is_none() {
        let now = Utc::now();
        let ago = |seconds| now - chrono::Duration::seconds(seconds);
        let mut all = vec![
            said("old", "Seen.", None, ago(90)),
            said("a", "Your build is red.", Some("ci_red"), ago(40)),
            said("w", "Codex began.", Some("working"), ago(30)),
            said("b", "**Sam** waits for your review.", None, ago(20)),
        ];
        let (id, text, at) = unread(&all, ago(60), now).unwrap();
        assert_eq!((id.as_str(), at), ("b", ago(20)));
        assert_eq!(text, "Your build is red. Sam waits for your review.");
        assert!(unread(&all, ago(20), now).is_none());
        // He is not done writing.
        all.push(said("c", "And", None, ago(2)));
        assert!(unread(&all, ago(60), now).is_none());
    }

    /// The person starts a ticket and goes away: they hear when he needs them or is done.
    #[test]
    fn a_task_left_alone_calls_when_it_needs_the_person() {
        let now = Utc::now();
        let at = now - chrono::Duration::seconds(30);
        let calls = |kind: BriefKind| {
            let news = [said("t", "News", Some(kind.as_str()), at)];
            unread(&news, now - chrono::Duration::minutes(5), now).is_some()
        };
        for kind in [
            BriefKind::ApprovalWaiting,
            BriefKind::DraftReady,
            BriefKind::Sent,
            BriefKind::CiRed,
            BriefKind::MergeConflict,
            BriefKind::RunFailed,
            BriefKind::DayCapReached,
        ] {
            assert!(calls(kind), "{kind:?}");
        }
        assert!(!calls(BriefKind::Working));
    }

    #[tokio::test]
    async fn he_notifies_once_and_not_about_what_was_seen() {
        let db = Database::open_in_memory().unwrap();
        let ago = |seconds| Utc::now() - chrono::Duration::seconds(seconds);
        db.jake_read(ago(60)).unwrap();
        db.jake_add_own("m1", "note", "The deploy is through.", ago(30))
            .unwrap();
        let db = Arc::new(Mutex::new(db));
        look(&db).await.unwrap();
        look(&db).await.unwrap();
        let told = db.lock().await.claim_automation_notices().unwrap();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0].title, "Jake");
        assert_eq!(told[0].conversation_id, JAKE);
        assert_eq!(told[0].message, "The deploy is through.");

        db.lock()
            .await
            .jake_add_own("m2", "note", "Seen already.", ago(20))
            .unwrap();
        let seen = json!({"type": "jake", "op": "seen", "at": Utc::now()});
        crate::remote::dispatch(&db, seen).await;
        look(&db).await.unwrap();
        assert!(
            db.lock()
                .await
                .claim_automation_notices()
                .unwrap()
                .is_empty()
        );
    }
}
