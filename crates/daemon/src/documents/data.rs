//! Databases and column files: SQLite and Parquet. They are read where they are, because only a
//! little of a large one is looked at.

use super::Unreadable;
use noyce_core::document::{
    Body, Cell, Column, Document, Fact, Part, PartKind, Row, clip, counted, plain,
};
use parquet::file::reader::{FileReader as _, SerializedFileReader};
use parquet::record::Field;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::time::{Duration, Instant};

/// Rows shown of a table.
const ROWS: usize = 200;
/// Tables and columns shown.
const TABLES: usize = 200;
const COLUMNS: usize = 200;
/// Characters shown of a value.
const VALUE: usize = 1_000;
/// Longest one question to a database takes.
const PATIENCE: Duration = Duration::from_secs(3);

fn value(text: &str) -> String {
    match text.char_indices().nth(VALUE) {
        Some((end, _)) => format!("{} (cut here)", &text[..end]),
        None => text.to_owned(),
    }
}

fn row(number: usize, values: impl Iterator<Item = String>) -> Row {
    let cell = |(text, column): (String, u32)| Cell {
        column,
        text: plain(&text),
        ..Cell::default()
    };
    Row {
        number: u32::try_from(number).unwrap_or(u32::MAX),
        cells: values.take(COLUMNS).zip(1..).map(cell).collect(),
    }
}

/// How SQLite is told to open `path` as a file that nobody changes: it then writes no journal,
/// takes no lock and leaves nothing beside it.
fn address(path: &str) -> String {
    // Windows' long form of a path means nothing to SQLite.
    let path = match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => path.strip_prefix(r"\\?\").unwrap_or(path).to_owned(),
    };
    let mut out = "file:".to_owned();
    if path.starts_with(['/', '\\']) {
        // An empty host: what follows is the path, also when that starts with two of them.
        out.push_str("//");
    } else {
        out.push_str("///");
    }
    for it in path.bytes() {
        match it {
            b'\\' if cfg!(windows) => out.push('/'),
            b'/' | b':' | b'.' | b'-' | b'_' => out.push(char::from(it)),
            it if it.is_ascii_alphanumeric() => out.push(char::from(it)),
            it => out.push_str(&format!("%{it:02X}")),
        }
    }
    out + "?mode=ro&immutable=1"
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Opens `path` so that nothing in it runs and nothing is written.
fn open(path: &Path) -> rusqlite::Result<Connection> {
    use rusqlite::config::DbConfig;
    use rusqlite::limits::Limit;
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(
        address(
            &std::path::absolute(path)
                .unwrap_or_else(|_| path.to_owned())
                .to_string_lossy(),
        ),
        flags,
    )?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 64 * 1024 * 1024)?;
    Ok(db)
}

/// Every question gets its own time.
fn hurry(db: &mut Connection) -> rusqlite::Result<()> {
    let started = Instant::now();
    db.progress_handler(10_000, Some(move || started.elapsed() > PATIENCE))
}

