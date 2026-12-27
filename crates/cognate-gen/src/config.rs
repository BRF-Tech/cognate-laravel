//! Configuration: an app config file's `env()` values become a Laravel Rust config section.
//! Framework config files map to Laravel Rust's own sections; package config files stay with
//! their package.

use std::collections::{BTreeMap, BTreeSet};

use crate::facts::Facts;
use crate::ir::{self, JournalMode, Literal, SettingType};
use crate::names;
use crate::php::{BinOp, Expr, UnOp};
use crate::report::{Gap, GapClass, Kind, Status, Unit};

/// Laravel's own config files: Laravel Rust reads the same settings from its environment
/// variables into its built-in sections.
const FRAMEWORK: &[&str] = &[
    "app",
    "auth",
    "broadcasting",
    "cache",
    "cors",
    "database",
    "filesystems",
    "hashing",
    "logging",
    "mail",
    "queue",
    "session",
    "view",
];

/// The arrays in Laravel's own files whose keys are merged with the app's one by one, as the keys
/// of the file are (`LoadConfiguration::mergeableOptions()`).
fn merged_options(file: &str) -> &'static [&'static str] {
    match file {
        "auth" => &["guards", "providers", "passwords"],
        "broadcasting" | "database" | "queue" => &["connections"],
        "cache" => &["stores"],
        "filesystems" => &["disks"],
        "logging" => &["channels"],
        "mail" => &["mailers"],
        _ => &[],
    }
}

/// Whether Laravel has a config file of this name, which it merges with the app's.
fn is_laravels(file: &str) -> bool {
    FRAMEWORK.contains(&file) || matches!(file, "services" | "concurrency")
}

pub struct Output {
    pub requires_db_sticky: bool,
    pub journal_mode: JournalMode,
    pub sections: Vec<ir::Section>,
    pub units: Vec<Unit>,
}

/// The entries of a literal array whose keys are all text.
fn fields(value: &Expr) -> Option<impl Iterator<Item = (&str, &Expr)>> {
    let Expr::Array(items) = value else {
        return None;
    };
    if items
        .iter()
        .any(|item| item.spread || !matches!(&item.key, Some(Expr::Str(_))))
    {
        return None;
    }
    Some(items.iter().filter_map(|item| match &item.key {
        Some(Expr::Str(key)) => Some((key.as_str(), &item.value)),
        _ => None,
    }))
}

/// Only a literal list of connections with no sticky option is known to use
/// PHP's default. Never guess which deployment a computed key will select.
fn needs_sticky_setting(facts: &Facts, rel: &str) -> bool {
    let Some(file) = facts.parse(rel) else {
        return true;
    };
    let Some(mut entries) = file.returned().and_then(fields) else {
        return true;
    };
    entries.any(|(key, value)| {
        key == "connections"
            && fields(value).is_none_or(|mut connections| {
                connections.any(|(_, config)| {
                    fields(config).is_none_or(|mut options| options.any(|(key, _)| key == "sticky"))
                })
            })
    })
}

/// What config/database.php says of its SQLite connection's journal mode.
fn journal_mode(facts: &Facts) -> JournalMode {
    const FILE: &str = "config/database.php";
    let Some(file) = facts.parse(FILE) else {
        return if facts.php_files_in("config").iter().any(|f| f == FILE) {
            JournalMode::Unknown
        } else {
            JournalMode::File
        };
    };
    // `None`: a level isn't a literal array; `Some(None)`: it hasn't got the key.
    let at = |value: &Expr, key: &str| {
        fields(value).map(|entries| {
            entries
                .filter(|(k, _)| *k == key)
                .last()
                .map(|(_, v)| v.clone())
        })
    };
    let Some(connections) = file.returned().and_then(|e| at(e, "connections")) else {
        return JournalMode::Unknown;
    };
    let Some(connections) = connections else {
        return JournalMode::File;
    };
    let options = match at(&connections, "sqlite") {
        Some(Some(options)) => options,
        Some(None) => return JournalMode::File,
        None => return JournalMode::Unknown,
    };
    // `pragmas` may name the mode too.
    let named = match at(&options, "pragmas") {
        Some(None | Some(Expr::Null)) => false,
        Some(Some(pragmas)) => !matches!(at(&pragmas, "journal_mode"), Some(None)),
        None => true,
    };
    if named {
        return JournalMode::Unknown;
    }
    match at(&options, "journal_mode") {
        Some(None | Some(Expr::Null)) => JournalMode::File,
        Some(Some(Expr::Str(mode))) => JournalMode::Set {
            env: None,
            default: Some(mode),
        },
        Some(Some(Expr::Call(name, args))) if name == "env" && matches!(args.len(), 1 | 2) => {
            match (Expr::positional(&args, 0), Expr::positional(&args, 1)) {
                (Some(Expr::Str(env)), None | Some(Expr::Null)) => JournalMode::Set {
                    env: Some(env.clone()),
                    default: None,
                },
                (Some(Expr::Str(env)), Some(Expr::Str(mode))) => JournalMode::Set {
                    env: Some(env.clone()),
                    default: Some(mode.clone()),
                },
                _ => JournalMode::Unknown,
            }
        }
        _ => JournalMode::Unknown,
    }
}

/// The settings of the PHP connection the app's queries use, and what the report says of the ones
/// that don't change an answer. The keys are those of `Connector`, `SQLiteConnector`,
/// `PostgresConnector` and `ConfiguresPooledConnections` in Laravel 11 to 13; [`mysql_settings`]
/// reads MySQL's. `schemas`: the PostgreSQL schemas read, the default one first.
pub(crate) fn connection_settings(
    facts: &Facts,
    driver: ir::Driver,
    schemas: &[String],
) -> crate::Result<(ir::ConnectionSettings, Vec<String>)> {
    const FILE: &str = "config/database.php";
    let name = match driver {
        ir::Driver::Sqlite => "sqlite",
        ir::Driver::Postgres => "pgsql",
        ir::Driver::MySql => return Ok(Default::default()),
    };
    let file = facts.parse(FILE);
    let found = match &file {
        Some(file) => php_connection(file.returned(), name),
        None if facts.app_dir.join(FILE).exists() => Connection::Unread,
        None => Connection::Laravels,
    };
    match found {
        Connection::Own(name, entries) => own_connection(name, driver, &entries, schemas),
        Connection::Laravels if merges_laravels_config(facts) => {
            Ok((laravels_connection(driver), Vec::new()))
        }
        Connection::Laravels => Err(crate::Error::new(format!(
            "unsupported config/database.php: it has no `{name}` connection, and the application \
             doesn't merge Laravel's. Write the connection there."
        ))),
        Connection::Unread => Ok((
            laravels_connection(driver),
            vec![format!(
                "The generator can't read the `{name}` connection, so the generated application has the \
                 session of Laravel's own file. Compare its prefix, time zone, isolation level, options \
                 and search path or foreign keys, or write the connection out as an array."
            )],
        )),
    }
}

enum Connection<'a> {
    /// The app's own, which replaces Laravel's as a whole.
    Own(&'a str, BTreeMap<&'a str, &'a Expr>),
    /// The app's file has none: `LoadConfiguration` adds Laravel's.
    Laravels,
    Unread,
}

/// The default connection when it is one of this driver, else the one Laravel names after it.
fn php_connection<'a>(root: Option<&'a Expr>, driver: &'a str) -> Connection<'a> {
    let Some(root) = root.and_then(fields) else {
        return Connection::Unread;
    };
    let root: BTreeMap<&str, &Expr> = root.collect();
    let Some(connections) = root.get("connections").copied() else {
        return Connection::Laravels;
    };
    let Some(connections) = fields(connections) else {
        return Connection::Unread;
    };
    let connections: BTreeMap<&str, &Expr> = connections.collect();
    let default = root
        .get("default")
        .copied()
        .and_then(php_setting)
        .and_then(|s| s.default)
        .and_then(|name| connections.get_key_value(name.as_str()))
        .filter(|(_, v)| {
            fields(v).is_some_and(|mut all| {
                all.any(|(key, v)| key == "driver" && v.as_str() == Some(driver))
            })
        });
    let Some((&name, &value)) = default.or_else(|| connections.get_key_value(driver)) else {
        return Connection::Laravels;
    };
    match fields(value) {
        Some(entries) => Connection::Own(name, entries.collect()),
        None => Connection::Unread,
    }
}

/// vendor/laravel/framework/config/database.php.
fn laravels_connection(driver: ir::Driver) -> ir::ConnectionSettings {
    let mut settings = ir::ConnectionSettings::default();
    if driver == ir::Driver::Sqlite {
        settings.foreign_keys = ir::Toggle {
            env: Some("DB_FOREIGN_KEYS".to_owned()),
            default: true,
        };
    } else {
        settings.checks.push(ir::EnvCheck {
            env: "DB_CHARSET".to_owned(),
            key: "charset",
            accepted: UTF8,
        });
        settings.server_zone = ir::ServerZone::Kept;
        settings.search_path = Some(ir::LangSetting {
            env: None,
            default: "public".to_owned(),
        });
    }
    settings
}

const UTF8: &[&str] = &["utf8", "utf-8", "unicode"];
const UTC: &[&str] = &["utc", "etc/utc", "+00:00"];

/// A scalar or an `env()` with a scalar default. `null` and no default are `None`.
struct PhpSetting {
    env: Option<String>,
    default: Option<String>,
}

fn php_setting(v: &Expr) -> Option<PhpSetting> {
    let constant = |v: &Expr| match v {
        Expr::Null => Some(None),
        Expr::Str(s) => Some(Some(s.clone())),
        Expr::Int(n) => Some(Some(n.to_string())),
        Expr::Bool(b) => Some(Some(b.to_string())),
        _ => None,
    };
    if let Expr::Call(name, args) = v
        && name == "env"
        && matches!(args.len(), 1 | 2)
    {
        let Some(Expr::Str(env)) = Expr::positional(args, 0) else {
            return None;
        };
        return Some(PhpSetting {
            env: Some(env.clone()),
            default: Expr::positional(args, 1).map_or(Some(None), constant)?,
        });
    }
    constant(v).map(|default| PhpSetting { env: None, default })
}

