//! Where the runtime of an app with routes in PHP does something that can't be taken back. Each
//! place says so first ([`crate::ir::BridgeWiring::leaves_routes`]): a request whose code stops goes
//! to PHP only when none of them ran for it (`templates/laravel-rust/php_touched.rs`).
//!
//! The database isn't here: its own hooks see every statement.

use super::OutFile;

/// A line written before the one line of a file that has an effect.
#[derive(Debug, Clone, Copy)]
pub struct Mark {
    /// The generated file, which not every app has.
    pub path: &'static str,
    /// What the effect starts with, once in the file.
    pub at: &'static str,
    pub mark: &'static str,
    /// Only some apps have it in the file.
    pub sometimes: bool,
}

/// The Rust target's.
pub const RUST: &[Mark] = &[
    Mark {
        path: "src/http_client.rs",
        at: "        let url = self.target();\n        let Some(retry)",
        mark: "        crate::php::touch(\"an HTTP request\");\n",
        sometimes: false,
    },
    Mark {
        path: "src/http/rules.rs",
        at: "    let mut directories = std::fs::DirBuilder::new();\n",
        mark: "    crate::php::touch(\"a file\");\n",
        sometimes: true,
    },
    Mark {
        path: "src/http/handlers/storage.rs",
        at: "    if let Some(parent) = location.parent() {\n",
        mark: "    crate::php::touch(\"a file\");\n",
        sometimes: true,
    },
    Mark {
        path: "src/console_php.rs",
        at: "    let mut builder = std::fs::DirBuilder::new();\n",
        mark: "    crate::php::touch(\"a file\");\n",
        sometimes: true,
    },
    Mark {
        path: "src/console_php.rs",
        at: "    let mut target = std::fs::File::create(to)\n",
        mark: "    crate::php::touch(\"a file\");\n",
        sometimes: true,
    },
    Mark {
        path: "src/queueing.rs",
        at: "    let mut pending = laravel::queue::dispatch(job)",
        mark: "    crate::php::touch(\"a job\");\n",
        sometimes: false,
    },
    Mark {
        path: "src/bridge.rs",
        at: "        let written = bridge\n",
        mark: "        crate::php::touch(\"PHP's session\");\n",
        sometimes: true,
    },
    Mark {
        path: "src/bridge.rs",
        at: "    Ok(bridge.call(service, method, args).await?)\n",
        mark: "    crate::php::touch(\"a call of PHP's code\");\n",
        sometimes: true,
    },
    Mark {
        path: "src/php_session.rs",
        at: "        let saved = bridge\n",
        mark: "        crate::php::touch(\"PHP's session\");\n",
        sometimes: false,
    },
    Mark {
        path: "src/php_session.rs",
        at: "        match bridge\n",
        mark: "        crate::php::touch(\"PHP's session\");\n",
        sometimes: false,
    },
    Mark {
        path: "src/php_session.rs",
        at: "            let again = bridge\n",
        mark: "            crate::php::touch(\"PHP's session\");\n",
        sometimes: false,
    },
    // It ends the session.
    Mark {
        path: "src/php_session.rs",
        at: "    let touched = bridge\n        .session_touch_user(&cookie_header(request),",
        mark: "    crate::php::touch(\"PHP's session\");\n",
        sometimes: true,
    },
    // The touch that saves it: the flash is gone then, and a remembered visitor has another ID.
    Mark {
        path: "src/php_session.rs",
        at: "    let mut unread = None;\n",
        mark: "    if !held && !touched.held && !touched.released && (touched.flash_consumed || cookies.contains(\"remember_\")) {\n        crate::php::touch(\"PHP's session\");\n    }\n",
        sometimes: false,
    },
];

/// Writes the marks into the files of a target.
pub fn mark(files: &mut [OutFile], marks: &[Mark]) {
    for m in marks {
        let Some(file) = files.iter_mut().find(|f| f.path == m.path) else {
            continue;
        };
        let found = file.contents.matches(m.at).count();
        assert!(
            found == 1 || found == 0 && m.sometimes,
            "{} times in {}: {}",
            found,
            m.path,
            m.at
        );
        file.contents = file.contents.replace(m.at, &format!("{}{}", m.mark, m.at));
    }
}

/// `s` with its one `at` as `with`.
pub fn swap(s: &str, at: &str, with: &str) -> String {
    assert_eq!(s.matches(at).count(), 1, "{at}");
    s.replace(at, with)
}

/// The functions known only to compute, for the runtimes of both targets.
pub const SQL_KNOWN: &str = include_str!("../../templates/sql_words.txt");

