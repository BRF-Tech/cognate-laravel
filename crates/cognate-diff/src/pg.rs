//! PostgreSQL (experimental): resetting a target's database to a recorded snapshot and
//! dumping it after a replayed request, through the `psql` client.
//!
//! Each snapshot is built once into a template database `cognate_snap_<hash>` (the recorded
//! `pg_dump --schema-only`, then every table's rows through `json_populate_recordset`, then
//! the sequences). A target's database is reset with
//! `DROP DATABASE ... WITH (FORCE); CREATE DATABASE <target> TEMPLATE cognate_snap_<hash>`.
//! The harness only ever creates or drops databases whose names start with `cognate_`.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::process::{Command, Stdio};

use serde_json::{Map, Value};

use crate::snapshot::{DbState, ForeignKey, Snapshot, table_from_json};
use crate::{Error, Result};

/// Connection settings, from the same `DB_*` variables the PHP targets get.
#[derive(Debug, Clone)]
pub struct PgConn {
    pub host: String,
    pub port: String,
    pub user: String,
    pub password: Option<String>,
    pub psql: String,
}

/// Database names the harness may create and drop.
pub fn check_name(name: &str) -> Result<()> {
    let ok = name.len() <= 63
        && name.starts_with("cognate_")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(Error::Database(format!(
            "refusing to touch database {name:?}: the harness only manages databases named cognate_[a-z0-9_]*"
        )))
    }
}

fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// `schema.table` as a quoted identifier.
fn qualified(name: &str) -> String {
    match name.split_once('.') {
        Some((s, t)) => format!("{}.{}", ident(s), ident(t)),
        None => ident(name),
    }
}

fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// A dollar-quoted literal whose tag doesn't occur in the text.
fn dollar(text: &str) -> String {
    let mut n = 0u32;
    loop {
        let tag = format!("$cognate{n}$");
        if !text.contains(&tag) {
            return format!("{tag}{text}{tag}");
        }
        n += 1;
    }
}

impl PgConn {
    pub fn from_env(env: &BTreeMap<String, String>) -> Self {
        let get = |k: &str, d: &str| {
            env.get(k)
                .filter(|v| !v.is_empty())
                .cloned()
                .unwrap_or_else(|| d.to_owned())
        };
        PgConn {
            host: get("DB_HOST", "127.0.0.1"),
            port: get("DB_PORT", "5432"),
            user: get("DB_USERNAME", "postgres"),
            password: env.get("DB_PASSWORD").filter(|v| !v.is_empty()).cloned(),
            psql: get("COGNATE_DIFF_PSQL", "psql"),
        }
    }

    fn command(&self, db: &str, extra: &[&str]) -> Command {
        let mut cmd = Command::new(&self.psql);
        cmd.args([
            "-X",
            "-q",
            "-v",
            "ON_ERROR_STOP=1",
            "-h",
            self.host.as_str(),
            "-p",
            self.port.as_str(),
            "-U",
            self.user.as_str(),
            "-d",
            db,
        ])
        .args(extra)
        .env("PGCONNECT_TIMEOUT", "10")
        .env_remove("PGPASSWORD");
        if let Some(p) = &self.password {
            cmd.env("PGPASSWORD", p);
        }
        cmd
    }

    /// Runs a script statement by statement (so `CREATE DATABASE` works), feeding it on stdin.
    pub fn exec(&self, db: &str, sql: &str) -> Result<()> {
        self.run(db, &["-f", "-"], sql).map(|_| ())
    }

    /// Runs a query and returns its rows: unaligned, tuples only, fields split by a tab and
    /// records by NUL (row text may hold newlines: `json_agg` writes them).
    pub fn query(&self, db: &str, sql: &str) -> Result<Vec<Vec<String>>> {
        let out = self.run(db, &["-A", "-t", "-0", "-F", "\t", "-f", "-"], sql)?;
        Ok(out
            .split('\0')
            .map(|r| r.trim_matches('\n'))
            .filter(|r| !r.is_empty())
            .map(|r| r.split('\t').map(str::to_owned).collect())
            .collect())
    }

