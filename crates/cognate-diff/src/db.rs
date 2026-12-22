//! SQLite: building a database file from a snapshot, resetting a target's database to it,
//! and dumping a database after a replayed request.

use std::fs;
use std::path::Path;

use base64::Engine as _;
use rusqlite::backup::{Backup, StepResult};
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

/// Check the side files before SQLite has an opportunity to open a WAL or replay a
/// rollback journal. A dangling link, an inaccessible entry or an unknown header
/// also makes the database unsafe to restore.
fn no_side_files(path: &Path) -> Result<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut side = path.as_os_str().to_owned();
        side.push(suffix);
        match fs::symlink_metadata(&side) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error("can't inspect", Path::new(&side), e)),
            Ok(_) => {
                return Err(Error::Database(format!(
                    "SQLite {} has a {suffix} side file. Stop its users and close it cleanly in DELETE mode before replay.",
                    path.display()
                )));
            }
        }
    }
    Ok(())
}

/// The file name is data, including any URI delimiters. An immutable connection
/// does no recovery and does not create WAL side files. Its reported journal mode
/// need not reflect the on-disk mode, so read the actual file format versions.
fn rollback_header(path: &Path, allow_missing: bool) -> Result<()> {
    no_side_files(path)?;
    let meta = match fs::symlink_metadata(path) {
        Err(e) if allow_missing && e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_error("can't inspect", path, e)),
        Ok(meta) => meta,
    };
    if !meta.is_file() {
        return Err(Error::Database(format!(
            "SQLite replay needs a regular file at {}",
            path.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if meta.nlink() != 1 {
            return Err(Error::Database(format!(
                "SQLite replay needs a single file name for {}",
                path.display()
            )));
        }
    }
    if meta.len() == 0 {
        return Ok(());
    }

    // Do not open and close a separate std::fs::File here. On Unix that can
    // release a different SQLite connection's locks in the same process.
    let absolute = std::path::absolute(path).map_err(|e| io_error("can't resolve", path, e))?;
    let name = absolute
        .to_str()
        .ok_or_else(|| Error::Database("SQLite replay needs a UTF-8 path".to_owned()))?;
    #[cfg(windows)]
    let name = format!("/{}", name.replace('\\', "/"));
    let name = name
        .replace('%', "%25")
        .replace('?', "%3F")
        .replace('#', "%23");
    let check = Connection::open_with_flags(
        format!("file:{name}?immutable=1"),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_PRIVATE_CACHE,
    )?;
    let data = check.serialize("main").map_err(|e| {
        Error::Database(format!(
            "can't verify the SQLite header of {} before replay. WAL is unsupported: {e}",
            path.display()
        ))
    })?;
    if !data.starts_with(b"SQLite format 3\0") || data.get(18..20) != Some(&[1, 1][..]) {
        return Err(Error::Database(format!(
            "SQLite replay requires DELETE mode for {}. WAL and unknown file formats are unsupported.",
            path.display()
        )));
    }
    Ok(())
}

/// Hold the SQLite lock across the backup without leaving an SQL transaction
/// open on either connection. The backup API manages its own transactions.
fn exclusive(path: &Path, create: bool) -> Result<Connection> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_PRIVATE_CACHE;
    if create {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    no_side_files(path)?;
    let conn = Connection::open_with_flags(path, flags)?;
    conn.busy_handler(None)?;
    no_side_files(path)?;
    conn.execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; ROLLBACK;")
        .map_err(|e| {
            Error::Database(format!(
                "SQLite replay needs exclusive access to {}. Finish any active reader or writer first: {e}",
                path.display()
            ))
        })?;
    Ok(conn)
}

/// Restore through SQLite so a failed copy rolls back and idle connections
/// invalidate their cached pages on the next read.
pub fn reset(template: &Path, target: &Path) -> Result<()> {
    // Drop each serialized image before inspecting the next file. Validate both
    // before opening either for writing or creating a missing target.
    rollback_header(template, false)?;
    rollback_header(target, true)?;
    let source = exclusive(template, false)?;
    let mut dest = exclusive(target, true)?;
    let backup = Backup::new(&source, &mut dest)?;
    match backup.step(-1)? {
        StepResult::Done => Ok(()),
        _ => Err(Error::Database(format!(
            "SQLite could not finish restoring {}. Check for an active reader or writer.",
            target.display()
        ))),
    }
}

/// Every table's rows, `sqlite_sequence` included, with primary and foreign keys.
pub fn dump(path: &Path) -> Result<DbState> {
    // The harness dumps a cached template before the first reset.
    rollback_header(path, false)?;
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
    use std::path::PathBuf;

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

    fn pair(dir: &Path, reverse: bool) -> (PathBuf, PathBuf) {
        let one = dir.join("source%23#.sqlite");
        let two = dir.join("target.sqlite");
        for (path, n) in [(&one, 1), (&two, 2)] {
            let c = Connection::open(path).unwrap();
            c.execute_batch("CREATE TABLE items (n INTEGER)").unwrap();
            c.execute("INSERT INTO items VALUES (?)", [n]).unwrap();
        }
        if reverse { (two, one) } else { (one, two) }
    }

    fn files(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let data = fs::read(&path).unwrap();
                (path, data)
            })
            .collect()
    }

    #[test]
    fn reset_preserves_side_files_on_either_database() {
        for reverse in [false, true] {
            for suffix in ["-wal", "-shm", "-journal"] {
                let dir = tempfile::tempdir().unwrap();
                let (source, target) = pair(dir.path(), reverse);
                let side = dir.path().join(format!("target.sqlite{suffix}"));
                fs::write(side, b"pending recovery").unwrap();
                let before = files(dir.path());
                let error = reset(&source, &target).unwrap_err().to_string();
                assert!(error.contains(suffix), "{error}");
                assert_eq!(files(dir.path()), before);
            }
        }
    }

    #[test]
    fn a_wal_header_is_rejected_even_after_the_last_connection_closed() {
        for reverse in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (source, target) = pair(dir.path(), reverse);
            let path = dir.path().join("target.sqlite");
            let c = Connection::open(&path).unwrap();
            let mode: String = c
                .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
                .unwrap();
            assert_eq!(mode, "wal");
            c.execute("INSERT INTO items VALUES (3)", []).unwrap();
            let wal = dir.path().join("target.sqlite-wal");
            let shm = dir.path().join("target.sqlite-shm");
            assert!(wal.is_file() && shm.is_file());
            let pending = fs::read(&wal).unwrap();
            assert!(reset(&source, &target).is_err());
            assert_eq!(fs::read(&wal).unwrap(), pending);
            assert!(shm.is_file());
            drop(c);
            assert!(!wal.exists() && !shm.exists());
            let before = files(dir.path());
            assert_eq!(&before[&path][18..20], &[2, 2]);
            let error = reset(&source, &target).unwrap_err().to_string();
            assert!(error.contains("WAL"), "{error}");
            assert!(dump(&path).is_err());
            assert_eq!(files(dir.path()), before);
        }
    }

    #[test]
    fn an_active_reader_or_writer_prevents_reset_on_either_database() {
        for reverse in [false, true] {
            for begin in ["BEGIN", "BEGIN IMMEDIATE", "BEGIN EXCLUSIVE"] {
                let dir = tempfile::tempdir().unwrap();
                let (source, target) = pair(dir.path(), reverse);
                let before = files(dir.path());
                let owner = Connection::open(dir.path().join("target.sqlite")).unwrap();
                owner.execute_batch(begin).unwrap();
                let read = || {
                    owner
                        .query_row("SELECT n FROM items", [], |r| r.get::<_, i64>(0))
                        .unwrap()
                };
                assert_eq!(read(), 2);
                let error = reset(&source, &target).unwrap_err().to_string();
                assert!(error.contains("exclusive access"), "{begin}: {error}");
                assert_eq!(read(), 2);
                owner.execute_batch("ROLLBACK").unwrap();
                assert_eq!(files(dir.path()), before);
                reset(&source, &target).unwrap();
                assert_eq!(fs::read(&source).unwrap(), before[&source]);
                no_side_files(&source).unwrap();
                no_side_files(&target).unwrap();
            }
        }
    }

    /// An idle pooled connection sees both resets even when the two snapshots
    /// started with the same SQLite change counter.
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
        let counter = || {
            let data = fs::read(&target).unwrap();
            assert_eq!(data[24..28], data[92..96]);
            u32::from_be_bytes(data[24..28].try_into().unwrap())
        };
        assert_eq!(title(&conn), "One");
        let before = counter();
        reset(&two, &target).unwrap();
        assert_ne!(counter(), before);
        assert_eq!(title(&conn), "First");
        let before = counter();
        reset(&one, &target).unwrap();
        assert_ne!(counter(), before);
        assert_eq!(title(&conn), "One");
    }
}
