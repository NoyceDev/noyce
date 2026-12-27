//! What a phone needs to show Jake from the account while every computer is off. It has his rows
//! and no rules, so what takes a rule or his words is worked out here and goes along in the row.

use chrono::{DateTime, Utc};
use noyce_store::{Database, Error};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// Adds to `rows`, as [`Database::jake_rows`] gives them, before they are sealed as items:
/// - to a `jake_message` the person is not shown: `shown`, which is false;
/// - to a `jake_brief_item`: `said`, the message he makes of it. Null when he says it together with
///   another one, or it is gone from the conversation;
/// - to a `jake_task` with several steps: `rows`, what is listed under it.
///
/// None of these is a column: a computer that takes the row back leaves them out.
///
/// # Errors
/// Returns [`Error`] if a query fails.
pub(super) fn ready(db: &Database, rows: &mut BTreeMap<String, Value>) -> Result<(), Error> {
    let (thread, _) = super::chat::read_from(db, false, DateTime::<Utc>::UNIX_EPOCH)?;
    let thread: HashMap<&str, _> = thread.iter().map(|it| (it.id.as_str(), it)).collect();
    let mut steps = HashMap::new();
    for task in db.jake_tasks(false)? {
        let shown = super::steps::shown(db, &task, &db.jake_steps(&task.id)?);
        steps.insert(task.id, shown);
    }
    for (key, row) in rows {
        let (Some((table, id)), Value::Object(row)) = (key.split_once('/'), row) else {
            continue;
        };
        match table {
            "jake_message" if !thread.contains_key(id) => {
                row.insert("shown".to_owned(), false.into());
            }
            "jake_brief_item" => {
                let said = thread.get(format!("news-{id}").as_str()).map(|it| {
                    let mut said = json!({
                        "text": it.text,
                        "at": it.at,
                        "task_id": it.task_id,
                        "chat_id": it.chat_id,
                        "link": it.link,
                        "several": it.several,
                    });
                    // Only for a chat that is not where he is.
                    if let Some(on) = &it.chat_on {
                        said["chat_on"] = json!(on);
                    }
                    said
                });
                row.insert("said".to_owned(), said.into());
            }
            "jake_task" => {
                if let Some(list) = steps.remove(id).filter(|it| !it.is_empty()) {
                    row.insert("rows".to_owned(), list.into());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The web tests show a phone these rows (web/test/jake-items.test.mjs).
    #[test]
    fn a_phone_gets_his_words_and_what_he_hides_with_the_rows() {
        let file = include_str!("../../../../fixtures/jake/items-v1.json");
        let file: BTreeMap<String, Value> = serde_json::from_str(file).unwrap();
        let db = Database::open_in_memory().unwrap();
        let mut settings = db.jake_settings().unwrap();
        settings.cleared_at = Some("2026-12-01T00:00:00Z".parse().unwrap());
        db.jake_set_settings(&settings).unwrap();
        for (key, row) in &file {
            db.jake_put_row(key, row.as_object().unwrap()).unwrap();
        }
        let mut now = db.jake_rows().unwrap();
        let columns = now.clone();
        ready(&db, &mut now).unwrap();
        assert_eq!(
            file,
            now,
            "ready differently:\n{}",
            serde_json::to_string_pretty(&now).unwrap()
        );
        // What was added is no part of him: it does not come back from a computer that takes it.
        for (key, row) in &now {
            db.jake_put_row(key, row.as_object().unwrap()).unwrap();
        }
        assert_eq!(db.jake_rows().unwrap(), columns);
    }
}
