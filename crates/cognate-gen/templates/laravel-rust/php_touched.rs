//! Whether a request has done anything yet that running it again would do twice.
//!
//! A request whose code stops where only PHP knows the answer (`crate::php::not_translated`) goes
//! to PHP from the start, as it came, but only when this app has done nothing for it so far
//! ([`hands_over`]). What the code does is watched while it runs, not worked out before: everything
//! with an effect says so first ([`touch`]), and a request nothing is known of is never sent on.
//!
//! - A statement counts when it isn't a plain `SELECT` ([`sql_kind`]): what isn't known to only
//!   read counts as a write.
//! - A write inside a transaction counts with its `COMMIT`. A transaction that was rolled back left
//!   nothing behind; one whose end isn't known did.
//! - What a session is given is kept with the response, so it doesn't count: a request that goes to
//!   PHP keeps nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use laravel::db::QueryInfo;

/// What is known of one request.
#[derive(Debug, Default)]
struct Trace {
    /// The first thing it did that can't be taken back.
    touched: Option<&'static str>,
    /// Its code stopped where only PHP knows the answer.
    stopped: bool,
    /// The connections with a transaction open, and whether it wrote.
    open: BTreeMap<String, bool>,
    /// The connections with a transaction that wrote and was rolled back.
    undone: BTreeSet<String>,
    /// The [`unmarked`] writes of the route that PHP may make again.
    dates_again: &'static [&'static str],
    /// The connection and the table of each such write that was made.
    dated: BTreeSet<(String, String)>,
    /// How the route takes what it reads.
    reads: Reads,
    /// [`hands_over`] said yes. This app still saves its own session, which PHP doesn't know.
    settled: bool,
}

/// How a route takes a stored value the app can't hold.
#[derive(Debug, Clone, Copy, Default)]
pub struct Reads {
    /// No code of it looks at a date it reads after its first effect.
    pub dates_untaken: bool,
    /// It reads JSON before one that it may use after it.
    pub json_first: bool,
}

type Shared = Arc<Mutex<Trace>>;

