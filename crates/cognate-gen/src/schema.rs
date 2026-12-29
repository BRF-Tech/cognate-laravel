//! The live database schema, `cognate.db-schema/1`: read from SQLite (rusqlite), from
//! PostgreSQL (through `psql`), MySQL 8.4 (through `mysql`), or a saved schema.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

pub const SCHEMA: &str = "cognate.db-schema/1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DbSchema {
    pub schema: String,
    /// `sqlite`, `pgsql` or `mysql`.
    pub driver: String,
    /// PostgreSQL schemas read, in order (the first is the default one). MySQL: `central` and
    /// `tenant` when a tenant's database was read too; the central tables carry no schema.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schemas: Vec<String>,
    pub tables: Vec<Table>,
    #[serde(default)]
    pub views: Vec<View>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Table {
    /// MySQL text columns inherit this table collation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mysql_collation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    pub name: String,
    pub columns: Vec<Column>,
    #[serde(default)]
    pub primary_key: Vec<String>,
    #[serde(default)]
    pub indexes: Vec<Index>,
    #[serde(default)]
    pub foreign_keys: Vec<ForeignKey>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Column {
    pub name: String,
    /// The database's own type name, lower case: `bigint`, `character varying(255)`,
    /// `timestamp(0) without time zone`, `varchar`, `integer`, ...
    #[serde(rename = "type")]
    pub ty: String,
    pub nullable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default)]
    pub auto_increment: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generated: bool,
    /// PostgreSQL: the type is a user-defined enum, domain or composite.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user_defined: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Index {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
    pub primary: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
    /// An index on an expression (its column list is incomplete).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub expression: bool,
    /// The access method when it isn't the default (`gin`, `gist`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ForeignKey {
    pub name: String,
    pub columns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreign_schema: Option<String>,
    pub foreign_table: String,
    pub foreign_columns: Vec<String>,
    /// `cascade`, `set null`, `restrict`, `no action` or `set default`.
    pub on_delete: String,
    pub on_update: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct View {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    pub name: String,
    pub definition: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub materialized: bool,
}