/// The schemas of a `search_path` (`ParsesSearchPath`).
pub fn search_path(text: &str) -> Vec<&str> {
    text.split(|c: char| c.is_whitespace() || ",\"'".contains(c))
        .filter(|name| !name.is_empty())
        .collect()
}

/// The statement PHP sets that path with; none for one without a schema.
pub fn set_search_path(text: &str) -> Option<String> {
    let names: Vec<String> = search_path(text)
        .into_iter()
        .map(|name| format!("\"{name}\""))
        .collect();
    (!names.is_empty()).then(|| format!("SET search_path TO {}", names.join(", ")))
}

fn connection_advice(key: &str) -> &'static str {
    match key {
        "prefix" => "Table names with a prefix aren't translated. Use an empty prefix",
        "timezone" => {
            "The generated application's session is in UTC, and PHP's would read and write \
             `timestamp with time zone` in another zone. Write `'UTC'`"
        }
        "isolation_level" => "Remove it: the generated application uses the server's",
        "charset" => {
            "The generated application talks UTF-8, and without the setting the server decides PHP's \
             encoding. Write `'charset' => 'utf8'`, or `env('DB_CHARSET', 'utf8')`"
        }
        "search_path" | "schema" => {
            "Write the schemas as a text, or as the default of an `env()`, and give the first one to \
             `--pg-schema` first"
        }
        "sslmode" => "Write the mode as a text, or as the default of an `env()`",
        "foreign_key_constraints" => "Write true or false, or an `env()` with one of them",
        "pragmas" => {
            "The generator doesn't know what the pragma does to an answer. Foreign keys have the \
             setting `foreign_key_constraints`. Remove the others from the connection"
        }
        "options" => {
            "A PDO option can change the values a query gives. Only `PDO::ATTR_PERSISTENT` and \
             `PDO::ATTR_TIMEOUT` don't. Remove the others"
        }
        _ => {
            "Only a server, a login and a database may differ between reads and writes. Write each \
             `read` and `write` out as an array of them"
        }
    }
}

fn own_connection(
    name: &str,
    driver: ir::Driver,
    entries: &BTreeMap<&str, &Expr>,
    schemas: &[String],
) -> crate::Result<(ir::ConnectionSettings, Vec<String>)> {
    let bad = |key: &str| {
        crate::Error::new(format!(
            "unsupported config/database.php setting: connections.{name}.{key}. {}.",
            connection_advice(key)
        ))
    };
    let sqlite = driver == ir::Driver::Sqlite;
    let mut settings = ir::ConnectionSettings::default();
    let mut notes = Vec::new();
    // `isset()`: a null is a setting that isn't there.
    let set = |key: &str| {
        entries
            .get(key)
            .copied()
            .filter(|v| !matches!(v, Expr::Null))
    };
    // The variable's value isn't known here, so the generated application checks it at startup.
    let mut check = |key: &'static str, accepted: &'static [&'static str]| -> crate::Result<bool> {
        let Some(v) = set(key) else {
            return Ok(false);
        };
        let PhpSetting { env, default } = php_setting(v).ok_or_else(|| bad(key))?;
        let known = |s: &String| {
            (accepted.is_empty() && s.is_empty())
                || accepted.contains(&s.to_ascii_lowercase().as_str())
        };
        if !default.as_ref().is_none_or(known) {
            return Err(bad(key));
        }
        if let Some(env) = env {
            settings.checks.push(ir::EnvCheck { env, key, accepted });
        }
        Ok(default.is_some())
    };
    check("prefix", &[])?;
    if !sqlite {
        if !check("timezone", UTC)? {
            let env = set("timezone").and_then(php_setting).and_then(|v| v.env);
            settings.server_zone = env.map_or(ir::ServerZone::Kept, ir::ServerZone::KeptWithout);
        }
        check("isolation_level", &[])?;
        if !check("charset", UTF8)? {
            return Err(bad("charset"));
        }
        let key = if set("search_path").is_some() {
            "search_path"
        } else {
            "schema"
        };
        if let Some(v) = set(key) {
            let path = match v {
                Expr::Array(items) => {
                    let names: Option<Vec<&str>> = items
                        .iter()
                        .map(|i| i.value.as_str().filter(|_| !i.spread))
                        .collect();
                    ir::LangSetting {
                        env: None,
                        default: names.ok_or_else(|| bad(key))?.join(","),
                    }
                }
                _ => {
                    let read = php_setting(v).ok_or_else(|| bad(key))?;
                    ir::LangSetting {
                        env: read.env,
                        default: read.default.unwrap_or_default(),
                    }
                }
            };
            let first = search_path(&path.default)
                .into_iter()
                .find(|s| *s != "$user");
            if first.is_some_and(|s| schemas.first().is_some_and(|read| read != s)) {
                return Err(bad(key));
            }
            settings.search_path = Some(path);
        }
        if let Some(v) = set("sslmode") {
            let read = php_setting(v).ok_or_else(|| bad("sslmode"))?;
            let mode = ir::LangSetting {
                env: read.env,
                default: read.default.unwrap_or_else(|| "prefer".to_owned()),
            };
            let strict = ir::SSL_MODES.contains(&mode.default.as_str());
            if strict {
                notes.push(format!(
                    "PHP connects with `sslmode={}`. The generated application stops at startup when \
                     DATABASE_URL has a weaker one.",
                    mode.default
                ));
            }
            if strict || mode.env.is_some() {
                settings.sslmode = Some(mode);
            }
        }
    } else {
        if let Some(v) = set("foreign_key_constraints") {
            let default = match v {
                Expr::Bool(_) | Expr::Int(_) => Some(v),
                Expr::Call(_, args) => Expr::positional(args, 1),
                _ => return Err(bad("foreign_key_constraints")),
            };
            let default = match default {
                Some(Expr::Bool(on)) => *on,
                Some(Expr::Int(n)) => *n != 0,
                None | Some(Expr::Null) => false,
                _ => return Err(bad("foreign_key_constraints")),
            };
            settings.foreign_keys = ir::Toggle {
                env: php_setting(v)
                    .ok_or_else(|| bad("foreign_key_constraints"))?
                    .env,
                default,
            };
        }
        // One that names a journal mode, or that can't be read, has DB_JOURNAL_MODE.
        for (pragma, _) in set("pragmas").and_then(fields).into_iter().flatten() {
            match pragma.to_ascii_lowercase().as_str() {
                "journal_mode" => {}
                "foreign_keys" if set("foreign_key_constraints").is_some() => {}
                "busy_timeout" | "cache_size" | "cache_spill" | "journal_size_limit"
                | "mmap_size" | "synchronous" | "temp_store" | "threads" | "wal_autocheckpoint" => {
                    notes.push(unused(name, &format!("pragmas.{pragma}")));
                }
                _ => return Err(bad("pragmas")),
            }
        }
    }
    match set("options") {
        Some(Expr::Array(items)) => {
            for item in items {
                match &item.key {
                    Some(Expr::ClassConst(_, option))
                        if !item.spread
                            && matches!(option.as_str(), "ATTR_PERSISTENT" | "ATTR_TIMEOUT") =>
                    {
                        notes.push(unused(name, &format!("options.{option}")));
                    }
                    _ => return Err(bad("options")),
                }
            }
        }
        Some(_) => return Err(bad("options")),
        None => {}
    }
    for key in ["read", "write"] {
        if let Some(v) = set(key) {
            if !endpoints(v) {
                return Err(bad(key));
            }
            notes.push(format!(
                "`connections.{name}.{key}` names servers of its own. Give them to the generated \
                 application with DB_READ_HOSTS or DB_WRITE_URL."
            ));
        }
    }
    for (&key, v) in entries {
        let stock = match php_setting(v) {
            Some(read) => match read.default.as_deref() {
                None => true,
                Some(value) => match key {
                    "transaction_mode" => value.eq_ignore_ascii_case("deferred"),
                    "pooled" => matches!(value, "false" | "0" | ""),
                    _ => false,
                },
            },
            // Laravel 13's file has `array_filter([... env() ...])`.
            None => {
                key == "direct"
                    && match v {
                        Expr::Array(items) => items.is_empty(),
                        Expr::Call(f, _) => f == "array_filter",
                        _ => false,
                    }
            }
        };
        match key {
            "driver"
            | "url"
            | "host"
            | "port"
            | "database"
            | "username"
            | "password"
            | "name"
            | "prefix"
            | "prefix_indexes"
            | "options"
            | "read"
            | "write"
            | "sticky"
            | "charset"
            | "collation"
            | "timezone"
            | "isolation_level"
            | "search_path"
            | "schema"
            | "sslmode"
            | "foreign_key_constraints"
            | "pragmas"
            | "journal_mode"
            | "strict"
            | "engine"
            | "dump"
            | "dont_drop"
            | "use_native_json"
            | "use_native_jsonb" => {}
            _ if stock => {}
            _ => notes.push(unused(name, key)),
        }
    }
    Ok((settings, notes))
}

/// A setting of the connection's speed, durability or safety, or one Laravel doesn't read.
fn unused(name: &str, key: &str) -> String {
    format!(
        "The generated application doesn't use `connections.{name}.{key}`. The generator knows no \
         answer it changes: set the counterpart in DATABASE_URL or on the server if you need it."
    )
}

