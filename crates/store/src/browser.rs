use rusqlite::params;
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
    /// Bookmarked address; one bookmark exists per address.
    pub url: String,
    /// Page title when saved.
    pub title: String,
    /// Page icon address.
    pub favicon: String,
    /// Time saved in UTC milliseconds.
    pub time: i64,
}

impl Database {
    /// Save a bookmark, replacing the title and icon of an existing one for the same address.
    pub fn save_bookmark(&self, bookmark: &Bookmark) -> Result<(), Error> {
        self.conn.execute(
            "INSERT INTO browser_bookmark(url,title,favicon,time) VALUES (?1,?2,?3,?4)
             ON CONFLICT(url) DO UPDATE SET title=excluded.title, favicon=excluded.favicon",
            params![
                bookmark.url,
                bookmark.title,
                bookmark.favicon,
                bookmark.time
            ],
        )?;
        Ok(())
    }

    /// Delete the bookmark for an address.
    pub fn remove_bookmark(&self, url: &str) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM browser_bookmark WHERE url=?1", [url])?;
        Ok(())
    }

    /// Return bookmarks matching a literal title or address fragment, oldest first.
    pub fn bookmarks(&self, query: &str) -> Result<Vec<Bookmark>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT url,title,favicon,time FROM browser_bookmark
             WHERE instr(lower(title),lower(?1)) > 0 OR instr(lower(url),lower(?1)) > 0 OR ?1 = ''
             ORDER BY time ASC, url ASC LIMIT 500",
        )?;
        let rows = stmt.query_map([query], |row| {
            Ok(Bookmark {
                url: row.get(0)?,
                title: row.get(1)?,
                favicon: row.get(2)?,
                time: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Record a visit or refresh the metadata of an existing visit.
    pub fn record_browser_visit(&self, visit: &BrowserVisit, new: bool) -> Result<(), Error> {
        if new {
            self.conn.execute(
                "INSERT OR IGNORE INTO browser_visit(id,url,title,favicon,time) VALUES (?1,?2,?3,?4,?5)",
                params![visit.id, visit.url, visit.title, visit.favicon, visit.time],
            )?;
        } else {
            self.conn.execute(
                "UPDATE browser_visit SET title=?2, favicon=?3 WHERE id=?1",
                params![visit.id, visit.title, visit.favicon],
            )?;
        }
        Ok(())
    }

    /// Return the latest visits matching a literal title or URL fragment.
    pub fn browser_history(&self, query: &str) -> Result<Vec<BrowserVisit>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id,url,title,favicon,time FROM browser_visit
             WHERE instr(lower(title),lower(?1)) > 0 OR instr(lower(url),lower(?1)) > 0 OR ?1 = ''
             ORDER BY time DESC, id DESC LIMIT 200",
        )?;
        let rows = stmt.query_map([query], |row| {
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

    /// Delete visits recorded at or after the cutoff.
    pub fn clear_browser_history(&self, since: i64) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM browser_visit WHERE time >= ?1", [since])?;
        Ok(())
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
        db.save_bookmark(&bookmark("https://a.test/", "Alpha docs", 1))
            .expect("save");
        db.save_bookmark(&bookmark("https://b.test/", "Beta", 2))
            .expect("save");
        db.save_bookmark(&bookmark("https://a.test/", "Alpha renamed", 3))
            .expect("resave");
        drop(db);
        let db = Database::open(&file).expect("reopen");
        let all = db.bookmarks("").expect("list");
        assert_eq!(all.len(), 2);
        assert_eq!(
            all.iter()
                .find(|b| b.url == "https://a.test/")
                .expect("kept")
                .title,
            "Alpha renamed"
        );
        assert_eq!(db.bookmarks("BETA").expect("search").len(), 1);
        db.remove_bookmark("https://a.test/").expect("remove");
        assert_eq!(db.bookmarks("").expect("list").len(), 1);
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
        db.record_browser_visit(&visit, true).expect("visit");
        visit.id = "second".into();
        visit.time = 20;
        db.record_browser_visit(&visit, true).expect("visit");
        drop(db);
        let db = Database::open(&file).expect("reopen");
        assert_eq!(db.browser_history("EXAMPLE").expect("list").len(), 2);
        db.clear_browser_history(20).expect("clear");
        db.record_browser_visit(&visit, false).expect("late update");
        assert_eq!(db.browser_history("").expect("list")[0].id, "first");
        assert_eq!(db.browser_history("").expect("list").len(), 1);
    }
}