/// What a column of the generated apps' own tables is, beside its name and whether it can be null.
#[derive(Clone, Copy)]
enum Own {
    Text(u32),
    LongText(&'static str),
    /// The user's key: a number, or text where the user model has a text key.
    User,
    Time,
}

/// Name, type, and whether it can be null.
type OwnColumn = (&'static str, Own, bool);

const OWN_SESSIONS: &[OwnColumn] = &[
    ("id", Own::Text(255), false),
    ("user_id", Own::User, true),
    ("ip_address", Own::Text(45), true),
    ("user_agent", Own::LongText("text"), true),
    ("payload", Own::LongText("longtext"), false),
    ("last_activity", Own::Time, false),
];
const OWN_CACHE: &[OwnColumn] = &[
    ("key", Own::Text(255), false),
    ("value", Own::LongText("mediumtext"), false),
    ("expiration", Own::Time, false),
];
const OWN_LOCKS: &[OwnColumn] = &[
    ("key", Own::Text(255), false),
    ("owner", Own::Text(255), false),
    ("expiration", Own::Time, false),
];

/// The generated apps' own sessions and cache.
const OWN_STORES: [(&str, &[OwnColumn]); 6] = [
    ("cognate_sessions", OWN_SESSIONS),
    ("cognate_cache", OWN_CACHE),
    ("cognate_cache_locks", OWN_LOCKS),
    ("cognate_go_sessions", OWN_SESSIONS),
    ("cognate_go_cache", OWN_CACHE),
    ("cognate_go_cache_locks", OWN_LOCKS),
];

impl Own {
    /// `ty` is the database's name of the type. A time's precision is the app's setting.
    fn is(self, driver: &str, ty: &str) -> bool {
        match (self, driver) {
            (Self::Text(_), "sqlite") => ty == "varchar",
            (Self::Text(n), "pgsql") => ty == format!("character varying({n})"),
            (Self::Text(n), _) => ty == format!("varchar({n})"),
            (Self::LongText(name), "mysql") => ty == name,
            (Self::LongText(_), _) => ty == "text",
            (Self::User, "sqlite") => ty == "integer" || ty == "varchar",
            (Self::User, "pgsql") => ty == "bigint" || Self::Text(255).is(driver, ty),
            (Self::User, _) => {
                ty == "bigint unsigned" || ty == "bigint" || Self::Text(255).is(driver, ty)
            }
            (Self::Time, "sqlite") => ty == "datetime",
            (Self::Time, "pgsql") => {
                ty.starts_with("timestamp") && ty.ends_with(" without time zone")
            }
            (Self::Time, _) => ty == "datetime" || ty.starts_with("datetime("),
        }
    }
}

/// Whether a generated app made this table: its columns are those `migrate` makes, and nothing else. Laravel
/// PHP's own have integers for the times.
fn is_own_store(driver: &str, table: &Table, columns: &[OwnColumn]) -> bool {
    table.columns.len() == columns.len()
        && table
            .columns
            .iter()
            .zip(columns)
            .all(|(c, (name, own, nullable))| {
                c.name == *name && c.nullable == *nullable && own.is(driver, &c.ty)
            })
}

impl DbSchema {
    /// The database the generated code is written for. A schema of any other one is an error.
    pub fn database(&self) -> Result<crate::ir::Driver> {
        match self.driver.as_str() {
            "sqlite" => Ok(crate::ir::Driver::Sqlite),
            "pgsql" => Ok(crate::ir::Driver::Postgres),
            "mysql" => Ok(crate::ir::Driver::MySql),
            other => Err(Error::new(format!(
                "the schema is of a {other:?} database: the generators write code for `sqlite`, `pgsql` and `mysql` only"
            ))),
        }
    }

    pub fn table(&self, name: &str) -> Option<&Table> {
        // A table in the first schema wins over the same name in a later one.
        self.tables.iter().find(|t| t.name == name)
    }

    /// The tables an app generated before made for itself on this database: its sessions and its cache, and
    /// its queue, whatever `COGNATE_QUEUE_PREFIX` was: `<prefix>job_batch_jobs`, which PHP has no table
    /// like, and the three beside it. They aren't the PHP app's.
    pub(crate) fn generated_tables(&self) -> std::collections::BTreeSet<String> {
        self.tables
            .iter()
            .filter(|t| {
                t.columns.len() == 3
                    && ["batch_id", "job_id", "status"]
                        .iter()
                        .all(|name| t.columns.iter().any(|c| c.name == *name))
            })
            .filter_map(|t| t.name.strip_suffix("job_batch_jobs"))
            .filter(|prefix| !prefix.is_empty())
            .flat_map(|prefix| {
                ["jobs", "failed_jobs", "job_batches", "job_batch_jobs"]
                    .map(|table| format!("{prefix}{table}"))
            })
            .chain(
                self.tables
                    .iter()
                    .filter(|t| {
                        OWN_STORES
                            .iter()
                            .any(|(name, columns)| t.name == *name && is_own_store(&self.driver, t, columns))
                    })
                    .map(|t| t.name.clone()),
            )
            .collect()
    }

    /// A table of PHP's with the name of one the generated app makes for itself is an error: `migrate` could
    /// make neither the app's own nor, on a new database, PHP's.
    pub(crate) fn own_names_are_free(&self) -> Result<()> {
        let taken = self.tables.iter().find(|t| {
            OWN_STORES
                .iter()
                .any(|(name, columns)| t.name == *name && !is_own_store(&self.driver, t, columns))
        });
        match taken {
            None => Ok(()),
            Some(table) => Err(Error::new(format!(
                "the database has a table `{}`, the name of one the generated app makes for its own sessions or cache, and its columns aren't those the app makes. If it is PHP's, give it another name (SESSION_TABLE, DB_CACHE_TABLE or DB_CACHE_LOCK_TABLE, and the table itself). If a generated app made it and it was changed since, drop it and run that app's `migrate`. Then generate again",
                table.name
            ))),
        }
    }

    /// Adds the tables and views of a tenant's MySQL database.
    pub(crate) fn add_tenant(&mut self, tenant: DbSchema) {
        let side = Some(crate::mysql::TENANT.to_owned());
        self.schemas = crate::mysql::SIDES.map(str::to_owned).to_vec();
        for mut table in tenant.tables {
            table.schema.clone_from(&side);
            self.tables.push(table);
        }
        for mut view in tenant.views {
            view.schema.clone_from(&side);
            self.views.push(view);
        }
        self.normalize();
    }

    /// Whether two of the schemas read have a table of this name with other columns or another
    /// key: one model's row can't be read from both.
    pub(crate) fn differs(&self, name: &str) -> bool {
        let mut same = self.tables.iter().filter(|t| t.name == name);
        let Some(first) = same.next() else {
            return false;
        };
        same.any(|t| {
            t.columns != first.columns
                || t.primary_key != first.primary_key
                || t.mysql_collation != first.mysql_collation
        })
    }

    /// Sorts everything into a stable order, so the same database gives the same file.
    pub fn normalize(&mut self) {
        let rank: BTreeMap<String, usize> = self
            .schemas
            .iter()
            .enumerate()
            .map(|(i, s)| (s.clone(), i))
            .collect();
        let key = |s: &Option<String>| s.as_ref().and_then(|s| rank.get(s).copied()).unwrap_or(0);
        self.tables
            .sort_by(|a, b| (key(&a.schema), &a.name).cmp(&(key(&b.schema), &b.name)));
        for table in &mut self.tables {
            table.indexes.sort_by(|a, b| a.name.cmp(&b.name));
            table.foreign_keys.sort_by(|a, b| a.name.cmp(&b.name));
        }
        self.views
            .sort_by(|a, b| (key(&a.schema), &a.name).cmp(&(key(&b.schema), &b.name)));
    }
}

/// Reads a `cognate.db-schema/1` file.
pub fn from_file(path: &Path) -> Result<DbSchema> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Error::new(format!("can't read {}: {e}", path.display())))?;
    let mut schema: DbSchema = serde_json::from_str(&text)
        .map_err(|e| Error::new(format!("{} isn't a {SCHEMA} file: {e}", path.display())))?;
    if schema.schema != SCHEMA {
        return Err(Error::new(format!(
            "{} has schema {:?}, expected {SCHEMA}",
            path.display(),
            schema.schema
        )));
    }
    schema.normalize();
    Ok(schema)
}

