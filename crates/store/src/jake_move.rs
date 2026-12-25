//! Jake's rows as they move from one machine of the person to another. Only one machine writes at
//! a time, so the others keep an exact copy, ids included.

use crate::{Database, Error};
use noyce_core::jake::SAID;
use noyce_core::jake::vault::Seen;
use rusqlite::Connection;
use rusqlite::types::{Value as Sql, ValueRef};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Every table of Jake's that moves, and what names a row in it. The sessions of his agents are
/// not among them: they belong to the machine they run on.
const TABLES: [(&str, &[&str]); 12] = [
    ("jake_event", &["id"]),
    ("jake_cursor", &["source"]),
    ("jake_brief_item", &["id"]),
    ("jake_task", &["id"]),
    ("jake_step", &["id"]),
    ("jake_outbox", &["id"]),
    ("jake_message", &["id"]),
    ("jake_list_item", &["id"]),
    ("jake_reminder", &["id"]),
    ("jake_reply", &["message_id"]),
    ("jake_reaction", &["message_id", "mine"]),
    ("jake_star", &["message_id"]),
];

/// One item of Jake's in the person's account, as this computer knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JakeItem {
    /// Its plain name, or `?` and what the account calls it when nobody here can know that.
    pub name: String,
    /// What the account calls it.
    pub hashed: String,
    /// What this computer remembers of it, so an older copy is noticed.
    pub seen: Seen,
    /// Of the value the account has. `None` when it is deleted there, or not understood here.
    pub print: Option<String>,
    /// The item as the account has it, sealed, when it has no other place on this computer. It is
    /// opened only in memory: a sign-in can be among them, and copies of the database are made.
    pub sealed: Option<Vec<u8>>,
    /// How its content is written.
    pub format: u32,
    /// What a newer Noyce wrote into it and this one does not know, as a JSON object. It goes
    /// back into the next version, so two versions of Noyce together lose nothing.
    pub more: Option<String>,
}

/// Applies schema v34: what this computer knows of Jake's items in the account.
pub(crate) fn migrate_v34(conn: &Connection) -> Result<(), Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS jake_item (
             name TEXT PRIMARY KEY,
             hashed TEXT NOT NULL UNIQUE,
             seen TEXT NOT NULL,
             print TEXT,
             sealed BLOB,
             format INTEGER NOT NULL,
             more TEXT
         );
         INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (34, datetime('now'));",
    )?;
    Ok(())
}

