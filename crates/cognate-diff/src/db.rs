//! SQLite: building a database file from a snapshot, resetting a target's database to it,
//! and dumping a database after a replayed request.

use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use crate::snapshot::{DbState, ForeignKey, Snapshot, Table};
use crate::{Error, Result, io_error};

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A JSON cell (as the recorder writes it) as a SQLite value.
pub fn to_sql(value: &Value) -> SqlValue {
    match value {
        Value::Null => SqlValue::Null,
        Value::Bool(b) => SqlValue::Integer(i64::from(*b)),
        Value::Number(n) => match n.as_i64() {
            Some(i) => SqlValue::Integer(i),
            None => SqlValue::Real(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => SqlValue::Text(s.clone()),
        Value::Object(o) => match o.get("$base64").and_then(Value::as_str) {
            Some(b) => SqlValue::Blob(
                base64::engine::general_purpose::STANDARD
                    .decode(b)
                    .unwrap_or_default(),
            ),
            None => SqlValue::Text(value.to_string()),
        },
        Value::Array(_) => SqlValue::Text(value.to_string()),
    }
}

/// A SQLite value as JSON, the way the recorder's PDO snapshot writes it: bytes that are
/// valid UTF-8 become a string (PDO returns BLOBs as strings), others `{"$base64": ...}`.
pub fn to_json(value: ValueRef<'_>) -> Value {
    let bytes = |b: &[u8]| match std::str::from_utf8(b) {
        Ok(s) => Value::String(s.to_owned()),
        Err(_) => json!({"$base64": base64::engine::general_purpose::STANDARD.encode(b)}),
    };
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!(i),
        ValueRef::Real(f) => json!(f),
        ValueRef::Text(t) => bytes(t),
        ValueRef::Blob(b) => bytes(b),
    }
}

/// Writes a new SQLite file at `path` holding the snapshot's schema and rows. Triggers are
/// created after the rows go in, so restoring fires none of them.
pub fn build(snapshot: &Snapshot, path: &Path) -> Result<()> {
    let tmp = path.with_extension("building");
    if tmp.exists() {
        fs::remove_file(&tmp).map_err(|e| io_error("can't remove", &tmp, e))?;
    }
    {
        let mut conn = Connection::open(&tmp)?;
        conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
        let tx = conn.transaction()?;
        for item in snapshot.ddl.iter().filter(|i| i.kind == "table") {
            tx.execute_batch(&item.sql)
                .map_err(|e| Error::Database(format!("creating table {}: {e}", item.name)))?;
        }
        for (name, table) in &snapshot.state.tables {
            if table.rows.is_empty() || table.columns.is_empty() {
                continue;
            }
            let cols: Vec<String> = table.columns.iter().map(|c| quote(c)).collect();
            let marks = vec!["?"; cols.len()].join(", ");
            let sql = format!(
                "INSERT INTO {} ({}) VALUES ({marks})",
                quote(name),
                cols.join(", ")
            );
            let mut stmt = tx
                .prepare(&sql)
                .map_err(|e| Error::Database(format!("restoring {name}: {e}")))?;
            for row in &table.rows {
                let values: Vec<SqlValue> = row.iter().map(to_sql).collect();
                stmt.execute(rusqlite::params_from_iter(values))
                    .map_err(|e| Error::Database(format!("restoring a row of {name}: {e}")))?;
            }
        }
        for kind in ["index", "view", "trigger"] {
            for item in snapshot.ddl.iter().filter(|i| i.kind == kind) {
                tx.execute_batch(&item.sql)
                    .map_err(|e| Error::Database(format!("creating {kind} {}: {e}", item.name)))?;
            }
        }
        tx.commit()?;
    }
    fs::rename(&tmp, path).map_err(|e| io_error("can't move into place", path, e))
}

/// Resets a target's database file to a built snapshot. Stale journal files of an earlier
/// request are removed first; they belong to `target` only.
pub fn reset(template: &Path, target: &Path) -> Result<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let side = PathBuf::from(format!("{}{suffix}", target.display()));
        if side.is_file() {
            fs::remove_file(&side).map_err(|e| io_error("can't remove", &side, e))?;
        }
    }
    let before = change_counter(target);
    fs::copy(template, target).map_err(|e| io_error("can't copy the snapshot to", target, e))?;
    // A target that keeps its connection open between requests (a pooled Laravel Rust app)
    // trusts its page cache while the file's change counter is unchanged. Every built snapshot
    // starts at the same counter, so each reset writes a new one; the open connection then
    // rereads the file.
    if let Some(before) = before {
        let next = before
            .max(change_counter(target).unwrap_or(0))
            .wrapping_add(1);
        set_change_counter(target, next)?;
    }
    Ok(())
}

/// The SQLite file change counter (header offset 24), if the file has a header.
fn change_counter(path: &Path) -> Option<u32> {
    use std::io::Read as _;
    let mut header = [0u8; 100];
    let mut file = fs::File::open(path).ok()?;
    file.read_exact(&mut header).ok()?;
    header
        .starts_with(b"SQLite format 3\0")
        .then(|| u32::from_be_bytes([header[24], header[25], header[26], header[27]]))
}

/// Writes the change counter and the matching "version-valid-for" number (offset 92).
fn set_change_counter(path: &Path, value: u32) -> Result<()> {
    use std::io::{Seek as _, SeekFrom, Write as _};
    let mut file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| io_error("can't open", path, e))?;
    for offset in [24, 92] {
        file.seek(SeekFrom::Start(offset))
            .and_then(|_| file.write_all(&value.to_be_bytes()))
            .map_err(|e| io_error("can't write the change counter of", path, e))?;
    }
    Ok(())
}