/// A `read` or `write` that names only servers, logins and databases, or a list of such.
fn endpoints(v: &Expr) -> bool {
    match fields(v) {
        Some(mut entries) => entries.all(|(key, _)| {
            matches!(
                key,
                "url" | "host" | "port" | "username" | "password" | "database"
            )
        }),
        None => matches!(v, Expr::Array(items)
            if items.iter().all(|i| i.key.is_none() && !i.spread && fields(&i.value).is_some() && endpoints(&i.value))),
    }
}

/// Read the PHP connection without booting the application or reading a deployment's .env.
pub(crate) fn mysql_settings(facts: &Facts) -> crate::Result<ir::MySqlSettings> {
    const FILE: &str = "config/database.php";
    let merged = merges_laravels_config(facts);
    match facts.parse(FILE) {
        Some(file) if file.parse_errors == 0 && file.returned().is_some() => {
            mysql_connection(file.returned(), merged)
        }
        None if !facts.app_dir.join(FILE).exists() => mysql_connection(None, merged),
        _ => Err(crate::Error::new(
            "cannot read the MySQL connection in config/database.php".into(),
        )),
    }
}

/// Whether Laravel's own config files are under the app's, as they are unless it says otherwise.
fn merges_laravels_config(facts: &Facts) -> bool {
    let mut merged = true;
    if let Some(file) = facts.parse(crate::middleware_calls::BOOTSTRAP) {
        for s in &file.statements {
            crate::php::visit_stmt(s, &mut |e| {
                merged &= !matches!(e, Expr::MethodCall { method, .. }
                    if method.eq_ignore_ascii_case("dontMergeFrameworkConfiguration"));
            });
        }
    }
    merged
}

/// The sql_mode of `'strict' => true` (`MySqlConnector::getSqlMode()`, MySQL 8.0.11 and later).
const STRICT_MODES: [&str; 6] = [
    "ERROR_FOR_DIVISION_BY_ZERO",
    "NO_ENGINE_SUBSTITUTION",
    "NO_ZERO_DATE",
    "NO_ZERO_IN_DATE",
    "ONLY_FULL_GROUP_BY",
    "STRICT_TRANS_TABLES",
];

/// What to do about a setting of the connection that isn't supported.
fn mysql_advice(key: &str) -> &'static str {
    match key {
        "strict" => {
            "The generated application has the sql_mode of `'strict' => true`. PHP has it only where \
             the connection says so: without the setting the server's own sql_mode decides. Write \
             `'strict' => true` in the connection, and compare the PHP application with it"
        }
        "modes" => {
            "Remove it and write `'strict' => true`, or list the six modes that `strict` sets"
        }
        "charset" => {
            "Without it PHP leaves the connection's character set to its driver and the server. \
             Write `'charset' => 'utf8mb4'`, or `env('DB_CHARSET', 'utf8mb4')`"
        }
        "collation" => {
            "Without it the server decides how the connection compares text. Write \
             `'collation' => 'utf8mb4_unicode_ci'`, which Laravel's own file has, or \
             utf8mb4_0900_ai_ci, utf8mb4_general_ci or utf8mb4_bin, as a text or the default of an \
             `env()`"
        }
        "prefix" => "Table names with a prefix aren't translated. Use an empty prefix",
        "engine" => "The generated migration creates InnoDB tables. Remove it or write `'InnoDB'`",
        "isolation_level" => "Remove it: the generated application uses the server's",
        "timezone" => "Write the zone as a text, or as the default of an `env()`",
        _ => {
            "The generator can't read it, or the generated application has no such setting: see \
             docs/generate.md, MySQL connection settings"
        }
    }
}

/// The `mysql` connection of the file's array. Where the app's file has none, Laravel's own is
/// used (`LoadConfiguration` merges the names of `connections`) unless `merged` is false. One the
/// app has replaces Laravel's as a whole, so what it leaves out isn't set.
fn mysql_connection(root: Option<&Expr>, merged: bool) -> crate::Result<ir::MySqlSettings> {
    let bad = |key: &str| {
        crate::Error::new(format!(
            "unsupported config/database.php setting: connections.mysql.{key}. {}.",
            mysql_advice(key)
        ))
    };
    // vendor/laravel/framework/config/database.php, the same in Laravel 11.44 to 13.
    let laravels = || {
        if !merged {
            return Err(bad("strict"));
        }
        Ok(ir::MySqlSettings {
            timezone: None,
            collation: Some(ir::LangSetting {
                env: Some("DB_COLLATION".to_owned()),
                default: "utf8mb4_unicode_ci".to_owned(),
            }),
        })
    };
    let mut settings = ir::MySqlSettings::default();
    let (mut strict, mut modes, mut charset) = (false, false, false);
    let Some(mut value) = root else {
        return laravels();
    };
    let unread = || {
        crate::Error::new(
            "unsupported config/database.php: the `mysql` connection isn't written out. Write the \
             file, its `connections` and the connection as arrays with their keys."
                .into(),
        )
    };
    for key in ["connections", "mysql"] {
        let entries = fields(value).ok_or_else(unread)?;
        match entries.filter(|(name, _)| *name == key).last() {
            Some((_, found)) => value = found,
            None => return laravels(),
        }
    }
    // The last of two with one name, as PHP has it.
    let entries: BTreeMap<&str, &Expr> = fields(value).ok_or_else(unread)?.collect();
    for (key, v) in entries {
        let setting = || match v {
            Expr::Str(s) => Some(ir::LangSetting {
                env: None,
                default: s.clone(),
            }),
            Expr::Call(f, args) if f == "env" && matches!(args.len(), 1 | 2) => {
                let Expr::Str(name) = Expr::positional(args, 0)? else {
                    return None;
                };
                let default = match Expr::positional(args, 1) {
                    Some(Expr::Str(s)) => s.clone(),
                    None | Some(Expr::Null) => String::new(),
                    _ => return None,
                };
                Some(ir::LangSetting {
                    env: Some(name.clone()),
                    default,
                })
            }
            _ => None,
        };
        match (key, v) {
            // `isset()` in PHP: as if it weren't there.
            ("timezone" | "modes" | "isolation_level" | "charset" | "collation", Expr::Null) => {}
            ("url" | "unix_socket" | "prefix" | "options", Expr::Null) => {}
            ("timezone", _) => {
                let zone = setting().ok_or_else(|| bad(key))?;
                if (zone.default.is_empty() && zone.env.is_none())
                    || !zone
                        .default
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"+-:/_".contains(&b))
                {
                    return Err(bad(key));
                }
                settings.timezone = Some(zone);
            }
            ("collation", _) => {
                let collation = setting().ok_or_else(|| bad(key))?;
                if !crate::mysql::supported_collation(&collation.default) {
                    return Err(bad(key));
                }
                settings.collation = Some(collation);
            }
            ("driver", Expr::Str(s)) if s == "mysql" => {}
            ("strict", Expr::Bool(true)) => strict = true,
            // `modes` is read before it.
            ("strict", Expr::Bool(false) | Expr::Null) => {}
            ("modes", Expr::Array(items)) => {
                let mut named: Vec<&str> = items
                    .iter()
                    .filter(|i| i.key.is_none() && !i.spread)
                    .filter_map(|i| i.value.as_str())
                    .collect();
                named.sort_unstable();
                if items.len() != named.len() || named != STRICT_MODES {
                    return Err(bad(key));
                }
                modes = true;
            }
            ("prefix_indexes", _) | ("engine", Expr::Null) => {}
            // Only a table that is created reads it.
            ("engine", Expr::Str(s)) if s.eq_ignore_ascii_case("innodb") => {}
            ("prefix", Expr::Str(s)) if s.is_empty() => {}
            ("charset", _)
                if setting().is_some_and(|s| {
                    s.default == "utf8mb4" && s.env.as_deref().is_none_or(|k| k == "DB_CHARSET")
                }) =>
            {
                charset = true;
            }
            ("options", Expr::Array(items)) if items.is_empty() => {}
            ("options", _) if standard_mysql_options(v) => {}
            ("url" | "unix_socket" | "host" | "port" | "username" | "database" | "password", _) => {
                let expected = match key {
                    "unix_socket" => "DB_SOCKET".to_owned(),
                    _ => format!("DB_{}", key.to_ascii_uppercase()),
                };
                if !matches!(v, Expr::Call(f, args) if f == "env"
                    && matches!(Expr::positional(args, 0), Some(Expr::Str(s)) if s == &expected))
                {
                    return Err(bad(key));
                }
            }
            _ => return Err(bad(key)),
        }
    }
    if !strict && !modes {
        return Err(bad("strict"));
    }
    if !charset {
        return Err(bad("charset"));
    }
    if settings.collation.is_none() {
        return Err(bad("collation"));
    }
    Ok(settings)
}

// The stock skeleton optionally supplies just MYSQL_ATTR_SSL_CA. Generated apps
// refuse the variable at startup until both targets can configure that CA.
fn standard_mysql_options(v: &Expr) -> bool {
    let Expr::Ternary {
        cond,
        then: Some(yes),
        otherwise,
    } = v
    else {
        return false;
    };
    if !matches!(cond.as_ref(), Expr::Call(f, a) if f == "extension_loaded"
        && matches!(Expr::positional(a, 0), Some(Expr::Str(s)) if s == "pdo_mysql"))
        || !matches!(otherwise.as_ref(), Expr::Array(items) if items.is_empty())
    {
        return false;
    }
    let Expr::Call(filter, args) = yes.as_ref() else {
        return false;
    };
    let Some(Expr::Array(items)) = Expr::positional(args, 0) else {
        return false;
    };
    let [item] = items.as_slice() else {
        return false;
    };
    let ca = |e: &Expr| matches!(e, Expr::ClassConst(_, s) if matches!(s.as_str(), "ATTR_SSL_CA" | "MYSQL_ATTR_SSL_CA"));
    let key = item.key.as_ref().is_some_and(|k| {
        ca(k) || matches!(k, Expr::Ternary { then: Some(a), otherwise: b, .. } if ca(a) && ca(b))
    });
    filter == "array_filter"
        && args.len() == 1
        && key
        && !item.spread
        && matches!(&item.value, Expr::Call(f, a) if f == "env" && a.len() == 1
            && matches!(Expr::positional(a, 0), Some(Expr::Str(s)) if s == "MYSQL_ATTR_SSL_CA"))
}