fn table(name: &str) -> Result<(&'static str, &'static [&'static str]), Error> {
    let found = TABLES.iter().find(|it| it.0 == name);
    let unknown = || Error::InvalidInput(format!("{name} is no table of Jake's"));
    found.copied().ok_or_else(unknown)
}

fn to_sql(value: &Value) -> Sql {
    match value {
        Value::Null => Sql::Null,
        Value::Bool(it) => Sql::Integer(i64::from(*it)),
        Value::Number(it) => match it.as_i64() {
            Some(it) => Sql::Integer(it),
            None => Sql::Real(it.as_f64().unwrap_or_default()),
        },
        Value::String(it) => Sql::Text(it.clone()),
        other => Sql::Text(other.to_string()),
    }
}

impl Database {
    /// All of Jake's rows, by `table/key`. What he said is left out: it is read with
    /// [`Database::jake_said`] where he said it, and is a message everywhere else.
    ///
    /// # Errors
    /// Returns [`Error`] if a query fails.
    pub fn jake_rows(&self) -> Result<BTreeMap<String, Value>, Error> {
        let mut all = BTreeMap::new();
        for (table, key) in TABLES {
            let mut query = self
                .conn
                .prepare_cached(&format!("SELECT * FROM {table}"))?;
            let names: Vec<String> = query.column_names().iter().map(|&it| it.into()).collect();
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                let mut out = Map::new();
                for (at, name) in names.iter().enumerate() {
                    let value = match row.get_ref(at)? {
                        ValueRef::Integer(it) => it.into(),
                        ValueRef::Real(it) => it.into(),
                        ValueRef::Text(it) => String::from_utf8_lossy(it).into(),
                        ValueRef::Null | ValueRef::Blob(_) => Value::Null,
                    };
                    out.insert(name.clone(), value);
                }
                if out.get("about").and_then(Value::as_str) == Some(SAID) {
                    continue;
                }
                let part = |it: &&str| match &out[*it] {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                let key: Vec<String> = key.iter().map(part).collect();
                all.insert(format!("{table}/{}", key.join("/")), Value::Object(out));
            }
        }
        Ok(all)
    }

    /// Makes one row as it is on the other machine. Answers what is in it that this Noyce has no
    /// column for.
    ///
    /// # Errors
    /// Returns [`Error`] if `key` names no row of Jake's, or persistence fails.
    pub fn jake_put_row(
        &self,
        key: &str,
        row: &Map<String, Value>,
    ) -> Result<Map<String, Value>, Error> {
        let (table, _) = table(key.split('/').next().unwrap_or_default())?;
        let known = self
            .conn
            .prepare_cached(&format!("SELECT * FROM {table} LIMIT 0"))?;
        // Names come from the table, never from the other machine.
        let names: Vec<&str> = known.column_names();
        let values = names
            .iter()
            .map(|it| row.get(*it).map_or(Sql::Null, to_sql));
        let marks = vec!["?"; names.len()].join(", ");
        self.conn.execute(
            &format!(
                "INSERT OR REPLACE INTO {table} ({}) VALUES ({marks})",
                names.join(", ")
            ),
            rusqlite::params_from_iter(values),
        )?;
        let unknown = row.iter().filter(|it| !names.contains(&it.0.as_str()));
        Ok(unknown.map(|(key, it)| (key.clone(), it.clone())).collect())
    }

    /// What this computer knows of Jake's items in the account.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_items(&self) -> Result<Vec<JakeItem>, Error> {
        let mut query = self
            .conn
            .prepare("SELECT name, hashed, seen, print, sealed, format, more FROM jake_item")?;
        let mut rows = query.query([])?;
        let mut all = Vec::new();
        while let Some(row) = rows.next()? {
            all.push(JakeItem {
                name: row.get(0)?,
                hashed: row.get(1)?,
                seen: serde_json::from_str(&row.get::<_, String>(2)?)?,
                print: row.get(3)?,
                sealed: row.get(4)?,
                format: row.get(5)?,
                more: row.get(6)?,
            });
        }
        Ok(all)
    }

    /// Remembers an item, in place of what was known of it.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_keep_item(&self, item: &JakeItem) -> Result<(), Error> {
        self.conn.execute(
            "DELETE FROM jake_item WHERE hashed = ?1 AND name <> ?2",
            [&item.hashed, &item.name],
        )?;
        self.conn.execute(
            "INSERT OR REPLACE INTO jake_item(name, hashed, seen, print, sealed, format, more)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            rusqlite::params![
                item.name,
                item.hashed,
                serde_json::to_string(&item.seen)?,
                item.print,
                item.sealed,
                item.format,
                item.more,
            ],
        )?;
        Ok(())
    }

    /// Forgets one item, or with `None` all of them.
    ///
    /// # Errors
    /// Returns [`Error`] if the change fails.
    pub fn jake_forget_item(&self, name: Option<&str>) -> Result<(), Error> {
        self.conn.execute(
            "DELETE FROM jake_item WHERE ?1 IS NULL OR name = ?1",
            [name],
        )?;
        Ok(())
    }

    /// Whether `key` names a row in a table of Jake's that this Noyce has.
    #[must_use]
    pub fn jake_has_row(key: &str) -> bool {
        key.split_once('/').is_some_and(|it| table(it.0).is_ok())
    }

    /// Removes a row that is gone on the other machine. Answers how many there were.
    ///
    /// # Errors
    /// Returns [`Error`] if `key` names no row of Jake's, or the change fails.
    pub fn jake_drop_row(&self, key: &str) -> Result<usize, Error> {
        let (name, key) = key.split_once('/').unwrap_or((key, ""));
        let (table, columns) = table(name)?;
        let is = columns.join(" || '/' || ");
        let sql = format!("DELETE FROM {table} WHERE {is} = ?1");
        Ok(self.conn.execute(&sql, [key])?)
    }

    /// Makes the chats he had on this machine ordinary ones, so nothing in them is his any more.
    ///
    /// # Errors
    /// Returns [`Error`] if the change fails.
    pub fn jake_forget_chats(&self) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM jake_session WHERE kind = 'chat'", [])?;
        Ok(())
    }

    /// Forgets something he said on another machine.
    ///
    /// # Errors
    /// Returns [`Error`] if the change fails.
    pub fn jake_unsay(&self, id: &str) -> Result<(), Error> {
        let sql = "DELETE FROM jake_message WHERE id = ?1 AND about = ?2";
        self.conn.execute(sql, [id, SAID])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn a_copy_has_the_same_rows_and_loses_what_is_gone() {
        let here = Database::open_in_memory().unwrap();
        let there = Database::open_in_memory().unwrap();
        let now = Utc::now();
        here.jake_add_message("m1", "Buy \"milk\"", now).unwrap();
        here.jake_react("m1", true, Some("+"), now).unwrap();
        here.jake_react("m1", false, Some("-"), now).unwrap();
        here.jake_list_add("shopping", "milk", now).unwrap();
        here.jake_add_own("s1", SAID, "Sure.", now).unwrap();
        let rows = here.jake_rows().unwrap();
        assert_eq!(rows.len(), 4, "what he said moves on its own: {rows:?}");
        let copy = |rows: &BTreeMap<String, Value>| {
            for (key, row) in rows {
                there.jake_put_row(key, row.as_object().unwrap()).unwrap();
            }
        };
        copy(&rows);
        copy(&rows);
        assert_eq!(there.jake_rows().unwrap(), rows);
        there.jake_drop_row("jake_reaction/m1/0").unwrap();
        there.jake_drop_row("jake_list_item/1").unwrap();
        let left = there.jake_rows().unwrap();
        assert_eq!(
            left.keys().map(String::as_str).collect::<Vec<_>>(),
            ["jake_message/m1", "jake_reaction/m1/1"]
        );
        assert!(there.jake_put_row("session/1", &Map::new()).is_err());
        assert!(there.jake_drop_row("chat_event/1").is_err());
        here.jake_unsay("m1").unwrap();
        here.jake_unsay("s1").unwrap();
        assert!(here.jake_message_exists("m1").unwrap());
        assert!(!here.jake_message_exists("s1").unwrap());
    }

    #[test]
    fn what_a_newer_noyce_wrote_is_handed_back() {
        let db = Database::open_in_memory().unwrap();
        db.jake_add_message("m1", "Hi", Utc::now()).unwrap();
        let mut row = db.jake_rows().unwrap()["jake_message/m1"].clone();
        row["mood"] = "later".into();
        let left = db
            .jake_put_row("jake_message/m1", row.as_object().unwrap())
            .unwrap();
        assert_eq!(Value::Object(left), serde_json::json!({"mood": "later"}));
    }

    #[test]
    fn items_are_remembered_by_both_of_their_names() {
        let db = Database::open_in_memory().unwrap();
        let item = |name: &str, hashed: &str, version| JakeItem {
            name: name.into(),
            hashed: hashed.into(),
            seen: Seen {
                version,
                generation: 1,
                digest: "d".into(),
                understood: true,
            },
            print: None,
            sealed: None,
            format: 1,
            more: None,
        };
        // Its name was not known at first.
        db.jake_keep_item(&item("?aa", "aa", 1)).unwrap();
        db.jake_keep_item(&item("settings", "aa", 2)).unwrap();
        db.jake_keep_item(&item("projects", "bb", 1)).unwrap();
        let names = |db: &Database| {
            let all = db.jake_items().unwrap();
            all.into_iter()
                .map(|it| (it.name, it.seen.version))
                .collect::<Vec<_>>()
        };
        let mut all = names(&db);
        all.sort();
        assert_eq!(all, [("projects".into(), 1), ("settings".into(), 2)]);
        db.jake_forget_item(Some("projects")).unwrap();
        assert_eq!(names(&db), [("settings".into(), 2)]);
        db.jake_forget_item(None).unwrap();
        assert!(names(&db).is_empty());
    }

    #[test]
    fn every_table_of_his_moves_or_is_left_on_purpose() {
        let db = Database::open_in_memory().unwrap();
        let mut query = db
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'jake!_%' ESCAPE '!'")
            .unwrap();
        let names = query.query_map([], |row| row.get::<_, String>(0)).unwrap();
        for name in names.map(Result::unwrap) {
            let moves = TABLES.iter().any(|it| it.0 == name);
            // `jake_item` is what this computer knows of the account, and of no use elsewhere.
            let stays = name == "jake_session" || name == "jake_item";
            assert!(moves || stays, "{name} is forgotten");
        }
    }
}
