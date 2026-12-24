//! The journal mode of the app's SQLite file. PHP sets one only where config/database.php names
//! it; the framework's driver turns WAL on, which changes the file for PHP too and fails while
//! another connection holds it. The mode is asked for by the one the file has when the app starts:
//! that changes nothing and needs no lock.

use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;

use laravel::config::database::{Database, Source};

/// `configured`: the mode PHP sets on each connection.
pub(crate) fn keep_journal_mode(database: &mut Database, base: &Path, configured: Option<&str>) {
    for connection in database.connections.values_mut() {
        let Source::Url(url) = &mut connection.source else {
            continue;
        };
        let Some(path) = file_of(url) else {
            continue;
        };
        let mode = match configured {
            Some(mode) => mode.to_owned(),
            None => mode_of(&base.join(path)).to_owned(),
        };
        url.push(if url.contains('?') { '&' } else { '?' });
        url.push_str("journal_mode=");
        url.push_str(&mode);
    }
}

/// The path of a writable SQLite file whose URL names no journal mode.
fn file_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("sqlite:")?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let path = path.strip_prefix("//").unwrap_or(path);
    let skipped = query.split('&').any(|option| {
        option.starts_with("journal_mode=") || matches!(option, "mode=memory" | "mode=ro")
    });
    (!path.is_empty() && path != ":memory:" && !skipped).then(|| decoded(path))
}

/// The path as the framework reads it: `%20` is a space.
fn decoded(path: &str) -> String {
    let mut out = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let hex = (byte == b'%')
            .then(|| after.get(..2))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(hex.unwrap_or(byte));
        rest = if hex.is_some() { &after[2..] } else { after };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The mode in the file's header (bytes 18 and 19: 2 is WAL). A file that isn't there yet or is
/// empty gets the one SQLite gives a new file.
fn mode_of(path: &Path) -> &'static str {
    let mut header = Vec::new();
    let read = File::open(path).and_then(|file| file.take(100).read_to_end(&mut header));
    match read {
        Err(e) if e.kind() == ErrorKind::NotFound => "delete",
        Err(e) => panic!(
            "the journal mode of the database {} can't be read: {e}",
            path.display()
        ),
        Ok(0) => "delete",
        Ok(_) => match (header.get(..16), header.get(18..20)) {
            (Some(b"SQLite format 3\0"), Some([2, 2])) => "wal",
            (Some(b"SQLite format 3\0"), Some([1, 1])) => "delete",
            _ => panic!(
                "the journal mode of the database {} can't be read: its header isn't SQLite's",
                path.display()
            ),
        },
    }
}

#[cfg(test)]
mod tests {
    use laravel::config::database::ConnectionConfig;

    use super::*;

    fn url_of(url: &str, base: &Path, configured: Option<&str>) -> String {
        let mut database = Database::default();
        database.add_connection("sqlite", ConnectionConfig::new(url));
        keep_journal_mode(&mut database, base, configured);
        match &database.connections["sqlite"].source {
            Source::Url(url) => url.clone(),
            _ => unreachable!(),
        }
    }

    #[test]
    fn the_file_keeps_its_journal_mode() {
        let dir = std::env::temp_dir().join(format!("journal-mode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let header = |mode: u8| {
            let mut header = b"SQLite format 3\0\x10\0".to_vec();
            header.extend([mode; 2]);
            header.resize(100, 0);
            header
        };
        std::fs::write(dir.join("wal it is.db"), header(2)).unwrap();
        std::fs::write(dir.join("rollback.db"), header(1)).unwrap();
        std::fs::write(dir.join("empty.db"), "").unwrap();
        std::fs::write(dir.join("other.db"), "not a database").unwrap();
        for (url, configured, added) in [
            ("sqlite:wal%20it%20is.db", None, "?journal_mode=wal"),
            ("sqlite://rollback.db?mode=rwc", None, "&journal_mode=delete"),
            ("sqlite:rollback.db", Some("WAL"), "?journal_mode=WAL"),
            ("sqlite:empty.db", None, "?journal_mode=delete"),
            ("sqlite:none.db", None, "?journal_mode=delete"),
            ("sqlite::memory:", Some("WAL"), ""),
            ("sqlite:rollback.db?journal_mode=off", None, ""),
            ("postgres://localhost/app", Some("WAL"), ""),
        ] {
            assert_eq!(url_of(url, &dir, configured), format!("{url}{added}"));
        }
        let other = std::panic::catch_unwind(|| url_of("sqlite:other.db", &dir, None));
        assert!(other.is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