    fn run(&self, db: &str, extra: &[&str], stdin: &str) -> Result<String> {
        let mut child = self
            .command(db, extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Database(format!("can't run {}: {e}", self.psql)))?;
        let mut input = child.stdin.take().expect("piped stdin");
        let script = stdin.to_owned();
        let writer = std::thread::spawn(move || input.write_all(script.as_bytes()));
        let out = child
            .wait_with_output()
            .map_err(|e| Error::Database(format!("psql: {e}")))?;
        let _ = writer.join();
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(Error::Database(format!(
                "psql on {db} failed: {}",
                err.trim().chars().take(800).collect::<String>()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub fn database_exists(&self, name: &str) -> Result<bool> {
        let rows = self.query(
            "postgres",
            &format!(
                "SELECT 1 FROM pg_database WHERE datname = {}",
                literal(name)
            ),
        )?;
        Ok(!rows.is_empty())
    }

    pub fn drop_database(&self, name: &str) -> Result<()> {
        check_name(name)?;
        self.exec(
            "postgres",
            &format!("DROP DATABASE IF EXISTS {} WITH (FORCE);\n", ident(name)),
        )
    }

    /// Builds `template` from a snapshot unless a complete build is already there.
    pub fn build_template(&self, template: &str, ddl_sql: &str, snapshot: &Snapshot) -> Result<()> {
        check_name(template)?;
        if self.database_exists(template)? {
            return Ok(());
        }
        let building = format!("{}_b", &template[..template.len().min(61)]);
        check_name(&building)?;
        self.drop_database(&building)?;
        self.exec(
            "postgres",
            &format!("CREATE DATABASE {} TEMPLATE template0;\n", ident(&building)),
        )?;
        // pg_dump writes `CREATE SCHEMA public` only when it isn't the default one; a fresh
        // database already has it.
        let ddl = ddl_sql.replace("\nCREATE SCHEMA public;\n", "\n");
        self.exec(&building, &ddl)
            .map_err(|e| Error::Database(format!("schema of snapshot: {e}")))?;
        let mut data = String::from("SET session_replication_role = replica;\n");
        for (name, table) in &snapshot.state.tables {
            if table.rows.is_empty() {
                continue;
            }
            let rows: Vec<Value> = table
                .rows
                .iter()
                .map(|r| Value::Object(Map::from_iter(table.row_map(r))))
                .collect();
            let json = Value::Array(rows).to_string();
            data.push_str(&format!(
                "INSERT INTO {q} OVERRIDING SYSTEM VALUE SELECT * FROM json_populate_recordset(NULL::{q}, {}::json);\n",
                dollar(&json),
                q = qualified(name)
            ));
        }
        for (name, last) in &snapshot.state.sequences {
            if let Some(v) = last {
                data.push_str(&format!(
                    "SELECT pg_catalog.setval({}::regclass, {v}, true);\n",
                    literal(&qualified(name))
                ));
            }
        }
        self.exec(&building, &data)
            .map_err(|e| Error::Database(format!("rows of snapshot: {e}")))?;
        self.exec(
            "postgres",
            &format!(
                "ALTER DATABASE {} RENAME TO {};\n",
                ident(&building),
                ident(template)
            ),
        )
    }

    /// Resets `target` to a copy of `template`.
    pub fn reset(&self, template: &str, target: &str) -> Result<()> {
        check_name(template)?;
        check_name(target)?;
        self.exec(
            "postgres",
            &format!(
                "DROP DATABASE IF EXISTS {t} WITH (FORCE);\nCREATE DATABASE {t} TEMPLATE {s};\n",
                t = ident(target),
                s = ident(template)
            ),
        )
    }

    /// Every table in every non-system schema, with primary keys, single-column foreign keys
    /// and sequence values.
    pub fn dump(&self, db: &str) -> Result<DbState> {
        const SYSTEM: &str = "('pg_catalog', 'information_schema', 'pg_toast')";
        let meta = self.query(
            db,
            &format!(
                "SELECT 'p', n.nspname || '.' || c.relname, a.attname, lpad(array_position(con.conkey, a.attnum)::text, 4, '0') FROM pg_constraint con JOIN pg_class c ON c.oid = con.conrelid JOIN pg_namespace n ON n.oid = c.relnamespace JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = ANY (con.conkey) WHERE con.contype = 'p' AND n.nspname NOT IN {SYSTEM}
UNION ALL SELECT 'f', n.nspname || '.' || c.relname, a.attname, fn.nspname || '.' || fc.relname || chr(9) || fa.attname FROM pg_constraint con JOIN pg_class c ON c.oid = con.conrelid JOIN pg_namespace n ON n.oid = c.relnamespace JOIN pg_class fc ON fc.oid = con.confrelid JOIN pg_namespace fn ON fn.oid = fc.relnamespace JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = con.conkey[1] JOIN pg_attribute fa ON fa.attrelid = fc.oid AND fa.attnum = con.confkey[1] WHERE con.contype = 'f' AND array_length(con.conkey, 1) = 1 AND n.nspname NOT IN {SYSTEM}
UNION ALL SELECT 's', schemaname || '.' || sequencename, coalesce(last_value::text, ''), '' FROM pg_sequences WHERE schemaname NOT IN {SYSTEM}
ORDER BY 1, 2, 4"
            ),
        )?;
        let mut columns: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut state = DbState::default();
        let mut pks: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut fks: BTreeMap<String, Vec<ForeignKey>> = BTreeMap::new();
        for row in &meta {
            let f = |i: usize| row.get(i).cloned().unwrap_or_default();
            match f(0).as_str() {
                "p" => pks.entry(f(1)).or_default().push(f(2)),
                "f" => fks.entry(f(1)).or_default().push(ForeignKey {
                    column: f(2),
                    table: f(3),
                    to: f(4),
                }),
                "s" => {
                    state.sequences.insert(f(1), f(2).parse().ok());
                }
                _ => {}
            }
        }
        let ordered = self.query(
            db,
            &format!(
                "SELECT c.table_schema || '.' || c.table_name, c.column_name FROM information_schema.columns c JOIN information_schema.tables t ON t.table_schema = c.table_schema AND t.table_name = c.table_name WHERE t.table_type = 'BASE TABLE' AND c.table_schema NOT IN {SYSTEM} AND c.table_schema NOT LIKE 'pg!_%' ESCAPE '!' ORDER BY 1, c.ordinal_position"
            ),
        )?;
        for row in &ordered {
            if let [t, c, ..] = row.as_slice() {
                columns.entry(t.clone()).or_default().push(c.clone());
            }
        }
        if columns.is_empty() {
            return Ok(state);
        }
        let selects: Vec<String> = columns
            .keys()
            .map(|t| {
                format!(
                    "SELECT {} || chr(9) || coalesce((SELECT json_agg(x)::text FROM {} AS x), '[]')",
                    literal(t),
                    qualified(t)
                )
            })
            .collect();
        for row in self.query(db, &selects.join("\nUNION ALL "))? {
            let mut parts = row.into_iter();
            let (Some(name), Some(json)) = (parts.next(), parts.next()) else {
                continue;
            };
            let rows: Value = serde_json::from_str(&json).unwrap_or(Value::Array(vec![]));
            let cols = columns.get(&name).cloned().unwrap_or_default();
            let mut table = table_from_json(&serde_json::json!({"columns": cols, "rows": rows}));
            table.primary_key = pks.remove(&name).unwrap_or_default();
            table.foreign_keys = fks.remove(&name).unwrap_or_default();
            state.tables.insert(name, table);
        }
        Ok(state)
    }
}

/// The template database name for a snapshot hash.
pub fn template_name(hash: &str) -> String {
    format!("cognate_snap_{}", &hash[..hash.len().min(16)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_cognate_databases_are_managed() {
        assert!(check_name("cognate_snap_0123abcd").is_ok());
        assert!(check_name("cognate_t_primary").is_ok());
        for bad in [
            "postgres",
            "app_test",
            "cognate_X",
            "cognate_a;drop",
            "work_test",
            "",
        ] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        assert_eq!(
            template_name(&"a".repeat(64)),
            "cognate_snap_aaaaaaaaaaaaaaaa"
        );
    }

    #[test]
    fn quotes_safely() {
        assert_eq!(qualified("public.posts"), "\"public\".\"posts\"");
        assert_eq!(literal("it's"), "'it''s'");
        assert_eq!(
            dollar("a $cognate0$ b"),
            "$cognate1$a $cognate0$ b$cognate1$"
        );
    }
}