tokio::task_local! {
    static REQUEST: Shared;
    /// The write [`unmarked`] names, and its one statement, once it was seen.
    static UNMARKED: (&'static str, Mutex<Option<String>>);
}

fn trace<T>(f: impl FnOnce(MutexGuard<'_, Trace>) -> T) -> Option<T> {
    REQUEST
        .try_with(|trace| f(trace.lock().unwrap_or_else(PoisonError::into_inner)))
        .ok()
}

/// Runs a request, watched. `dates_again`: the [`unmarked`] writes that set what no code of its
/// route reads. The others count as any write does.
pub async fn watched<F: Future>(
    dates_again: &'static [&'static str],
    reads: Reads,
    request: F,
) -> F::Output {
    let trace = Trace {
        dates_again,
        reads,
        ..Trace::default()
    };
    REQUEST.scope(Arc::new(Mutex::new(trace)), request).await
}

/// The request is about to do something that can't be taken back.
pub fn touch(what: &'static str) {
    trace(|mut trace| {
        trace.touched.get_or_insert(what);
    });
}

/// The request's code stopped where only PHP knows the answer.
pub fn stopped() {
    trace(|mut trace| trace.stopped = true);
}

/// `write` updates the times of a row of its own and nothing else. `name` has the model and the
/// columns. On a route whose code doesn't read them ([`watched`]) doing it twice leaves what doing it
/// once does: the first statement in it doesn't count, when it is an `UPDATE` on the default
/// connection outside a transaction. Any other does.
pub async fn unmarked<F: IntoFuture>(name: &'static str, write: F) -> F::Output {
    UNMARKED.scope((name, Mutex::new(None)), write.into_future()).await
}

/// A stored date this app can't hold is as good as any other now: the request did something, so
/// PHP can't take it over, and no code of its route looks at a date it reads from here on. PHP
/// reads such a column only when the code asks for it.
pub fn date_untaken() -> bool {
    trace(|trace| trace.reads.dates_untaken && trace.touched.is_some()).unwrap_or(false)
}

/// Whether stored JSON has to be looked at as it is read: the route may use it after an effect, when
/// PHP can't take the request over any more, and nothing was done so far.
pub fn json_first() -> bool {
    trace(|trace| trace.reads.json_first && trace.touched.is_none()).unwrap_or(false)
}

/// Whether PHP answers the request instead, from the start: its code stopped, and it did nothing.
pub async fn hands_over() -> bool {
    if crate::php::check_json_gap().is_err() {
        stopped();
    }
    let undone = trace(|trace| {
        let open = trace.open.values().any(|wrote| *wrote);
        (trace.stopped && trace.touched.is_none() && !open)
            .then(|| (trace.undone.clone(), trace.dated.clone()))
    });
    let Some((undone, dated)) = undone.flatten() else {
        return false;
    };
    for (connection, table) in dated {
        if !only_dates(&connection, &table).await {
            touch("a table with a trigger");
            return false;
        }
    }
    for connection in undone {
        if !rolls_back(&connection).await {
            touch("a table a rollback doesn't reach");
            return false;
        }
    }
    trace(|mut trace| trace.settled = true);
    true
}

/// Whether an `UPDATE` of the table does nothing but that: it has no trigger, nor a rule of
/// PostgreSQL's. MySQL shows a trigger only to a user with the privilege for it.
async fn only_dates(connection: &str, table: &str) -> bool {
    let Ok(connection) = laravel::db::connection(connection) else {
        return false;
    };
    if table.is_empty() || !table.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return false;
    }
    let sql = match connection.driver() {
        laravel::db::Driver::Postgres => "ON_PGSQL",
        laravel::db::Driver::MySql | laravel::db::Driver::MariaDb => "ON_MYSQL",
        laravel::db::Driver::Sqlite => "ON_SQLITE",
    };
    let more = connection
        .query(laravel::db::AssertSqlSafe(sql.replace("TABLE", table)))
        .select()
        .await
        .ok()
        .and_then(|rows| rows.first().and_then(|row| row.try_get::<i64>("n").ok()));
    more == Some(0)
}

/// Whether a rollback undoes a write to any table of the connection's database. MySQL has engines
/// without transactions.
async fn rolls_back(connection: &str) -> bool {
    let Ok(connection) = laravel::db::connection(connection) else {
        return false;
    };
    if !matches!(connection.driver(), laravel::db::Driver::MySql | laravel::db::Driver::MariaDb) {
        return true;
    }
    let others = connection
        .query("select count(*) as n from information_schema.tables where table_schema = database() and engine is not null and engine <> 'InnoDB'")
        .select()
        .await
        .ok()
        .and_then(|rows| rows.first().and_then(|row| row.try_get::<i64>("n").ok()));
    others == Some(0)
}

/// Has the app's connections say what they are about to run (`src/app.rs`).
pub fn watch(database: &laravel::db::DatabaseManager) {
    database.before_executing(|query| {
        see(query);
        Ok(())
    });
    database.before_starting_transaction(|connection, level| {
        if level == 0 {
            trace(|mut trace| {
                // The end of the one before it isn't known.
                if trace.open.insert(connection.to_owned(), false) == Some(true) {
                    trace.touched.get_or_insert("a transaction");
                }
            });
        }
        Ok(())
    });
    database.listen(|query| match query.sql.as_str() {
        "COMMIT" => {
            trace(|mut trace| {
                if trace.open.remove(&query.connection) == Some(true) {
                    trace.touched.get_or_insert("a transaction");
                }
            });
        }
        "ROLLBACK" => {
            trace(|mut trace| {
                if trace.open.remove(&query.connection) == Some(true) {
                    trace.undone.insert(query.connection.clone());
                }
            });
        }
        _ => {}
    });
}