/// Reads the schema of a SQLite database file. Only reads: the file is opened read-only.
pub fn from_sqlite(path: &Path) -> Result<DbSchema> {
    use rusqlite::{Connection, OpenFlags};
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| Error::new(format!("can't open {}: {e}", path.display())))?;
    let err = |e: rusqlite::Error| Error::new(format!("reading the SQLite schema: {e}"));

    let mut names = Vec::new();
    let mut views = Vec::new();
    {
        let mut stmt = db
            .prepare(
                "SELECT type, name, COALESCE(sql, '') FROM sqlite_master \
                 WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name",
            )
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(err)?;
        for row in rows {
            let (kind, name, sql) = row.map_err(err)?;
            if kind == "table" {
                names.push((name, sql));
            } else {
                views.push(View {
                    schema: None,
                    name,
                    definition: sql,
                    materialized: false,
                });
            }
        }
    }

    let mut tables = Vec::new();
    for (name, sql) in names {
        let quoted = name.replace('\'', "''");
        let autoincrement_rowid = sql.to_ascii_lowercase().contains("autoincrement");
        let mut columns = Vec::new();
        let mut pk: Vec<(i64, String)> = Vec::new();
        let mut stmt = db
            .prepare(&format!(
                "SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info('{quoted}') ORDER BY cid"
            ))
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .map_err(err)?;
        for row in rows {
            let (col, ty, notnull, default, pk_pos) = row.map_err(err)?;
            if pk_pos > 0 {
                pk.push((pk_pos, col.clone()));
            }
            columns.push(Column {
                name: col,
                ty: ty.to_ascii_lowercase(),
                nullable: notnull == 0 && pk_pos == 0,
                default,
                auto_increment: false,
                generated: false,
                user_defined: false,
            });
        }
        pk.sort();
        let primary_key: Vec<String> = pk.into_iter().map(|(_, c)| c).collect();
        // An `INTEGER PRIMARY KEY` column is the rowid: the database assigns it.
        if primary_key.len() == 1
            && let Some(c) = columns.iter_mut().find(|c| c.name == primary_key[0])
            && c.ty == "integer"
        {
            c.auto_increment = true;
            let _ = autoincrement_rowid;
        }

        let mut indexes = Vec::new();
        let mut stmt = db
            .prepare(&format!(
                "SELECT name, \"unique\", origin, partial FROM pragma_index_list('{quoted}') ORDER BY name"
            ))
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .map_err(err)?;
        let list: Vec<_> = rows.collect::<std::result::Result<_, _>>().map_err(err)?;
        for (index, unique, origin, partial) in list {
            let mut stmt = db
                .prepare(&format!(
                    "SELECT name FROM pragma_index_info('{}') ORDER BY seqno",
                    index.replace('\'', "''")
                ))
                .map_err(err)?;
            let cols: Vec<Option<String>> = stmt
                .query_map([], |r| r.get::<_, Option<String>>(0))
                .map_err(err)?
                .collect::<std::result::Result<_, _>>()
                .map_err(err)?;
            let expression = cols.iter().any(Option::is_none);
            indexes.push(Index {
                name: index,
                columns: cols.into_iter().flatten().collect(),
                unique: unique != 0,
                primary: origin == "pk",
                partial: partial != 0,
                expression,
                method: None,
            });
        }

        let mut fks: BTreeMap<i64, ForeignKey> = BTreeMap::new();
        let mut stmt = db
            .prepare(&format!(
                "SELECT id, \"table\", \"from\", \"to\", on_update, on_delete FROM pragma_foreign_key_list('{quoted}') ORDER BY id, seq"
            ))
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(err)?;
        for row in rows {
            let (id, ftable, from, to, on_update, on_delete) = row.map_err(err)?;
            let fk = fks.entry(id).or_insert_with(|| ForeignKey {
                name: String::new(),
                columns: Vec::new(),
                foreign_schema: None,
                foreign_table: ftable.clone(),
                foreign_columns: Vec::new(),
                on_delete: on_delete.to_ascii_lowercase(),
                on_update: on_update.to_ascii_lowercase(),
            });
            fk.columns.push(from);
            fk.foreign_columns
                .push(to.unwrap_or_else(|| "id".to_owned()));
        }
        let foreign_keys = fks
            .into_values()
            .map(|mut fk| {
                fk.name = format!("{name}_{}_foreign", fk.columns.join("_"));
                fk
            })
            .collect();

        tables.push(Table {
            mysql_collation: None,
            schema: None,
            name,
            columns,
            primary_key,
            indexes,
            foreign_keys,
        });
    }

    let mut schema = DbSchema {
        schema: SCHEMA.to_owned(),
        driver: "sqlite".to_owned(),
        schemas: Vec::new(),
        tables,
        views,
    };
    schema.normalize();
    Ok(schema)
}