/// Statements, whether the database is MySQL, and what they do, for the tests of both.
pub const SQL_CASES: &[(&str, bool, &str)] = &[
    (
        "select * from \"books\" where \"id\" = $1 limit 1",
        false,
        "Read",
    ),
    (
        "select `books`.*, count(*) as `n` from `books` where `name` in (?, ?)",
        true,
        "Read",
    ),
    (
        "select exists(select * from \"books\") as \"exists\"",
        false,
        "Read",
    ),
    (
        "with recent as (select 1) select * from recent",
        false,
        "Read",
    ),
    (
        "select 'insert; nextval(1)' as \"for update\"",
        false,
        "Read",
    ),
    (
        "select replace(\"name\", 'a', 'b') from \"books\";",
        false,
        "Read",
    ),
    (
        "select \"for\", b.lock, b.\"update\" from \"books\" as b",
        false,
        "Read",
    ),
    ("select 'it''s \\' as x", false, "Read"),
    ("select 'a\\' into outfile \\'' as x", true, "Read"),
    ("savepoint laravel_savepoint_1", false, "Read"),
    (
        "insert into \"books\" (\"name\") values ($1) returning \"id\"",
        false,
        "Write",
    ),
    (
        "insert into `books` (`name`) values (?) on duplicate key update `name` = values(`name`)",
        true,
        "Write",
    ),
    (
        "update \"books\" set \"n\" = \"n\" + 1 where \"id\" = $2",
        false,
        "Write",
    ),
    ("delete from \"books\"", false, "Write"),
    (
        "select * from \"books\" where \"id\" = $1 for update",
        false,
        "Write",
    ),
    ("select * from `books` lock in share mode", true, "Write"),
    (
        "with gone as (delete from \"books\" returning *) select * from gone",
        false,
        "Write",
    ),
    ("select nextval('books_id_seq')", false, "Other"),
    ("select setval('books_id_seq', 3)", false, "Other"),
    ("select pg_advisory_lock(1)", false, "Other"),
    ("select pg_catalog.pg_advisory_xact_lock(1)", false, "Other"),
    ("select \"nextval\"('books_id_seq')", false, "Other"),
    ("select GET_LOCK('a', 1)", true, "Other"),
    ("select * into copy from \"books\"", false, "Other"),
    ("select 1; delete from books", false, "Other"),
    ("select 1 -- 'x\n from books", false, "Other"),
    ("select 1 /* ' */ from books", false, "Other"),
    ("select E'\\'' , nextval('x')", false, "Other"),
    ("select $$ ' $$, nextval('x')", false, "Other"),
    ("select @n := @n + 1", true, "Other"),
    (
        "insert into \"books\" (\"n\") values (nextval('x'))",
        false,
        "Other",
    ),
    ("call restock(1)", true, "Other"),
    ("do $$ begin end $$", false, "Other"),
    ("set names utf8mb4", true, "Other"),
    ("create table t (id int)", true, "Other"),
    ("truncate \"books\"", false, "Other"),
    ("lock tables books write", true, "Other"),
    ("explain analyze delete from books", false, "Other"),
    ("", false, "Other"),
];

/// How many triggers, and on PostgreSQL rules, an `UPDATE` of the table `TABLE` may run, as `n`: by
/// driver. PostgreSQL counts the table of that name in any schema. MySQL shows a user without the
/// `TRIGGER` privilege none, which counts as one.
pub const MORE_THAN_ROWS: [(&str, &str); 3] = [
    (
        "ON_PGSQL",
        "select count(*) as n from pg_catalog.pg_class c where c.relname = 'TABLE' and (c.relhasrules or exists (select 1 from pg_catalog.pg_trigger t where t.tgrelid = c.oid and not t.tgisinternal))",
    ),
    (
        "ON_MYSQL",
        "select case when (select count(*) from information_schema.user_privileges where privilege_type = 'TRIGGER') + (select count(*) from information_schema.schema_privileges where privilege_type = 'TRIGGER' and database() like table_schema) + (select count(*) from information_schema.table_privileges where privilege_type = 'TRIGGER' and table_schema = database() and table_name = 'TABLE') = 0 then 1 else (select count(*) from information_schema.triggers where event_object_schema = database() and event_object_table = 'TABLE') end as n",
    ),
    (
        "ON_SQLITE",
        "select count(*) as n from sqlite_master where type = 'trigger' and lower(tbl_name) = lower('TABLE')",
    ),
];

/// `src/php_touched.rs`.
pub fn touched_rs(sqlite: bool) -> String {
    use std::fmt::Write as _;
    let mut words = String::new();
    for line in SQL_KNOWN.lines() {
        let line: Vec<String> = line.split(' ').map(|w| format!("\"{w}\",")).collect();
        let _ = writeln!(words, "    {}", line.join(" "));
    }
    let mut cases = String::new();
    for (sql, mysql, does) in SQL_CASES {
        let sql = crate::names::string_literal(sql);
        let _ = writeln!(cases, "            ({sql}, {mysql}, Sql::{does}),");
    }
    let s = include_str!("../../templates/laravel-rust/php_touched.rs");
    let s = swap(s, "SQL_KNOWN];", &format!("{words}];"));
    let mut s = swap(&s, "SQL_CASES        ]", &format!("{cases}        ]"));
    for (at, sql) in MORE_THAN_ROWS {
        s = swap(&s, at, sql);
    }
    if sqlite {
        s.push_str(include_str!(
            "../../templates/laravel-rust/php_touched_tests.rs"
        ));
    }
    format!("{}\n{s}", super::laravel_rust::HEADER)
}