fn see(query: &QueryInfo) {
    let mysql = matches!(query.driver, laravel::db::Driver::MySql | laravel::db::Driver::MariaDb);
    let kind = sql_kind(&query.sql, mysql);
    if kind == Sql::Read || saves_own_session(&query.sql) {
        return;
    }
    if kind == Sql::Write && query.joined_transaction {
        trace(|mut trace| match trace.open.get_mut(&query.connection) {
            Some(wrote) => *wrote = true,
            None => {
                trace.touched.get_or_insert("a statement");
            }
        });
        return;
    }
    if kind == Sql::Write
        && !query.joined_transaction
        && query.sql.trim_start().get(..6).is_some_and(|word| word.eq_ignore_ascii_case("update"))
        && query.connection == laravel::db::manager().default_connection_name()
        && passes_unmarked(&query.sql)
    {
        let table = updated(&query.sql, mysql).unwrap_or_default().to_owned();
        trace(|mut trace| trace.dated.insert((query.connection.clone(), table)));
        return;
    }
    touch("a statement");
}

/// This app saves its own session for a request that goes to PHP.
fn saves_own_session(sql: &str) -> bool {
    let table = &laravel::config().session.table;
    trace(|trace| trace.settled).unwrap_or(false)
        && sql.contains(table.rsplit('.').next().unwrap_or(table))
}

/// The table an `UPDATE` names, without its schema.
fn updated(sql: &str, mysql: bool) -> Option<&str> {
    let words = words(sql, mysql)?;
    let mut table = words.get(1)?;
    for word in &words[2..] {
        if !word.dotted {
            break;
        }
        table = word;
    }
    Some(table.text)
}

/// [`unmarked`] lets the statement pass on this route: it is the first one, or that one sent again.
fn passes_unmarked(sql: &str) -> bool {
    let again = trace(|trace| trace.dates_again).unwrap_or_default();
    UNMARKED
        .try_with(|(name, seen)| {
            if !again.contains(name) {
                return false;
            }
            let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
            seen.get_or_insert_with(|| sql.to_owned()) == sql
        })
        .unwrap_or(false)
}

/// What a statement does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sql {
    /// It reads, and nothing else.
    Read,
    /// It writes rows or locks them: a rollback takes it back.
    Write,
    /// Anything else, or not known.
    Other,
}

/// The functions that only compute, and the words a `(` may follow.
const KNOWN: &[&str] = &[
SQL_KNOWN];

/// A word of a statement.
struct Word<'a> {
    text: &'a str,
    quoted: bool,
    /// A `(` follows.
    call: bool,
    /// It follows a dot.
    dotted: bool,
}

impl Word<'_> {
    fn is(&self, word: &str) -> bool {
        !self.quoted && self.text.eq_ignore_ascii_case(word)
    }
}

/// The words of a statement outside its texts; `None` where they can't be told.
fn words(sql: &str, mysql: bool) -> Option<Vec<Word<'_>>> {
    let b = sql.as_bytes();
    let mut out: Vec<Word> = Vec::new();
    let (mut i, mut after_word, mut dot) = (0, false, false);
    while i < b.len() {
        let start = i;
        match b[i] {
            c if c.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            quote @ (b'\'' | b'"' | b'`') => {
                // `E'..'` and `U&"..".
                if start > 0 && (b[start - 1].is_ascii_alphanumeric() || b[start - 1] == b'&') {
                    return None;
                }
                i += 1;
                loop {
                    match b.get(i)? {
                        b'\\' if mysql && quote != b'`' => i += 2,
                        c if *c == quote && b.get(i + 1) == Some(&quote) => i += 2,
                        c if *c == quote => break,
                        _ => i += 1,
                    }
                }
                i += 1;
                after_word = quote != b'\'';
                if after_word {
                    let text = sql.get(start + 1..i - 1)?;
                    out.push(Word { text, quoted: true, call: false, dotted: dot });
                }
            }
            b'-' if b.get(i + 1) == Some(&b'-') => return None,
            b'/' if b.get(i + 1) == Some(&b'*') => return None,
            b'#' | b'@' if mysql => return None,
            b';' if sql[i + 1..].trim().is_empty() => break,
            b';' => return None,
            b'$' => {
                i += 1;
                if !b.get(i)?.is_ascii_digit() {
                    return None;
                }
                while b.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
                after_word = false;
            }
            c if c.is_ascii_alphabetic() || c == b'_' || !c.is_ascii() => {
                while b.get(i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || !c.is_ascii()) {
                    i += 1;
                }
                let text = sql.get(start..i)?;
                out.push(Word { text, quoted: false, call: false, dotted: dot });
                after_word = true;
            }
            c if c.is_ascii_digit() => {
                while b.get(i).is_some_and(u8::is_ascii_alphanumeric) {
                    i += 1;
                }
                after_word = false;
            }
            c => {
                if c == b'(' && after_word {
                    out.last_mut()?.call = true;
                }
                i += 1;
                dot = c == b'.' && after_word;
                after_word = false;
                continue;
            }
        }
        dot = false;
    }
    Some(out)
}