fn columns(db: &Connection, table: &str) -> rusqlite::Result<Vec<Column>> {
    let mut to = std::collections::HashMap::new();
    let mut keys =
        db.prepare(r#"SELECT "from", "table", "to" FROM pragma_foreign_key_list(?1)"#)?;
    let mut rows = keys.query([table])?;
    while let Some(it) = rows.next()? {
        let column = it.get::<_, Option<String>>(2)?;
        let column = column.map(|it| format!("({it})")).unwrap_or_default();
        let other: String = it.get(1)?;
        to.insert(it.get::<_, String>(0)?, format!("{other}{column}"));
    }
    let mut all =
        db.prepare(r#"SELECT name, type, "notnull", dflt_value, pk FROM pragma_table_info(?1)"#)?;
    let all = all.query_map([table], |it| {
        let name: String = it.get(0)?;
        let mut holds: Vec<String> = vec![it.get(1)?];
        if it.get::<_, i64>(4)? > 0 {
            holds.push("primary key".to_owned());
        }
        if it.get::<_, bool>(2)? {
            holds.push("not null".to_owned());
        }
        if let Some(it) = it.get::<_, Option<String>>(3)? {
            holds.push(format!("default {it}"));
        }
        if let Some(it) = to.get(&name) {
            holds.push(format!("refers to {it}"));
        }
        holds.retain(|it| !it.is_empty());
        let holds = holds.join(", ");
        Ok(Column { name, holds })
    })?;
    all.take(COLUMNS).collect()
}

fn read_table(db: &mut Connection, name: &str, notes: &mut Vec<String>) -> rusqlite::Result<Part> {
    let mut part = Part {
        kind: PartKind::Table,
        name: name.to_owned(),
        columns: columns(db, name)?,
        ..Part::default()
    };
    let table = quoted(name);
    hurry(db)?;
    let mut all = db.prepare(&format!("SELECT * FROM {table} LIMIT {}", ROWS + 1))?;
    let width = all.column_count();
    let mut rows = all.query([])?;
    while let Some(it) = rows.next()? {
        let values = (0..width).map(|at| match it.get_ref(at) {
            Ok(ValueRef::Null) => "NULL".to_owned(),
            Ok(ValueRef::Integer(it)) => it.to_string(),
            Ok(ValueRef::Real(it)) => it.to_string(),
            Ok(ValueRef::Text(it)) => value(&String::from_utf8_lossy(it)),
            Ok(ValueRef::Blob(it)) => format!("(binary, {} bytes)", counted(it.len() as u64)),
            Err(_) => "(cannot be read)".to_owned(),
        });
        let values = row(part.grid.len() + 1, values);
        part.grid.push(values);
    }
    if part.grid.len() > ROWS {
        part.grid.truncate(ROWS);
        drop(rows);
        drop(all);
        hurry(db)?;
        let count = db.query_row(&format!("SELECT count(*) FROM {table}"), [], |it| {
            it.get::<_, i64>(0)
        });
        match count {
            Ok(count) => part.rows = u64::try_from(count).ok(),
            Err(_) => notes.push(format!(
                "{name} has more rows than the {ROWS} shown. Counting them would take too long."
            )),
        }
    }
    Ok(part)
}

/// What is wrong, for the person.
fn why(error: &rusqlite::Error) -> Unreadable {
    match error.sqlite_error_code() {
        Some(rusqlite::ErrorCode::OperationInterrupted) => Unreadable::Slow,
        _ => Unreadable::Damaged,
    }
}

fn read_database(path: &Path) -> rusqlite::Result<Document> {
    let mut db = open(path)?;
    let mut names = db.prepare(
        "SELECT type, name, coalesce(sql, '') FROM sqlite_schema WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY rowid",
    )?;
    let all = names.query_map([], |it| Ok((it.get(0)?, it.get(1)?, it.get(2)?)))?;
    let all: Vec<(String, String, String)> = all.collect::<Result<_, _>>()?;
    drop(names);
    let mut read = Document::default();
    let mut beside = path.as_os_str().to_owned();
    beside.push("-wal");
    if std::fs::metadata(Path::new(&beside)).is_ok_and(|it| it.len() > 0) {
        read.notes.push("A program has this database open. Its newest changes are still in the file ending in -wal and are not here.".to_owned());
    }
    for (kind, name, sql) in &all {
        let group = match &**kind {
            "table" => continue,
            "view" => "Views",
            "index" => "Indexes",
            _ => "Triggers",
        };
        read.facts.push(Fact {
            group: group.to_owned(),
            name: name.clone(),
            value: clip(sql),
        });
    }
    read.facts.sort_by(|a, b| a.group.cmp(&b.group));
    let tables: Vec<_> = all.iter().filter(|it| it.0 == "table").collect();
    if tables.len() > TABLES {
        let all = tables.len();
        read.notes
            .push(format!("Showing the first {TABLES} tables of {all}."));
    }
    for (_, name, sql) in tables.into_iter().take(TABLES) {
        let virtual_ = sql
            .get(..14)
            .is_some_and(|it| it.eq_ignore_ascii_case("CREATE VIRTUAL"));
        let part = if virtual_ {
            Ok(Part::default())
        } else {
            read_table(&mut db, name, &mut read.notes)
        };
        let mut part = part.unwrap_or_else(|_| {
            read.notes.push(format!(
                "The rows of {name} cannot be read. The file may be damaged there."
            ));
            Part::default()
        });
        part.kind = PartKind::Table;
        part.name.clone_from(name);
        let (title, language) = ("Definition".to_owned(), "sql".to_owned());
        let text = clip(sql);
        part.blocks.push(
            Body::Code {
                title,
                language,
                text,
            }
            .into(),
        );
        read.parts.push(part);
    }
    if read.parts.is_empty() {
        read.notes
            .push("There are no tables in this database.".to_owned());
    }
    Ok(read)
}

pub(super) fn sqlite(path: &Path) -> Result<Document, Unreadable> {
    read_database(path).map_err(|error| why(&error))
}

fn shown(field: &Field) -> String {
    match field {
        Field::Null => "NULL".to_owned(),
        Field::Str(it) => value(it),
        Field::Bytes(it) => format!("(binary, {} bytes)", counted(it.len() as u64)),
        Field::Float(it) => it.to_string(),
        Field::Double(it) => it.to_string(),
        other => value(&other.to_string()),
    }
}

pub(super) fn parquet(path: &Path) -> Result<Document, Unreadable> {
    let file = std::fs::File::open(path).map_err(|_| Unreadable::Damaged)?;
    let file = SerializedFileReader::new(file).map_err(|_| Unreadable::Damaged)?;
    let meta = file.metadata().file_metadata();
    let schema = meta.schema_descr().root_schema();
    let columns = schema.get_fields().iter().take(COLUMNS).map(|it| {
        let info = it.get_basic_info();
        let holds = if it.is_primitive() {
            let plain = it.get_physical_type().to_string();
            match info.logical_type_ref() {
                // Without the details in brackets.
                Some(kind) => {
                    let kind = format!("{kind:?}");
                    format!("{plain}, {}", kind.split('(').next().unwrap_or_default())
                }
                None => plain,
            }
        } else {
            format!(
                "{} of values",
                if info.converted_type().to_string() == "LIST" {
                    "list"
                } else {
                    "group"
                }
            )
        };
        let name = it.name().to_owned();
        Column { name, holds }
    });
    let mut part = Part {
        kind: PartKind::Table,
        columns: columns.collect(),
        ..Part::default()
    };
    let mut notes = Vec::new();
    let rows = file.get_row_iter(None).map_err(|_| Unreadable::Damaged)?;
    for it in rows.take(ROWS) {
        let Ok(it) = it else {
            notes.push(
                "The rows after these cannot be read. The file may be damaged there.".to_owned(),
            );
            break;
        };
        let values = row(
            part.grid.len() + 1,
            it.get_column_iter().map(|it| shown(it.1)),
        );
        part.grid.push(values);
    }
    let count = u64::try_from(meta.num_rows()).unwrap_or(0);
    part.rows = (count > part.grid.len() as u64).then_some(count);
    Ok(Document {
        notes,
        parts: vec![part],
        ..Document::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_said_the_way_sqlite_takes_it() {
        let end = "?mode=ro&immutable=1";
        assert_eq!(
            address("/a b/50%?#.db"),
            format!("file:///a%20b/50%25%3F%23.db{end}")
        );
        if cfg!(windows) {
            assert_eq!(address(r"\\?\C:\a\b.db"), format!("file:///C:/a/b.db{end}"));
            assert_eq!(
                address(r"\\?\UNC\wsl.localhost\U\b.db"),
                format!("file:////wsl.localhost/U/b.db{end}")
            );
        }
    }

    #[test]
    fn a_database_in_use_is_read_and_nothing_is_left_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE a(b); INSERT INTO a VALUES (1); PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        assert!(sqlite(&path).unwrap().notes.is_empty());
        db.execute_batch("INSERT INTO a VALUES (2)").unwrap();
        let before = std::fs::read(&path).unwrap();
        let read = sqlite(&path).unwrap();
        assert_eq!(read.parts[0].grid.len(), 1);
        assert!(read.notes[0].contains("-wal"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        // One that no program has open.
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("b.db");
        std::fs::write(&path, before).unwrap();
        assert_eq!(sqlite(&path).unwrap().parts.len(), 1);
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
    }
}