/// Every table's rows, `sqlite_sequence` included, with primary and foreign keys.
pub fn dump(path: &Path) -> Result<DbState> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let mut names = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND (name NOT LIKE 'sqlite!_%' ESCAPE '!' OR name = 'sqlite_sequence') ORDER BY name",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        for name in rows {
            names.push(name?);
        }
    }
    let mut state = DbState::default();
    for name in names {
        let mut table = Table::default();
        {
            let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", quote(&name)))?;
            let mut pk: Vec<(i64, String)> = Vec::new();
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, i64>(5)?)))?;
            for row in rows {
                let (col, pos) = row?;
                if pos > 0 {
                    pk.push((pos, col.clone()));
                }
                table.columns.push(col);
            }
            pk.sort();
            table.primary_key = pk.into_iter().map(|(_, c)| c).collect();
        }
        {
            let mut stmt = conn.prepare(&format!("PRAGMA foreign_key_list({})", quote(&name)))?;
            let rows = stmt.query_map([], |r| {
                Ok(ForeignKey {
                    table: r.get::<_, String>(2)?,
                    column: r.get::<_, String>(3)?,
                    to: r
                        .get::<_, Option<String>>(4)?
                        .unwrap_or_else(|| "id".to_owned()),
                })
            })?;
            for fk in rows {
                table.foreign_keys.push(fk?);
            }
        }
        {
            let mut stmt = conn.prepare(&format!("SELECT * FROM {}", quote(&name)))?;
            let n = stmt.column_count();
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let mut values = Vec::with_capacity(n);
                for i in 0..n {
                    values.push(to_json(row.get_ref(i)?));
                }
                table.rows.push(values);
            }
        }
        state.tables.insert(name, table);
    }
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::diff_states;
    use serde_json::json;

    #[test]
    fn builds_resets_and_dumps() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = Snapshot::from_json(&json!({
            "driver": "sqlite",
            "ddl": [
                {"type": "table", "name": "users", "table": "users", "sql": "CREATE TABLE users (id integer primary key autoincrement not null, name varchar, avatar blob)"},
                {"type": "table", "name": "posts", "table": "posts", "sql": "CREATE TABLE posts (id integer primary key autoincrement not null, user_id integer references users(id), title varchar)"},
                {"type": "index", "name": "posts_title", "table": "posts", "sql": "CREATE INDEX posts_title ON posts (title)"},
                {"type": "trigger", "name": "t", "table": "posts", "sql": "CREATE TRIGGER t AFTER INSERT ON posts BEGIN UPDATE users SET name = 'x'; END"}
            ],
            "tables": {
                "users": {"columns": ["id", "name", "avatar"], "rows": [[1, "ada", {"$base64": "/wA="}]]},
                "posts": {"columns": ["id", "user_id", "title"], "rows": [[7, 1, "a"]]},
                "sqlite_sequence": {"columns": ["name", "seq"], "rows": [["users", 1], ["posts", 7]]}
            }
        }));
        let template = dir.path().join("snap.sqlite");
        build(&snapshot, &template).unwrap();
        let target = dir.path().join("t.sqlite");
        reset(&template, &target).unwrap();

        let before = dump(&target).unwrap();
        assert_eq!(
            before.tables["users"].rows[0][1],
            json!("ada"),
            "trigger must not fire on restore"
        );
        assert_eq!(
            before.tables["users"].rows[0][2],
            json!({"$base64": "/wA="})
        );
        assert_eq!(before.tables["posts"].primary_key, vec!["id"]);
        assert_eq!(before.tables["posts"].foreign_keys[0].table, "users");

        let conn = Connection::open(&target).unwrap();
        conn.execute("INSERT INTO posts (user_id, title) VALUES (1, 'b')", [])
            .unwrap();
        drop(conn);
        let after = dump(&target).unwrap();
        let changes = diff_states(&before, &after);
        assert_eq!(
            changes["posts"].inserted[0]["id"],
            json!(8),
            "sqlite_sequence restored"
        );
        assert_eq!(changes["users"].updated["id=1"]["name"].1, json!("x"));

        reset(&template, &target).unwrap();
        assert_eq!(dump(&target).unwrap().tables["posts"].rows.len(), 1);
    }

    /// A candidate that keeps its connection open (a pooled Laravel Rust app) must see each
    /// reset: built snapshots share a change counter, so the reset writes a new one.
    #[test]
    fn an_open_connection_sees_every_reset() {
        let dir = tempfile::tempdir().unwrap();
        let snap = |title: &str| {
            Snapshot::from_json(&json!({
                "driver": "sqlite",
                "ddl": [{"type": "table", "name": "notes", "table": "notes", "sql": "CREATE TABLE notes (id integer primary key, title varchar)"}],
                "tables": {"notes": {"columns": ["id", "title"], "rows": [[1, title]]}}
            }))
        };
        let (one, two) = (dir.path().join("one.sqlite"), dir.path().join("two.sqlite"));
        build(&snap("One"), &one).unwrap();
        build(&snap("First"), &two).unwrap();
        let target = dir.path().join("t.sqlite");
        reset(&one, &target).unwrap();

        let conn = Connection::open(&target).unwrap();
        let title = |c: &Connection| -> String {
            c.query_row("SELECT title FROM notes WHERE id = 1", [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(title(&conn), "One");
        reset(&two, &target).unwrap();
        assert_eq!(title(&conn), "First");
        reset(&one, &target).unwrap();
        assert_eq!(title(&conn), "One");
    }
}