/// What `sql` does. Only what is known to read does that: a function that isn't in [`KNOWN`] may
/// do anything (`nextval`, `pg_advisory_lock`, `GET_LOCK`), and so may a statement that starts with
/// another word.
pub fn sql_kind(sql: &str, mysql: bool) -> Sql {
    let Some(words) = words(sql, mysql) else {
        return Sql::Other;
    };
    let Some(first) = words.first() else {
        return Sql::Other;
    };
    let any = |list: &[&str]| words.iter().any(|w| !w.dotted && list.iter().any(|l| w.is(l)));
    let reads = first.is("select") || first.is("with");
    let writes = ["insert", "update", "delete", "replace"].iter().any(|w| first.is(w));
    if first.is("savepoint") || first.is("release") || first.is("rollback") && any(&["to"]) {
        return Sql::Read;
    }
    if !reads && !writes {
        return Sql::Other;
    }
    for (i, word) in words.iter().enumerate().filter(|(_, w)| w.call) {
        // `insert into "books" ("title")`.
        let mut table = i;
        while words[table].dotted && table > 0 {
            table -= 1;
        }
        let columns = table > 0 && words[table - 1].is("into");
        if !columns && (word.quoted || word.dotted || !KNOWN.iter().any(|k| word.is(k))) {
            return Sql::Other;
        }
    }
    if writes {
        return Sql::Write;
    }
    let changes = any(&["insert", "update", "delete", "merge"]);
    if any(&["call", "do", "execute", "procedure", "create", "alter", "drop", "truncate", "outfile", "dumpfile"])
        || !changes && any(&["into", "set"])
    {
        Sql::Other
    } else if changes || any(&["for", "lock", "share", "replace"]) && !only_calls(&words) {
        Sql::Write
    } else {
        Sql::Read
    }
}

/// Every `for`, `lock`, `share` and `replace` is a function's name.
fn only_calls(words: &[Word]) -> bool {
    words
        .iter()
        .filter(|w| !w.dotted && ["for", "lock", "share", "replace"].iter().any(|l| w.is(l)))
        .all(|w| w.is("replace") && w.call)
}

#[cfg(test)]
mod tests {
    use super::{Sql, sql_kind, updated};

    #[test]
    fn an_update_names_its_table() {
        for (sql, mysql, table) in [
            (r#"update "keys" set "seen_at" = $1 where "id" = $2"#, false, Some("keys")),
            (r#"UPDATE "north"."keys" SET "seen_at" = $1"#, false, Some("keys")),
            ("update `keys` set `seen_at` = ?", true, Some("keys")),
            ("update keys set a.b = 1", false, Some("keys")),
            ("update", false, None),
        ] {
            assert_eq!(updated(sql, mysql), table, "{sql}");
        }
    }

    #[test]
    fn only_a_plain_select_only_reads() {
        for (sql, mysql, does) in [
SQL_CASES        ] {
            assert_eq!(sql_kind(sql, mysql), does, "{sql}");
        }
    }
}
