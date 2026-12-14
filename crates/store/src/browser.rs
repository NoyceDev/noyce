use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use crate::{Database, Error};

/// A committed top-level browser visit.
#[derive(Debug, Deserialize, Serialize)]
pub struct BrowserVisit {
    /// Identifier shared by metadata updates for this visit.
    pub id: String,
    /// Visited address.
    pub url: String,
    /// Page title.
    pub title: String,
    /// Page icon address.
    pub favicon: String,
    /// Visit time in UTC milliseconds.
    pub time: i64,
}

/// A saved favourite page.
#[derive(Debug, Deserialize, Serialize)]
pub struct Bookmark {
    /// Bookmarked address; one bookmark exists per address within a profile.
    pub url: String,
    /// Page title when saved.
    pub title: String,
    /// Page icon address.
    pub favicon: String,
    /// Time saved in UTC milliseconds.
    pub time: i64,
}

fn normalize_profile_id(profile_id: &str) -> &str {
    let trimmed = profile_id.trim();
    if trimmed.is_empty() {
        "default"
    } else {
        trimmed
    }
}

impl Database {
    /// Save a bookmark scoped to `profile_id`, replacing title and icon on conflict.
    pub fn save_bookmark(&self, profile_id: &str, bookmark: &Bookmark) -> Result<(), Error> {
        let profile_id = normalize_profile_id(profile_id);
        self.conn.execute(
            "INSERT INTO browser_bookmark(profile_id,url,title,favicon,time) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(profile_id, url) DO UPDATE SET title=excluded.title, favicon=excluded.favicon",
            params![
                profile_id,
                bookmark.url,
                bookmark.title,
                bookmark.favicon,
                bookmark.time
            ],
        )?;
        Ok(())
    }

    /// Delete the bookmark for an address in `profile_id`.
    pub fn remove_bookmark(&self, profile_id: &str, url: &str) -> Result<(), Error> {
        let profile_id = normalize_profile_id(profile_id);
        self.conn.execute(
            "DELETE FROM browser_bookmark WHERE profile_id=?1 AND url=?2",
            params![profile_id, url],
        )?;
        Ok(())
    }