/// Connection settings for PostgreSQL, from the same `DB_*` variables `cargo cognate diff` reads.
/// The password goes to `psql` through `PGPASSWORD`, never on the command line.
#[derive(Debug, Clone)]
pub struct PgConn {
    pub host: String,
    pub port: String,
    pub user: String,
    pub password: Option<String>,
    pub psql: String,
}

impl PgConn {
    pub fn from_env() -> Self {
        let get = |k: &str, d: &str| {
            std::env::var(k)
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| d.to_owned())
        };
        PgConn {
            host: get("DB_HOST", "127.0.0.1"),
            port: get("DB_PORT", "5432"),
            user: get("DB_USERNAME", "postgres"),
            password: std::env::var("DB_PASSWORD").ok().filter(|v| !v.is_empty()),
            psql: get("COGNATE_PSQL", "psql"),
        }
    }
}

const PG_QUERY: &str = r#"
WITH sch AS (SELECT unnest(string_to_array(:'schemas', ',')) AS name),
cols AS (
  SELECT a.attrelid AS rel, json_agg(json_build_object(
    'name', a.attname,
    'type', lower(format_type(a.atttypid, a.atttypmod)),
    'nullable', NOT a.attnotnull,
    'default', pg_get_expr(d.adbin, d.adrelid),
    'auto_increment', a.attidentity <> '' OR COALESCE(pg_get_expr(d.adbin, d.adrelid), '') LIKE 'nextval(%',
    'generated', a.attgenerated <> '',
    'user_defined', t.typtype IN ('e', 'd', 'c')
  ) ORDER BY a.attnum) AS columns
  FROM pg_attribute a
  JOIN pg_type t ON t.oid = a.atttypid
  LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
  WHERE a.attnum > 0 AND NOT a.attisdropped
  GROUP BY a.attrelid
),
idx AS (
  SELECT i.indrelid AS rel, json_agg(json_build_object(
    'name', ic.relname,
    'columns', COALESCE((SELECT json_agg(a.attname ORDER BY k.ord) FROM unnest(i.indkey) WITH ORDINALITY k(attnum, ord) JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = k.attnum), '[]'::json),
    'unique', i.indisunique,
    'primary', i.indisprimary,
    'partial', i.indpred IS NOT NULL,
    'expression', i.indexprs IS NOT NULL,
    'method', CASE WHEN am.amname = 'btree' THEN NULL ELSE am.amname END
  ) ORDER BY ic.relname) AS indexes
  FROM pg_index i
  JOIN pg_class ic ON ic.oid = i.indexrelid
  JOIN pg_am am ON am.oid = ic.relam
  GROUP BY i.indrelid
),
fks AS (
  SELECT con.conrelid AS rel, json_agg(json_build_object(
    'name', con.conname,
    'columns', (SELECT json_agg(a.attname ORDER BY k.ord) FROM unnest(con.conkey) WITH ORDINALITY k(attnum, ord) JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.attnum),
    'foreign_schema', fn.nspname,
    'foreign_table', fc.relname,
    'foreign_columns', (SELECT json_agg(a.attname ORDER BY k.ord) FROM unnest(con.confkey) WITH ORDINALITY k(attnum, ord) JOIN pg_attribute a ON a.attrelid = con.confrelid AND a.attnum = k.attnum),
    'on_delete', CASE con.confdeltype WHEN 'c' THEN 'cascade' WHEN 'n' THEN 'set null' WHEN 'r' THEN 'restrict' WHEN 'd' THEN 'set default' ELSE 'no action' END,
    'on_update', CASE con.confupdtype WHEN 'c' THEN 'cascade' WHEN 'n' THEN 'set null' WHEN 'r' THEN 'restrict' WHEN 'd' THEN 'set default' ELSE 'no action' END
  ) ORDER BY con.conname) AS foreign_keys
  FROM pg_constraint con
  JOIN pg_class fc ON fc.oid = con.confrelid
  JOIN pg_namespace fn ON fn.oid = fc.relnamespace
  WHERE con.contype = 'f'
  GROUP BY con.conrelid
),
pks AS (
  SELECT con.conrelid AS rel, (SELECT json_agg(a.attname ORDER BY k.ord) FROM unnest(con.conkey) WITH ORDINALITY k(attnum, ord) JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = k.attnum) AS pk
  FROM pg_constraint con WHERE con.contype = 'p'
)
SELECT json_build_object(
  'tables', COALESCE((SELECT json_agg(json_build_object(
      'schema', n.nspname, 'name', c.relname,
      'columns', COALESCE(cols.columns, '[]'::json),
      'primary_key', COALESCE(pks.pk, '[]'::json),
      'indexes', COALESCE(idx.indexes, '[]'::json),
      'foreign_keys', COALESCE(fks.foreign_keys, '[]'::json)
    ) ORDER BY n.nspname, c.relname)
    FROM pg_class c
    JOIN pg_namespace n ON n.oid = c.relnamespace
    LEFT JOIN cols ON cols.rel = c.oid
    LEFT JOIN idx ON idx.rel = c.oid
    LEFT JOIN fks ON fks.rel = c.oid
    LEFT JOIN pks ON pks.rel = c.oid
    WHERE c.relkind IN ('r', 'p') AND n.nspname IN (SELECT name FROM sch)), '[]'::json),
  'views', COALESCE((SELECT json_agg(json_build_object(
      'schema', n.nspname, 'name', c.relname,
      'definition', pg_get_viewdef(c.oid), 'materialized', c.relkind = 'm'
    ) ORDER BY n.nspname, c.relname)
    FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
    WHERE c.relkind IN ('v', 'm') AND n.nspname IN (SELECT name FROM sch)), '[]'::json)
);
"#;