/// The last unit is config/database.php's.
fn unread_journal_mode(mode: &JournalMode, units: &mut [Unit]) {
    if *mode == JournalMode::Unknown
        && let Some(unit) = units.last_mut()
    {
        unit.reasons.push("The SQLite connection computes its journal mode or its pragmas. Set DB_JOURNAL_MODE to the mode PHP uses. A generated application on SQLite requires it at startup.".to_owned());
    }
}

pub fn analyze(facts: &Facts) -> Output {
    let mut requires_db_sticky = false;
    let journal_mode = journal_mode(facts);
    let packages: Vec<String> = facts
        .packages()
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .collect();
    let mut sections = Vec::new();
    let mut units = Vec::new();
    let mut taken = BTreeSet::new();
    for rel in facts.php_files_in("config") {
        let key = rel
            .trim_start_matches("config/")
            .trim_end_matches(".php")
            .to_owned();
        let id = format!("config:{key}");
        if key == "database" && needs_sticky_setting(facts, &rel) {
            requires_db_sticky = true;
            units.push(
                Unit::new(Kind::Config, id, Status::Partial)
                    .source(Some(rel.clone()))
                    .reason("The database configuration sets sticky or computes its connection settings. With read replicas, set DB_STICKY to the effective PHP boolean for the default connection. The generated application requires it at startup."),
            );
            unread_journal_mode(&journal_mode, &mut units);
            continue;
        }
        if key == "cors" {
            units.push(
                Unit::new(Kind::Config, id, Status::Generated)
                    .source(Some(rel.clone()))
                    .reason("read into the generated app's CORS settings; a value the code computes makes the routes the file covers answer 501 (docs/generate.md)"),
            );
            continue;
        }
        if FRAMEWORK.contains(&key.as_str()) {
            units.push(
                Unit::new(Kind::Config, id, Status::Partial)
                    .source(Some(rel.clone()))
                    .reason("Compare the generated application's environment variables and defaults with the PHP framework settings in this file."),
            );
            if key == "database" {
                unread_journal_mode(&journal_mode, &mut units);
            }
            continue;
        }
        if let Some(package) = packages.iter().find(|p| {
            let short = p
                .rsplit('/')
                .next()
                .unwrap_or(p)
                .trim_start_matches("laravel-");
            short == key || short.trim_end_matches("-laravel") == key
        }) {
            let mut unit = Unit::new(Kind::Config, id, Status::KeptInPhp)
                .source(Some(rel.clone()))
                .reason(format!("configuration of the package `{package}`"));
            unit.gaps.push(Gap {
                class: GapClass::ThirdParty,
                construct: format!("{package} configuration"),
                location: Some(rel.clone()),
                evidence: format!(
                    "The audit lists no replacement for `{package}`, which owns these settings."
                ),
                bridge: None,
            });
            units.push(unit);
            continue;
        }
        let Some(file) = facts.parse(&rel) else {
            continue;
        };
        let Some(Expr::Array(items)) = file.returned() else {
            let mut unit = Unit::new(Kind::Config, id, Status::Partial).source(Some(rel.clone()));
            unit.gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "config file that doesn't return an array literal".to_owned(),
                location: Some(rel.clone()),
                evidence: "the generator reads `return [...]` config files".to_owned(),
                bridge: None,
            });
            units.push(unit);
            continue;
        };
        let name = names::unique(names::type_name(&key), &mut taken);
        let mut section = ir::Section {
            file: rel.clone(),
            key: key.clone(),
            module: names::ident(&key),
            name,
            fields: Vec::new(),
            constants: Vec::new(),
        };
        let mut gaps = Vec::new();
        let mut consts_taken = BTreeSet::new();
        let mut fields_taken = BTreeSet::new();
        walk(&key, items, &mut |path, value| {
            let field_name = names::unique(
                names::ident(&path[key.len() + 1..].replace('.', "_")),
                &mut fields_taken,
            );
            match setting(value) {
                Ok(Some((env, ty, default, separator))) => section.fields.push(ir::SectionField {
                    name: field_name,
                    env,
                    ty,
                    default,
                    separator,
                    php_key: path.to_owned(),
                }),
                Ok(None) => match constant(value) {
                    Some(c) => section.constants.push(ir::SectionConst {
                        name: names::unique(const_name(&path[key.len() + 1..]), &mut consts_taken),
                        php_key: path.to_owned(),
                        value: c,
                    }),
                    None => gaps.push(Gap {
                        class: GapClass::NotYet,
                        construct: "config constant that isn't a scalar or a list of scalars"
                            .to_owned(),
                        location: Some(rel.clone()),
                        evidence: format!("`{path}`"),
                        bridge: None,
                    }),
                },
                Err(why) => gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "config value computed in PHP".to_owned(),
                    location: Some(rel.clone()),
                    evidence: format!("`{path}`: {why}"),
                    bridge: None,
                }),
            }
        });
        let status = if section.fields.is_empty() && section.constants.is_empty() {
            Status::Partial
        } else if gaps.is_empty() {
            Status::Generated
        } else {
            Status::Partial
        };
        let mut unit = Unit::new(Kind::Config, id, status)
            .source(Some(rel.clone()))
            .detail("settings", section.fields.len())
            .detail("constants", section.constants.len());
        unit.gaps = gaps;
        if !section.fields.is_empty() || !section.constants.is_empty() {
            unit = unit.file(format!("src/config/{}.rs", section.module));
            sections.push(section);
        }
        units.push(unit);
    }
    Output {
        requires_db_sticky,
        journal_mode,
        sections,
        units,
    }
}

/// `pricing.levels-max` -> `PRICING_LEVELS_MAX`.
fn const_name(key: &str) -> String {
    let mut n: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    if n.is_empty() || n.starts_with(|c: char| c.is_ascii_digit()) {
        n.insert(0, '_');
    }
    n
}