    /// Return bookmarks in `profile_id` matching a literal title or address fragment, oldest first.
    pub fn bookmarks(&self, profile_id: &str, query: &str) -> Result<Vec<Bookmark>, Error> {
        let profile_id = normalize_profile_id(profile_id);
        let mut stmt = self.conn.prepare_cached(
            "SELECT url,title,favicon,time FROM browser_bookmark
             WHERE profile_id=?1 AND (instr(lower(title),lower(?2)) > 0 OR instr(lower(url),lower(?2)) > 0 OR ?2 = '')
             ORDER BY time ASC, url ASC LIMIT 500",
        )?;
        let rows = stmt.query_map(params![profile_id, query], |row| {
            Ok(Bookmark {
                url: row.get(0)?,
                title: row.get(1)?,
                favicon: row.get(2)?,
                time: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Record a visit or refresh the metadata of an existing visit in `profile_id`.
    pub fn record_browser_visit(
        &self,
        profile_id: &str,
        visit: &BrowserVisit,
        new: bool,
    ) -> Result<(), Error> {
        let profile_id = normalize_profile_id(profile_id);
        if new {
            self.conn.execute(
                "INSERT OR IGNORE INTO browser_visit(id,profile_id,url,title,favicon,time) VALUES (?1,?2,?3,?4,?5,?6)",
                params![visit.id, profile_id, visit.url, visit.title, visit.favicon, visit.time],
            )?;
        } else {
            self.conn.execute(
                "UPDATE browser_visit SET title=?3, favicon=?4 WHERE id=?1 AND profile_id=?2",
                params![visit.id, profile_id, visit.title, visit.favicon],
            )?;
        }
        Ok(())
    }

    /// Return the latest visits in `profile_id` matching a literal title or URL fragment.
    pub fn browser_history(
        &self,
        profile_id: &str,
        query: &str,
    ) -> Result<Vec<BrowserVisit>, Error> {
        let profile_id = normalize_profile_id(profile_id);
        let mut stmt = self.conn.prepare_cached(
            "SELECT id,url,title,favicon,time FROM browser_visit
             WHERE profile_id=?1 AND (instr(lower(title),lower(?2)) > 0 OR instr(lower(url),lower(?2)) > 0 OR ?2 = '')
             ORDER BY time DESC, id DESC LIMIT 200",
        )?;
        let rows = stmt.query_map(params![profile_id, query], |row| {
            Ok(BrowserVisit {
                id: row.get(0)?,
                url: row.get(1)?,
                title: row.get(2)?,
                favicon: row.get(3)?,
                time: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Delete visits in `profile_id` recorded at or after the cutoff.
    pub fn clear_browser_history(&self, profile_id: &str, since: i64) -> Result<(), Error> {
        let profile_id = normalize_profile_id(profile_id);
        self.conn.execute(
            "DELETE FROM browser_visit WHERE profile_id=?1 AND time >= ?2",
            params![profile_id, since],
        )?;
        Ok(())
    }

    /// Persist serialized open browser tabs for `(profile_id, scope_key)` across app restarts.
    pub fn save_browser_tabs(
        &self,
        profile_id: &str,
        scope_key: &str,
        tabs_json: &str,
        updated_at: i64,
    ) -> Result<(), Error> {
        let profile_id = normalize_profile_id(profile_id);
        self.conn.execute(
            "INSERT INTO browser_tab_state(profile_id,scope_key,tabs_json,updated_at) VALUES (?1,?2,?3,?4)
             ON CONFLICT(profile_id, scope_key) DO UPDATE SET tabs_json=excluded.tabs_json, updated_at=excluded.updated_at",
            params![profile_id, scope_key, tabs_json, updated_at],
        )?;
        Ok(())
    }

    /// Load previously persisted serialized open browser tabs for `(profile_id, scope_key)`.
    pub fn load_browser_tabs(
        &self,
        profile_id: &str,
        scope_key: &str,
    ) -> Result<Option<String>, Error> {
        let profile_id = normalize_profile_id(profile_id);
        Ok(self
            .conn
            .query_row(
                "SELECT tabs_json FROM browser_tab_state WHERE profile_id=?1 AND scope_key=?2",
                params![profile_id, scope_key],
                |row| row.get(0),
            )
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_persist_toggle_and_match_by_title_or_address() {
        let folder = tempfile::tempdir().expect("tempdir");
        let file = folder.path().join("bookmarks.sqlite");
        let bookmark = |url: &str, title: &str, time| Bookmark {
            url: url.into(),
            title: title.into(),
            favicon: String::new(),
            time,
        };
        let db = Database::open(&file).expect("open");
        db.save_bookmark("default", &bookmark("https://a.test/", "Alpha docs", 1))
            .expect("save");
        db.save_bookmark("default", &bookmark("https://b.test/", "Beta", 2))
            .expect("save");
        db.save_bookmark("default", &bookmark("https://a.test/", "Alpha renamed", 3))
            .expect("resave");
        drop(db);
        let db = Database::open(&file).expect("reopen");
        let all = db.bookmarks("default", "").expect("list");
        assert_eq!(all.len(), 2);
        assert_eq!(
            all.iter()
                .find(|b| b.url == "https://a.test/")
                .expect("kept")
                .title,
            "Alpha renamed"
        );
        assert_eq!(db.bookmarks("default", "BETA").expect("search").len(), 1);
        db.remove_bookmark("default", "https://a.test/")
            .expect("remove");
        assert_eq!(db.bookmarks("default", "").expect("list").len(), 1);
    }

    #[test]
    fn browser_history_survives_reopen_and_cleared_visits_stay_deleted() {
        let folder = tempfile::tempdir().expect("tempdir");
        let file = folder.path().join("history.sqlite");
        let mut visit = BrowserVisit {
            id: "first".into(),
            url: "https://example.test/".into(),
            title: "Example".into(),
            favicon: String::new(),
            time: 10,
        };
        let db = Database::open(&file).expect("open");
        db.record_browser_visit("default", &visit, true)
            .expect("visit");
        visit.id = "second".into();
        visit.time = 20;
        db.record_browser_visit("default", &visit, true)
            .expect("visit");
        drop(db);
        let db = Database::open(&file).expect("reopen");
        assert_eq!(
            db.browser_history("default", "EXAMPLE")
                .expect("list")
                .len(),
            2
        );
        db.clear_browser_history("default", 20).expect("clear");
        db.record_browser_visit("default", &visit, false)
            .expect("late update");
        assert_eq!(
            db.browser_history("default", "").expect("list")[0].id,
            "first"
        );
        assert_eq!(db.browser_history("default", "").expect("list").len(), 1);
    }

    #[test]
    fn profiles_isolate_bookmarks_history_and_saved_tabs() {
        let db = Database::open_in_memory().expect("open");
        let work_bookmark = Bookmark {
            url: "https://intra.acme.test/".into(),
            title: "Acme Docs".into(),
            favicon: String::new(),
            time: 10,
        };
        let personal_bookmark = Bookmark {
            url: "https://intra.acme.test/".into(),
            title: "Same URL Personal".into(),
            favicon: String::new(),
            time: 11,
        };
        db.save_bookmark("work", &work_bookmark).expect("work bm");
        db.save_bookmark("default", &personal_bookmark)
            .expect("personal bm");
        assert_eq!(db.bookmarks("work", "").expect("w")[0].title, "Acme Docs");
        assert_eq!(
            db.bookmarks("default", "").expect("d")[0].title,
            "Same URL Personal"
        );
        db.remove_bookmark("work", "https://intra.acme.test/")
            .expect("rm work");
        assert!(db.bookmarks("work", "").expect("w empty").is_empty());
        assert_eq!(db.bookmarks("default", "").expect("d kept").len(), 1);

        db.record_browser_visit(
            "work",
            &BrowserVisit {
                id: "w1".into(),
                url: "https://work.test/".into(),
                title: "Work".into(),
                favicon: String::new(),
                time: 100,
            },
            true,
        )
        .expect("visit");
        assert!(
            db.browser_history("default", "")
                .expect("d empty")
                .is_empty()
        );
        assert_eq!(db.browser_history("work", "").expect("w").len(), 1);
        db.clear_browser_history("default", 0).expect("clear d");
        assert_eq!(db.browser_history("work", "").expect("w kept").len(), 1);

        db.save_browser_tabs(
            "work",
            "standalone",
            r#"{"tabs":[{"id":"t1","url":"https://work.test/"}],"active":"t1"}"#,
            55,
        )
        .expect("save work tabs");
        db.save_browser_tabs("default", "standalone", r#"{"tabs":[],"active":""}"#, 56)
            .expect("save default tabs");
        assert!(
            db.load_browser_tabs("work", "standalone")
                .expect("load work")
                .unwrap()
                .contains("https://work.test/")
        );
        assert!(
            db.load_browser_tabs("default", "standalone")
                .expect("load default")
                .unwrap()
                .contains(r#""tabs":[]"#)
        );
    }

    #[test]
    fn v22_migration_upgrades_v21_tables_preserving_rows_under_default() {
        let folder = tempfile::tempdir().expect("tempdir");
        let file = folder.path().join("v21.sqlite");
        {
            let db = Database::open(&file).expect("open");
            // Simulate a v21 schema by recreating old tables and removing version 22 marker.
            db.conn
                .execute_batch(
                    "DROP TABLE browser_bookmark;
                     DROP TABLE browser_visit;
                     DROP TABLE browser_tab_state;
                     DELETE FROM schema_migrations WHERE version = 22;
                     CREATE TABLE browser_visit (
                         id TEXT PRIMARY KEY, url TEXT NOT NULL, title TEXT NOT NULL,
                         favicon TEXT NOT NULL, time INTEGER NOT NULL
                     );
                     CREATE TABLE browser_bookmark (
                         url TEXT PRIMARY KEY, title TEXT NOT NULL, favicon TEXT NOT NULL, time INTEGER NOT NULL
                     );
                     INSERT INTO browser_visit(id, url, title, favicon, time) VALUES ('v1', 'https://old.test/', 'Old Visit', '', 42);
                     INSERT INTO browser_bookmark(url, title, favicon, time) VALUES ('https://old.test/', 'Old Bm', '', 43);",
                )
                .expect("seed v21");
        }
        let db = Database::open(&file).expect("migrate to v22");
        assert_eq!(db.bookmarks("default", "").expect("bm").len(), 1);
        assert_eq!(db.browser_history("default", "").expect("hist").len(), 1);
        assert!(db.bookmarks("work", "").expect("work empty").is_empty());
        db.save_bookmark(
            "work",
            &Bookmark {
                url: "https://old.test/".into(),
                title: "Work Copy".into(),
                favicon: String::new(),
                time: 44,
            },
        )
        .expect("composite pk allows same url in another profile");
        assert_eq!(
            db.bookmarks("default", "").expect("default")[0].title,
            "Old Bm"
        );
        assert_eq!(
            db.bookmarks("work", "").expect("work")[0].title,
            "Work Copy"
        );
    }
}