/// Reads the schema of a PostgreSQL database through `psql`. `schemas` are read in order; the
/// first is the default schema.
pub fn from_pgsql(conn: &PgConn, database: &str, schemas: &[String]) -> Result<DbSchema> {
    for s in schemas.iter().map(String::as_str).chain([database]) {
        if s.is_empty()
            || !s
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(Error::new(format!(
                "refusing the PostgreSQL name {s:?}: use letters, digits, `_` and `-` only"
            )));
        }
    }
    let mut cmd = Command::new(&conn.psql);
    cmd.args([
        "-X",
        "-q",
        "-A",
        "-t",
        "-v",
        "ON_ERROR_STOP=1",
        "-v",
        &format!("schemas={}", schemas.join(",")),
        "-h",
        &conn.host,
        "-p",
        &conn.port,
        "-U",
        &conn.user,
        "-d",
        database,
        "-f",
        "-",
    ])
    .env("PGCONNECT_TIMEOUT", "10")
    .env_remove("PGPASSWORD")
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    if let Some(p) = &conn.password {
        cmd.env("PGPASSWORD", p);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| Error::new(format!("can't run {}: {e}", conn.psql)))?;
    child
        .stdin
        .take()
        .ok_or_else(|| Error::new("psql has no stdin".to_owned()))?
        .write_all(PG_QUERY.as_bytes())
        .map_err(|e| Error::new(format!("writing to psql: {e}")))?;
    let out = child
        .wait_with_output()
        .map_err(|e| Error::new(format!("waiting for psql: {e}")))?;
    if !out.status.success() {
        return Err(Error::new(format!(
            "psql failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    #[derive(Deserialize)]
    struct Raw {
        tables: Vec<Table>,
        views: Vec<View>,
    }
    let raw: Raw = serde_json::from_str(text.trim())
        .map_err(|e| Error::new(format!("psql returned an unexpected schema document: {e}")))?;
    let mut schema = DbSchema {
        schema: SCHEMA.to_owned(),
        driver: "pgsql".to_owned(),
        schemas: schemas.to_vec(),
        tables: raw.tables,
        views: raw.views,
    };
    schema.normalize();
    Ok(schema)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_database_is_refused_by_name() {
        let schema = |driver: &str| -> DbSchema {
            serde_json::from_value(serde_json::json!({
                "schema": SCHEMA, "driver": driver, "schemas": [], "tables": [], "views": []
            }))
            .unwrap()
        };
        assert_eq!(
            schema("sqlite").database().unwrap(),
            crate::ir::Driver::Sqlite
        );
        assert_eq!(
            schema("pgsql").database().unwrap(),
            crate::ir::Driver::Postgres
        );
        assert_eq!(
            schema("mysql").database().unwrap(),
            crate::ir::Driver::MySql
        );
        for other in ["mariadb", "sqlsrv", ""] {
            let error = schema(other).database().unwrap_err().to_string();
            assert!(error.contains(&format!("{other:?}")), "{error}");
        }
    }

    #[test]
    fn reads_a_sqlite_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.sqlite");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE users (id integer primary key autoincrement not null, email varchar not null, name varchar);
             CREATE UNIQUE INDEX users_email_unique ON users (email);
             CREATE TABLE posts (id integer primary key autoincrement not null, user_id integer not null,
               title varchar not null default 'x', FOREIGN KEY(user_id) REFERENCES users(id) ON DELETE CASCADE);
             CREATE VIEW v AS SELECT id FROM users;",
        )
        .unwrap();
        drop(db);
        let schema = from_sqlite(&path).unwrap();
        assert_eq!(schema.tables.len(), 2);
        let posts = schema.table("posts").unwrap();
        assert_eq!(posts.primary_key, ["id"]);
        assert!(posts.columns[0].auto_increment);
        assert_eq!(posts.columns[2].default.as_deref(), Some("'x'"));
        assert_eq!(posts.foreign_keys[0].foreign_table, "users");
        assert_eq!(posts.foreign_keys[0].on_delete, "cascade");
        let users = schema.table("users").unwrap();
        assert!(
            users
                .indexes
                .iter()
                .any(|i| i.unique && i.columns == ["email"])
        );
        assert_eq!(schema.views[0].name, "v");
    }
}