/// A constant setting: a scalar, `null`, or a list of scalars of one kind.
fn constant(value: &Expr) -> Option<ir::ConstValue> {
    let scalar = |e: &Expr| match e {
        Expr::Str(s) => Some(Literal::Str(s.clone())),
        Expr::ClassName(c) => Some(Literal::Str(c.clone())),
        Expr::Int(i) => Some(Literal::Int(*i)),
        Expr::Float(f) => Some(Literal::Float(*f)),
        Expr::Bool(b) => Some(Literal::Bool(*b)),
        _ => None,
    };
    match value {
        Expr::Null => Some(ir::ConstValue::Null),
        Expr::Array(items) => {
            if items.iter().any(|i| i.key.is_some() || i.spread) {
                return None;
            }
            let mut list = Vec::new();
            for i in items {
                list.push(scalar(&i.value)?);
            }
            let floats = list.iter().any(|l| matches!(l, Literal::Float(_)));
            if floats {
                list = list
                    .into_iter()
                    .map(|l| match l {
                        Literal::Int(i) => Some(Literal::Float(i as f64)),
                        f @ Literal::Float(_) => Some(f),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()?;
            }
            let kinds: BTreeSet<u8> = list
                .iter()
                .map(|l| match l {
                    Literal::Str(_) => 0,
                    Literal::Int(_) => 1,
                    Literal::Float(_) => 2,
                    Literal::Bool(_) => 3,
                })
                .collect();
            (kinds.len() <= 1).then_some(ir::ConstValue::List(list))
        }
        other => scalar(other).map(ir::ConstValue::Scalar),
    }
}

/// Calls `f` for every leaf of a config array, with its dotted key.
fn walk(prefix: &str, items: &[crate::php::ArrayItem], f: &mut dyn FnMut(&str, &Expr)) {
    for (i, item) in items.iter().enumerate() {
        let key = match &item.key {
            Some(Expr::Str(k)) => k.clone(),
            Some(Expr::Int(n)) => n.to_string(),
            None => i.to_string(),
            Some(_) => continue,
        };
        let path = format!("{prefix}.{key}");
        match &item.value {
            Expr::Array(inner) if !inner.is_empty() && inner.iter().any(|i| i.key.is_some()) => {
                walk(&path, inner, f)
            }
            value => f(&path, value),
        }
    }
}

type Setting = (String, SettingType, Option<Literal>, Option<String>);

/// `env('X', default)` and its common wrappers, as a typed setting. `Ok(None)`: not from the
/// environment.
fn setting(value: &Expr) -> Result<Option<Setting>, String> {
    match value {
        Expr::Call(name, args) if name == "env" => {
            let Some(Expr::Str(env)) = Expr::positional(args, 0) else {
                return Err("env() with a computed variable name".to_owned());
            };
            match Expr::positional(args, 1) {
                None | Some(Expr::Null) => {
                    Ok(Some((env.clone(), SettingType::OptText, None, None)))
                }
                Some(Expr::Str(s)) => Ok(Some((
                    env.clone(),
                    SettingType::Text,
                    Some(Literal::Str(s.clone())),
                    None,
                ))),
                Some(Expr::Int(i)) => Ok(Some((
                    env.clone(),
                    SettingType::Int,
                    Some(Literal::Int(*i)),
                    None,
                ))),
                Some(Expr::Float(f)) => Ok(Some((
                    env.clone(),
                    SettingType::Float,
                    Some(Literal::Float(*f)),
                    None,
                ))),
                Some(Expr::Bool(b)) => Ok(Some((
                    env.clone(),
                    SettingType::Bool,
                    Some(Literal::Bool(*b)),
                    None,
                ))),
                Some(_) => Err("env() whose default is computed".to_owned()),
            }
        }
        Expr::Unary(
            op @ (UnOp::CastInt | UnOp::CastBool | UnOp::CastFloat | UnOp::CastString),
            inner,
        ) => {
            let Some((env, _, default, _)) = setting(inner)? else {
                return Ok(None);
            };
            // PHP casts null to 0 / false / 0.0 / "": a missing variable gets that value.
            Ok(Some(match op {
                UnOp::CastInt => (env, SettingType::Int, Some(literal_int(default)?), None),
                UnOp::CastBool => (env, SettingType::Bool, Some(literal_bool(default)?), None),
                UnOp::CastFloat => (env, SettingType::Float, Some(literal_float(default)?), None),
                _ => (
                    env,
                    SettingType::Text,
                    Some(default.unwrap_or(Literal::Str(String::new()))),
                    None,
                ),
            }))
        }
        Expr::Call(name, args) if name == "intval" || name == "boolval" || name == "floatval" => {
            let op = match name.as_str() {
                "intval" => UnOp::CastInt,
                "boolval" => UnOp::CastBool,
                _ => UnOp::CastFloat,
            };
            match Expr::positional(args, 0) {
                Some(inner) if args.len() == 1 => {
                    setting(&Expr::Unary(op, Box::new(inner.clone())))
                }
                _ => Err(format!("{name}() with more than one argument")),
            }
        }
        Expr::Call(name, args) if name == "filter_var" => {
            let flag = Expr::positional(args, 1);
            let is_bool = matches!(flag, Some(Expr::Const(c)) if c == "FILTER_VALIDATE_BOOL" || c == "FILTER_VALIDATE_BOOLEAN");
            match (Expr::positional(args, 0), is_bool, args.len()) {
                (Some(inner), true, 2) => {
                    setting(&Expr::Unary(UnOp::CastBool, Box::new(inner.clone())))
                }
                _ => Err("filter_var() other than FILTER_VALIDATE_BOOL".to_owned()),
            }
        }
        Expr::Call(name, args) if name == "explode" => {
            match (Expr::positional(args, 0), Expr::positional(args, 1)) {
                (Some(Expr::Str(sep)), Some(inner)) if args.len() == 2 => {
                    let Some((env, _, default, _)) = setting(inner)? else {
                        return Ok(None);
                    };
                    Ok(Some((env, SettingType::List, default, Some(sep.clone()))))
                }
                _ => Err("explode() other than explode(',', env(...))".to_owned()),
            }
        }
        Expr::Str(_)
        | Expr::Int(_)
        | Expr::Float(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Array(_)
        | Expr::ClassName(_) => Ok(None),
        Expr::Call(name, _) => Err(format!("computed by {name}()")),
        _ => Err("computed in PHP".to_owned()),
    }
}

fn literal_int(d: Option<Literal>) -> Result<Literal, String> {
    match d {
        None => Ok(Literal::Int(0)),
        Some(Literal::Int(i)) => Ok(Literal::Int(i)),
        Some(Literal::Str(s)) => s
            .trim()
            .parse()
            .map(Literal::Int)
            .map_err(|_| format!("(int) of the string {s:?}")),
        Some(Literal::Bool(b)) => Ok(Literal::Int(i64::from(b))),
        Some(Literal::Float(f)) => Ok(Literal::Int(f as i64)),
    }
}

fn literal_bool(d: Option<Literal>) -> Result<Literal, String> {
    match d {
        None => Ok(Literal::Bool(false)),
        Some(Literal::Bool(b)) => Ok(Literal::Bool(b)),
        Some(Literal::Int(i)) => Ok(Literal::Bool(i != 0)),
        Some(Literal::Str(s)) => Ok(Literal::Bool(!(s.is_empty() || s == "0"))),
        Some(Literal::Float(f)) => Ok(Literal::Bool(f != 0.0)),
    }
}

fn literal_float(d: Option<Literal>) -> Result<Literal, String> {
    match d {
        None => Ok(Literal::Float(0.0)),
        Some(Literal::Float(f)) => Ok(Literal::Float(f)),
        Some(Literal::Int(i)) => Ok(Literal::Float(i as f64)),
        Some(Literal::Str(s)) => s
            .trim()
            .parse()
            .map(Literal::Float)
            .map_err(|_| format!("(float) of the string {s:?}")),
        Some(Literal::Bool(b)) => Ok(Literal::Float(if b { 1.0 } else { 0.0 })),
    }
}

/// The app's own config files (not Laravel's, not a package's), as keys: with them, `config($key)`
/// with a key computed at run time reads what PHP reads, a whole file or a branch of one included.
pub fn app_files(facts: &Facts) -> BTreeSet<String> {
    facts
        .php_files_in("config")
        .iter()
        .map(|rel| {
            rel.trim_start_matches("config/")
                .trim_end_matches(".php")
                .to_owned()
        })
        .filter(|key| !FRAMEWORK.contains(&key.as_str()) && !is_package_file(facts, key))
        .collect()
}

/// The key of a `config($key)` that only running it tells: any setting.
pub const ANY_KEY: &str = "*";

/// The settings a `config($key)` whose text isn't written out may read: `prefix.*` where the text
/// starts with names, [`ANY_KEY`] where it doesn't. `None`: the key is written out.
pub fn computed_key(key: &Expr) -> Option<String> {
    let mut first = key;
    loop {
        first = match first {
            Expr::Str(_) if std::ptr::eq(first, key) => return None,
            Expr::Str(text) => {
                let names = text.rsplit_once('.').map(|(names, _)| names);
                return Some(match names.filter(|n| !n.is_empty()) {
                    Some(names) => format!("{names}.*"),
                    None => ANY_KEY.to_owned(),
                });
            }
            Expr::Interp(parts) if !parts.is_empty() => &parts[0],
            Expr::Binary(BinOp::Concat, left, _) => left,
            _ => return Some(ANY_KEY.to_owned()),
        };
    }
}

/// What the app's code does with settings whose key isn't written out, and the settings it changes
/// while it runs.
#[derive(Default)]
pub struct Used {
    /// The computed keys it reads ([`computed_key`]).
    pub read: BTreeSet<String>,
    /// The keys it sets (`config(['app.name' => $name])`, `Config::set('app.name', $name)`).
    pub set: BTreeSet<String>,
}

pub fn used(facts: &Facts) -> Used {
    let mut out = Used::default();
    let mut look = |e: &Expr| {
        let (setter, args) = match e {
            Expr::Call(name, args) if name == "config" => (false, args),
            Expr::StaticCall {
                class,
                method,
                args,
            } if matches!(
                class.trim_start_matches('\\'),
                "Config" | "Illuminate\\Support\\Facades\\Config"
            ) && matches!(method.as_str(), "set" | "prepend" | "push") =>
            {
                (true, args)
            }
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } if matches!(&**object, Expr::Call(name, none) if name == "config" && none.is_empty())
                && matches!(method.as_str(), "set" | "prepend" | "push") =>
            {
                (true, args)
            }
            _ => return,
        };
        match Expr::positional(args, 0) {
            Some(Expr::Array(items)) => {
                let keys = items.iter().filter_map(|i| i.key.as_ref());
                out.set.extend(keys.filter_map(|k| match k {
                    Expr::Str(k) => Some(k.clone()),
                    _ => None,
                }));
            }
            Some(Expr::Str(key)) if setter => {
                out.set.insert(key.clone());
            }
            Some(key) if !setter => out.read.extend(computed_key(key)),
            _ => {}
        }
    };
    for rel in facts.app_php_files() {
        let Some(file) = facts.parse(&rel) else {
            continue;
        };
        let methods = file.classes.iter().flat_map(|c| &c.methods);
        let bodies = methods.chain(&file.functions).map(|f| &f.body);
        for s in bodies.chain([&file.statements]).flatten() {
            crate::php::visit_stmt(s, &mut look);
        }
    }
    out
}

/// The keys of the array at `key`, a file or an array in one, where Laravel or a package merges
/// its own defaults into it: the ones either has, and the mark of an array with keys that aren't
/// known. Only the key itself for another array.
fn merged(facts: &Facts, key: &str) -> Vec<String> {
    let mut out = vec![key.to_owned()];
    let (file, option) = key.split_once('.').unwrap_or((key, ""));
    let unknown = |at: &str| format!("{at}.{}", ir::UNREAD_SETTING);
    if !is_laravels(file) {
        if option.is_empty() && is_package_file(facts, file) {
            out.push(unknown(file));
        }
        return out;
    }
    if !option.is_empty() && !merged_options(file).contains(&option) {
        return out;
    }
    if facts
        .parse(&format!("vendor/laravel/framework/config/{file}.php"))
        .is_none()
    {
        out.push(unknown(key));
    }
    for i in own_items(facts, file, option) {
        out.push(match i {
            Some(k) => format!("{key}.{k}"),
            None => unknown(key),
        });
    }
    if option.is_empty() {
        for option in merged_options(file) {
            out.extend(merged(facts, &format!("{file}.{option}")));
        }
    }
    out
}

/// The keys of one of Laravel's files, or of an array in it, in the order PHP's merged array has:
/// Laravel's own, then the app's. `None`: one the file doesn't write out.
fn own_items(facts: &Facts, file: &str, option: &str) -> Vec<Option<String>> {
    let mut out = Vec::new();
    for rel in [
        format!("vendor/laravel/framework/config/{file}.php"),
        format!("config/{file}.php"),
    ] {
        let Some(parsed) = facts.parse(&rel) else {
            continue;
        };
        let mut array = parsed.returned();
        if !option.is_empty() {
            array = array.and_then(|a| match a {
                Expr::Array(items) => items
                    .iter()
                    .rfind(|i| literal_key(i).as_deref() == Some(option))
                    .map(|i| &i.value),
                _ => None,
            });
        }
        match array {
            Some(Expr::Array(items)) => {
                for key in items.iter().map(literal_key) {
                    if !out.contains(&key) {
                        out.push(key);
                    }
                }
            }
            Some(_) => out.push(None),
            None => {}
        }
    }
    out
}

/// The place of `key`, found at `at` in one of the two files, in the array PHP merges them to.
fn merged_place(facts: &Facts, key: &str, at: &[usize]) -> Vec<usize> {
    let mut parts = key.splitn(4, '.');
    let file = parts.next().unwrap_or_default();
    let mut at = at.to_vec();
    if let Some(source) = at.first_mut() {
        *source = 0;
    }
    let mut option = "";
    for (depth, part) in parts.take(2).enumerate() {
        if depth == 1 && !merged_options(file).contains(&option) {
            break;
        }
        let items = own_items(facts, file, option);
        let place = items.iter().position(|k| k.as_deref() == Some(part));
        if let (Some(place), Some(i)) = (place, at.get_mut(depth + 1)) {
            *i = place;
        }
        option = part;
    }
    at
}

/// The config values `keys` (`app.key`, read by translated services with `config()`), from the
/// app's `config/<file>.php`, or Laravel's own copy in `vendor/laravel/framework/config` when the
/// app's file doesn't set it (Laravel merges the two). One the app sets while it runs (`set`)
/// isn't read.
pub fn php_config(
    facts: &Facts,
    keys: &BTreeSet<String>,
    set: &BTreeSet<String>,
) -> Vec<(String, ir::PhpConfigValue)> {
    let any = keys.contains(ANY_KEY);
    let mut all: BTreeSet<String> = BTreeSet::new();
    let mut joined: BTreeSet<String> = BTreeSet::new();
    let mut under = |prefix: &str| {
        let file = prefix.split('.').next().unwrap_or_default();
        if is_laravels(file) {
            joined.insert(file.to_owned());
        }
        all.extend(merged(facts, prefix));
    };
    for prefix in keys.iter().filter_map(|k| k.strip_suffix(".*")) {
        // `prefix.*`: the array at `prefix` (a computed key under a literal prefix).
        under(prefix);
    }
    if any {
        let own = facts.php_files_in("config");
        let own = own.iter().filter_map(|rel| {
            let name = rel.strip_prefix("config/")?;
            name.strip_suffix(".php")
        });
        for file in own.chain(FRAMEWORK.iter().copied()) {
            under(file);
        }
        under("services");
        under("concurrency");
    }
    let whole = |k: &&String| *k != ANY_KEY && !k.ends_with(".*");
    all.extend(keys.iter().filter(whole).cloned());
    let mut found: BTreeMap<String, (Vec<usize>, ir::PhpConfigValue)> = BTreeMap::new();
    for key in &all {
        if key.ends_with(ir::UNREAD_SETTING) {
            let last = (vec![usize::MAX], ir::PhpConfigValue::Missing);
            found.insert(key.clone(), last);
            continue;
        }
        let read = settings(facts, key);
        // A file that isn't there, beside those of packages that aren't known.
        if any
            && read.is_empty()
            && let Some((file, _)) = key.split_once('.')
            && !["config", "vendor/laravel/framework/config"]
                .iter()
                .any(|dir| facts.parse(&format!("{dir}/{file}.php")).is_some())
        {
            let none = ir::PhpConfigValue::Literal(ir::PhpLiteral::List(Vec::new()));
            found.insert(file.to_owned(), (Vec::new(), none));
        }
        for (path, at, value) in read {
            let file = path.split('.').next().unwrap_or_default();
            let at = if joined.contains(file) {
                merged_place(facts, &path, &at)
            } else {
                at
            };
            found.insert(path, (at, value));
        }
    }
    if any {
        // Another file is a package's, which gives its settings itself.
        let missing = (Vec::new(), ir::PhpConfigValue::Missing);
        found.insert(ir::UNREAD_SETTING.to_owned(), missing);
    }
    for key in set {
        let within = |of: &str, k: &str| k.strip_prefix(of).is_some_and(|r| r.starts_with('.'));
        let asked = all
            .iter()
            .any(|k| k == key || within(k, key) || within(key, k));
        if !asked {
            continue;
        }
        // A value above it stands for all it has.
        let above = found.keys().find(|k| within(k, key)).cloned();
        let key = above.unwrap_or_else(|| key.clone());
        found.retain(|k, _| !within(&key, k));
        found.insert(key, (vec![usize::MAX], ir::PhpConfigValue::Missing));
    }
    // A list, or a value that isn't read, holds what is under it.
    let held = |key: &str| {
        key.match_indices('.')
            .any(|(at, _)| found.contains_key(&key[..at]))
    };
    let mut out: Vec<_> = found
        .iter()
        .filter(|(key, _)| !held(key))
        .map(|(key, (at, value))| (key, at, value))
        .collect();
    // PHP's order: an array `config()` gives has the file's.
    let file = |key: &str| key.split('.').next().unwrap_or_default().to_owned();
    out.sort_by_key(|(key, at, _)| (file(key), (*at).clone()));
    out.into_iter()
        .map(|(key, _, value)| (key.clone(), value.clone()))
        .collect()
}

/// A setting: its dotted key, its place in the file, and its value.
type Placed = (String, Vec<usize>, ir::PhpConfigValue);

/// What `config($key)` reads in the app's file, or in Laravel's own: each value under the key, or
/// the list the key goes into. Nothing for a key PHP doesn't find (`config()` gives its default),
/// `Missing` where the files don't say.
fn settings(facts: &Facts, key: &str) -> Vec<Placed> {
    let mut parts = key.split('.');
    let file = parts.next().unwrap_or_default();
    let path: Vec<&str> = parts.collect();
    let unread = || vec![(key.to_owned(), Vec::new(), ir::PhpConfigValue::Missing)];
    for (source, rel) in [
        format!("config/{file}.php"),
        format!("vendor/laravel/framework/config/{file}.php"),
    ]
    .iter()
    .enumerate()
    {
        let Some(parsed) = facts.parse(rel) else {
            continue;
        };
        let Some(root) = parsed.statements.iter().find_map(|s| match s {
            crate::php::Stmt::Return(_, Some(e)) => Some(e),
            _ => None,
        }) else {
            return unread();
        };
        match setting_at(root, file, &path, vec![source]) {
            Place::Absent => {}
            Place::Unread => return unread(),
            Place::At(at, path, value) => {
                let mut out = Vec::new();
                leaves(value, &at, &path, facts, &mut out);
                return out;
            }
        }
    }
    // Laravel has these files, and a package may give its own file's keys.
    let framework = format!("vendor/laravel/framework/config/{file}.php");
    if (is_laravels(file) && facts.parse(&framework).is_none())
        || is_package_file(facts, file)
        // A directory's files have its name before theirs.
        || facts.app_dir.join("config").join(file).is_dir()
    {
        return unread();
    }
    Vec::new()
}

/// What `config($key)` gives as the name of a database connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionName {
    /// No name: the setting is absent, null or an empty text. PHP reads the current connection.
    Current,
    /// `env()` without a default (a name only where the variable is set), or a value the app's
    /// files don't say: code computes it, or a package may give it.
    Unsure,
    Named,
}

pub fn connection_name(facts: &Facts, key: &str) -> ConnectionName {
    let empty = |value: &ir::PhpLiteral| match value {
        ir::PhpLiteral::Null => true,
        ir::PhpLiteral::Str(s) => s.is_empty(),
        _ => false,
    };
    let numeric = |part: &str| part.parse::<u64>().is_ok();
    match settings(facts, key).as_slice() {
        [] => ConnectionName::Current,
        [(_, _, ir::PhpConfigValue::Missing)] => ConnectionName::Unsure,
        // The file has a list where the key goes on (`return [];`): it has no key that is a name.
        [(at, _, ir::PhpConfigValue::Literal(_))] if at != key && !key.split('.').any(numeric) => {
            let file = key.split('.').next().unwrap_or_default();
            if is_package_file(facts, file) {
                ConnectionName::Unsure
            } else {
                ConnectionName::Current
            }
        }
        [(_, _, ir::PhpConfigValue::Literal(value))] if empty(value) => ConnectionName::Current,
        [(_, _, ir::PhpConfigValue::Env { default, .. })] if empty(default) => {
            ConnectionName::Unsure
        }
        _ => ConnectionName::Named,
    }
}

/// Whether the app's file has just this text for the setting: no environment variable changes it.
pub(crate) fn says(facts: &Facts, key: &str, text: &str) -> bool {
    matches!(
        settings(facts, key).as_slice(),
        [(at, _, ir::PhpConfigValue::Literal(ir::PhpLiteral::Str(s)))] if at == key && s == text
    )
}

/// Whether the generated application sets up the database connection a query names: a name, or
/// `config:` and the key of the setting that has it. It has PHP's default connection, which is
/// stancl/tenancy's central one too, and makes a tenant's own where the tenant starts, under a name
/// PHP doesn't know. A query on any other, one to the same database included, is a gap in both
/// targets (`body_central.rs`).
pub(crate) fn sets_up(facts: &Facts, driver: ir::Driver, name: &str) -> bool {
    let default = default_connection(facts, driver);
    let Some(key) = name.strip_prefix("config:") else {
        return name == default;
    };
    // Two settings are one connection where the files give both the same name, or read both from
    // one variable.
    key == crate::models::CENTRAL_KEY
        && match settings(facts, key).as_slice() {
            [(_, _, ir::PhpConfigValue::Literal(ir::PhpLiteral::Str(central)))] => {
                *central == default
            }
            [(_, _, ir::PhpConfigValue::Env { name: central, .. })] => {
                match settings(facts, "database.default").as_slice() {
                    [(_, _, ir::PhpConfigValue::Env { name, .. })] => name == central,
                    // Laravel's own file.
                    [] | [(_, _, ir::PhpConfigValue::Missing)] => central == "DB_CONNECTION",
                    _ => false,
                }
            }
            _ => false,
        }
}

/// The name of PHP's default connection, whose settings the generated application has
/// ([`connection_settings`]).
fn default_connection(facts: &Facts, driver: ir::Driver) -> String {
    const KEY: &str = "database.default";
    let name = match driver {
        ir::Driver::Sqlite => "sqlite",
        ir::Driver::Postgres => "pgsql",
        ir::Driver::MySql => return "mysql".to_owned(),
    };
    let file = facts.parse("config/database.php");
    if let Some(Connection::Own(own, _)) = file.as_ref().map(|f| php_connection(f.returned(), name))
    {
        return own.to_owned();
    }
    // The file has no such connection written out: its default is the one it names.
    match settings(facts, KEY).as_slice() {
        [(at, _, ir::PhpConfigValue::Literal(ir::PhpLiteral::Str(s)))] if at == KEY => s.clone(),
        _ => name.to_owned(),
    }
}

/// Whether `mysql`, the connection whose settings are read ([`mysql_settings`]), is the default one
/// of an app generated for MySQL. The generated application starts with no other `DB_CONNECTION`.
pub(crate) fn mysql_is_default(facts: &Facts) -> bool {
    const KEY: &str = "database.default";
    let known = |name: &str| matches!(name, "mysql" | "sqlite");
    match settings(facts, KEY).as_slice() {
        [(at, _, ir::PhpConfigValue::Literal(ir::PhpLiteral::Str(s)))] => at == KEY && s == "mysql",
        // Laravel's own file has `env('DB_CONNECTION', 'sqlite')`.
        [(_, _, ir::PhpConfigValue::Env { name, default })] => {
            name == "DB_CONNECTION"
                && match default {
                    ir::PhpLiteral::Str(s) => known(s),
                    ir::PhpLiteral::Null => true,
                    _ => false,
                }
        }
        // The app's file leaves it to Laravel's, which isn't there to be read.
        [(_, place, ir::PhpConfigValue::Missing)] => place.is_empty(),
        _ => false,
    }
}

/// Whether a config file is a package's (`config/tenancy.php` of `stancl/tenancy`).
fn is_package_file(facts: &Facts, key: &str) -> bool {
    facts.packages().iter().any(|p| {
        let p = p.to_ascii_lowercase();
        let short = p
            .rsplit('/')
            .next()
            .unwrap_or(&p)
            .trim_start_matches("laravel-");
        short == key || short.trim_end_matches("-laravel") == key
    })
}

/// Where a path of keys leads in a config array.
enum Place<'a> {
    /// The key, its place in the file and its value.
    At(String, Vec<usize>, &'a Expr),
    /// PHP finds nothing there.
    Absent,
    /// The array has keys or values computed in PHP.
    Unread,
}

fn setting_at<'a>(root: &'a Expr, file: &str, path: &[&str], source: Vec<usize>) -> Place<'a> {
    let mut at = file.to_owned();
    let mut place = source;
    let mut cur = root;
    for part in path {
        match cur {
            Expr::Array(items) if items.iter().all(|i| i.key.is_none() && !i.spread) => {
                // `config()` goes into the list itself.
                return Place::At(at, place, cur);
            }
            Expr::Array(items) => {
                // An item after it whose key isn't written out may be the same key.
                let known = |i: &crate::php::ArrayItem| literal_key(i).is_some();
                let found = items
                    .iter()
                    .rposition(|i| literal_key(i).as_deref() == Some(*part));
                let after = found.map_or(0, |i| i + 1);
                let Some(i) = found.filter(|_| items[after..].iter().all(known)) else {
                    return if items.iter().all(known) {
                        Place::Absent
                    } else {
                        Place::Unread
                    };
                };
                at = format!("{at}.{part}");
                place.push(i);
                cur = &items[i].value;
            }
            // `env()` gives no array.
            Expr::Str(_)
            | Expr::Int(_)
            | Expr::Float(_)
            | Expr::Bool(_)
            | Expr::Null
            | Expr::ClassName(_)
            | Expr::Unary(UnOp::CastInt | UnOp::CastFloat | UnOp::CastBool, _) => {
                return Place::Absent;
            }
            Expr::Call(name, _) if name == "env" => return Place::Absent,
            _ => return Place::Unread,
        }
    }
    Place::At(at, place, cur)
}

/// An array item's key where the file writes it out.
fn literal_key(item: &crate::php::ArrayItem) -> Option<String> {
    match &item.key {
        Some(Expr::Str(k)) if !item.spread && !k.contains('.') => Some(k.clone()),
        Some(Expr::Int(k)) if !item.spread => Some(k.to_string()),
        _ => None,
    }
}

/// The values under `value`, an array's under their keys.
fn leaves(value: &Expr, key: &str, at: &[usize], facts: &Facts, out: &mut Vec<Placed>) {
    let place = |i: usize| [at, &[i][..]].concat();
    if let Expr::Array(items) = value
        && items.iter().any(|i| i.key.is_some() || i.spread)
    {
        let keys: Vec<Option<String>> = items.iter().map(literal_key).collect();
        for (i, k) in keys.iter().enumerate() {
            // A key written twice has its last value, in the first one's place.
            if let Some(k) = k
                && !keys[i + 1..].iter().any(|later| later.as_ref() == Some(k))
            {
                let key = format!("{key}.{k}");
                let first = keys.iter().position(|other| other.as_ref() == Some(k));
                let at = place(first.unwrap_or(i));
                if keys[i + 1..].iter().all(Option::is_some) {
                    leaves(&items[i].value, &key, &at, facts, out);
                } else {
                    // The items after it may have its key.
                    out.push((key, at, ir::PhpConfigValue::Missing));
                }
            }
        }
        // `config()` stops at the array as a whole, and at a key it doesn't have.
        if keys.iter().any(Option::is_none) {
            let key = format!("{key}.{}", ir::UNREAD_SETTING);
            out.push((key, place(items.len()), ir::PhpConfigValue::Missing));
        }
        return;
    }
    out.push((key.to_owned(), at.to_vec(), config_leaf(value, facts)));
}

/// A config leaf: `env('X', default)`, a literal, or either under PHP's `(int)`, `(float)` or
/// `(bool)` (applied to what `env()` gives, as PHP applies it).
fn config_leaf(e: &Expr, facts: &Facts) -> ir::PhpConfigValue {
    match e {
        Expr::Unary(op @ (UnOp::CastInt | UnOp::CastFloat | UnOp::CastBool), inner) => {
            let value = match config_leaf(inner, facts) {
                ir::PhpConfigValue::Env { name, default } => ir::PhpLiteral::Env {
                    name,
                    default: Box::new(default),
                },
                ir::PhpConfigValue::Literal(v) => v,
                ir::PhpConfigValue::Missing => return ir::PhpConfigValue::Missing,
            };
            let cast = match op {
                // PHP 8.5 warns while it reads the config file.
                UnOp::CastInt
                    if matches!(value, ir::PhpLiteral::Float(f)
                        if !(-9.223_372_036_854_776e18..9.223_372_036_854_776e18).contains(&f)) =>
                {
                    return ir::PhpConfigValue::Missing;
                }
                UnOp::CastInt => ir::PhpCast::Int,
                UnOp::CastFloat => ir::PhpCast::Float,
                _ => ir::PhpCast::Bool,
            };
            ir::PhpConfigValue::Literal(ir::PhpLiteral::Cast(cast, Box::new(value)))
        }
        Expr::Call(name, args) if name == "env" && !args.is_empty() && args.len() <= 2 => {
            let Some(Expr::Str(var)) = args.first().map(|a| &a.value) else {
                return ir::PhpConfigValue::Missing;
            };
            let default = match args.get(1).map(|a| &a.value) {
                None => Some(ir::PhpLiteral::Null),
                Some(d) => php_value_in(d, Some(facts)),
            };
            match default {
                Some(default) => ir::PhpConfigValue::Env {
                    name: var.clone(),
                    default,
                },
                None => ir::PhpConfigValue::Missing,
            }
        }
        other => php_value_in(other, Some(facts))
            .map_or(ir::PhpConfigValue::Missing, ir::PhpConfigValue::Literal),
    }
}

/// A PHP literal; with the facts, a class constant the app declares as a literal too
/// (`Rates::DEFAULT`).
fn php_value_in(e: &Expr, facts: Option<&Facts>) -> Option<ir::PhpLiteral> {
    Some(match e {
        // A list of scalars (`[10, 20, 50]`), in order.
        Expr::Array(items) if items.iter().all(|i| i.key.is_none() && !i.spread) => {
            let values: Option<Vec<ir::PhpLiteral>> = items
                .iter()
                .map(|i| php_value_in(&i.value, facts))
                .collect();
            ir::PhpLiteral::List(values?)
        }
        Expr::Null => ir::PhpLiteral::Null,
        Expr::Bool(b) => ir::PhpLiteral::Bool(*b),
        Expr::Int(i) => ir::PhpLiteral::Int(*i),
        Expr::Float(f) if f.is_finite() => ir::PhpLiteral::Float(*f),
        Expr::Str(s) => ir::PhpLiteral::Str(s.clone()),
        // `X::class`: the class's name, resolved (`LocalDriver::class` in a config array).
        Expr::ClassName(c) => ir::PhpLiteral::Str(c.trim_start_matches('\\').to_owned()),
        Expr::ClassConst(class, name) => {
            let facts = facts?;
            let class = class.trim_start_matches('\\');
            let (_, parsed) = facts.class(class)?;
            let c = parsed.class(class)?;
            let (_, value) = c.constants.iter().find(|(n, _)| n == name)?;
            return php_value_in(value, None);
        }
        _ => return None,
    })
}

#[cfg(test)]
mod connection_tests {
    use super::*;

    fn read(
        driver: ir::Driver,
        options: &str,
    ) -> crate::Result<(ir::ConnectionSettings, Vec<String>)> {
        let name = if driver == ir::Driver::Sqlite {
            "sqlite"
        } else {
            "pgsql"
        };
        let charset = if driver == ir::Driver::Sqlite {
            ""
        } else {
            "'charset'=>'utf8',"
        };
        let source = format!(
            "<?php return ['connections'=>['{name}'=>['driver'=>'{name}', {charset} {options}]]];"
        );
        let file = crate::php::parse(source.as_bytes());
        let Connection::Own(name, entries) = php_connection(file.returned(), name) else {
            panic!("{source}");
        };
        own_connection(name, driver, &entries, &["public".to_owned()])
    }

    /// Laravel 11.45, 12.68 and 13.20, and the settings those files spell as a null.
    #[test]
    fn laravels_own_files_say_nothing() {
        for options in [
            "'url'=>env('DB_URL'), 'database'=>env('DB_DATABASE', database_path('database.sqlite')), 'prefix'=>'', 'foreign_key_constraints'=>env('DB_FOREIGN_KEYS', true), 'busy_timeout'=>null, 'journal_mode'=>null, 'synchronous'=>null",
            "'prefix'=>'', 'prefix_indexes'=>null, 'foreign_key_constraints'=>env('DB_FOREIGN_KEYS', true), 'transaction_mode'=>'DEFERRED', 'pragmas'=>[]",
        ] {
            let (settings, notes) = read(ir::Driver::Sqlite, options).unwrap();
            assert_eq!(
                settings,
                laravels_connection(ir::Driver::Sqlite),
                "{options}"
            );
            assert!(notes.is_empty(), "{notes:?}");
        }
        for options in [
            "'charset'=>env('DB_CHARSET', 'utf8'), 'prefix'=>'', 'prefix_indexes'=>true, 'search_path'=>'public', 'sslmode'=>'prefer'",
            "'charset'=>env('DB_CHARSET', 'utf8'), 'search_path'=>'public', 'sslmode'=>'prefer', 'pooled'=>env('DB_POOLED', false), 'direct'=>array_filter(['host'=>env('DB_DIRECT_HOST')])",
        ] {
            let (settings, notes) = read(ir::Driver::Postgres, options).unwrap();
            assert_eq!(
                settings,
                laravels_connection(ir::Driver::Postgres),
                "{options}"
            );
            assert!(notes.is_empty(), "{notes:?}");
        }
    }

    #[test]
    fn a_setting_that_changes_answers_is_kept_or_named() {
        let (settings, _) = read(ir::Driver::Sqlite, "").unwrap();
        assert_eq!(settings.foreign_keys, ir::Toggle::default());
        let (settings, _) =
            read(ir::Driver::Postgres, "'search_path'=>['public', 'shared']").unwrap();
        assert_eq!(settings.search_path.unwrap().default, "public,shared");
        let (settings, notes) = read(ir::Driver::Postgres, "'sslmode'=>'verify-full'").unwrap();
        assert_eq!(settings.sslmode.unwrap().default, "verify-full");
        assert_eq!(notes.len(), 1);
        let (settings, _) = read(ir::Driver::Postgres, "'timezone'=>env('DB_ZONE')").unwrap();
        assert_eq!(settings.checks.last().unwrap().env, "DB_ZONE");
        let kept = ir::ServerZone::KeptWithout("DB_ZONE".to_owned());
        assert_eq!(settings.server_zone, kept);
        for zone in ["'UTC'", "env('DB_ZONE', 'UTC')"] {
            let (settings, _) = read(ir::Driver::Postgres, &format!("'timezone'=>{zone}")).unwrap();
            assert_eq!(settings.server_zone, ir::ServerZone::Unused, "{zone}");
        }
        for (driver, options) in [
            (ir::Driver::Sqlite, "'prefix'=>'app_'"),
            (ir::Driver::Sqlite, "'prefix'=>prefix()"),
            (ir::Driver::Sqlite, "'pragmas'=>['case_sensitive_like'=>1]"),
            (ir::Driver::Sqlite, "'pragmas'=>['foreign_keys'=>1]"),
            (ir::Driver::Sqlite, "'foreign_key_constraints'=>keys()"),
            (
                ir::Driver::Sqlite,
                "'options'=>[\\PDO::ATTR_STRINGIFY_FETCHES=>true]",
            ),
            (ir::Driver::Postgres, "'charset'=>null"),
            (ir::Driver::Postgres, "'charset'=>'latin1'"),
            (ir::Driver::Postgres, "'timezone'=>'Europe/Istanbul'"),
            (ir::Driver::Postgres, "'isolation_level'=>'serializable'"),
            (ir::Driver::Postgres, "'search_path'=>'shared'"),
            (ir::Driver::Postgres, "'sslmode'=>mode()"),
            (ir::Driver::Postgres, "'read'=>['prefix'=>'r_']"),
        ] {
            let key = options.split('\'').nth(1).unwrap();
            let error = read(driver, options).unwrap_err().to_string();
            assert!(error.contains(&format!(".{key}. ")), "{options}: {error}");
        }
    }

    #[test]
    fn a_setting_of_speed_or_safety_is_reported() {
        for (driver, options) in [
            (ir::Driver::Sqlite, "'busy_timeout'=>5000"),
            (ir::Driver::Sqlite, "'synchronous'=>'NORMAL'"),
            (ir::Driver::Sqlite, "'transaction_mode'=>'IMMEDIATE'"),
            (ir::Driver::Sqlite, "'pragmas'=>['cache_size'=>-2000]"),
            (ir::Driver::Postgres, "'synchronous_commit'=>'off'"),
            (ir::Driver::Postgres, "'sslrootcert'=>'/ca.pem'"),
            (ir::Driver::Postgres, "'pooled'=>true"),
            (
                ir::Driver::Postgres,
                "'options'=>[\\PDO::ATTR_PERSISTENT=>true]",
            ),
            (ir::Driver::Postgres, "'read'=>['host'=>['a', 'b']]"),
        ] {
            assert_eq!(read(driver, options).unwrap().1.len(), 1, "{options}");
        }
    }

    #[test]
    fn the_default_connection_is_the_one_read() {
        let source = "<?php return ['default'=>env('DB_CONNECTION', 'main'), 'connections'=>['main'=>['driver'=>'pgsql'], 'pgsql'=>['driver'=>'pgsql']]];";
        let file = crate::php::parse(source.as_bytes());
        assert!(matches!(
            php_connection(file.returned(), "pgsql"),
            Connection::Own("main", _)
        ));
        assert!(matches!(
            php_connection(file.returned(), "sqlite"),
            Connection::Laravels
        ));
    }
}

#[cfg(test)]
mod mysql_tests {
    use super::*;

    fn settings(options: &str) -> crate::Result<ir::MySqlSettings> {
        connection(&format!(
            "'strict'=>true, 'charset'=>'utf8mb4', 'collation'=>'utf8mb4_unicode_ci', {options}"
        ))
    }

    #[test]
    fn a_connection_of_the_apps_own_names_its_strict_mode() {
        for config in [
            "",
            "'strict'=>false",
            "'strict'=>null",
            "'strict'=>env('DB_STRICT', true)",
        ] {
            let err = connection(config).unwrap_err().to_string();
            assert!(err.contains("connections.mysql.strict"), "{err}");
        }
    }

    fn connection(options: &str) -> crate::Result<ir::MySqlSettings> {
        let source = format!("<?php return ['connections'=>['mysql'=>[{options}]]];");
        let file = crate::php::parse(source.as_bytes());
        mysql_connection(file.returned(), true)
    }

    #[test]
    fn mysql_accepts_the_stock_conditional_ca_option_only() {
        let options = "'options' => extension_loaded('pdo_mysql') ? array_filter([
            (PHP_VERSION_ID >= 80500 ? Mysql::ATTR_SSL_CA : PDO::MYSQL_ATTR_SSL_CA)
                => env('MYSQL_ATTR_SSL_CA'),
        ]) : []";
        settings(options).unwrap();
        settings(&options.replace(
            "(PHP_VERSION_ID >= 80500 ? Mysql::ATTR_SSL_CA : PDO::MYSQL_ATTR_SSL_CA)",
            "PDO::MYSQL_ATTR_SSL_CA",
        ))
        .unwrap();
        assert!(settings(&options.replace("SSL_CA", "SSL_KEY")).is_err());
        assert!(settings("'charset'=>env('DB_CHARSET','latin1')").is_err());
        assert!(settings("'read'=>['host'=>'other']").is_err());
    }

    #[test]
    fn mysql_distinguishes_the_server_default_from_an_explicit_zone() {
        assert!(settings("'driver'=>'mysql'").unwrap().timezone.is_none());
        let zone = settings("'timezone'=>env('DB_TIMEZONE', '+03:00')")
            .unwrap()
            .timezone
            .unwrap();
        assert_eq!(zone.env.as_deref(), Some("DB_TIMEZONE"));
        assert_eq!(zone.default, "+03:00");
        let zone = settings("'timezone'=>'Europe/Berlin'")
            .unwrap()
            .timezone
            .unwrap();
        assert_eq!(zone.default, "Europe/Berlin");
        assert!(zone.env.is_none());
        for key in [
            "'timezone'=>computed()",
            "'strict'=>false",
            "'modes'=>[]",
            "'prefix'=>'p_'",
            "'driver'=>'mariadb'",
            "'options'=>[123=>true]",
        ] {
            assert!(settings(key).is_err(), "{key}");
        }
    }
}
