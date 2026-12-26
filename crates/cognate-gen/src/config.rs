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
    if !matches!(at(&options, "pragmas"), Some(None | Some(Expr::Null))) {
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

/// Read the PHP connection without booting the application or reading a deployment's .env.
pub(crate) fn mysql_settings(facts: &Facts) -> crate::Result<ir::MySqlSettings> {
    const FILE: &str = "config/database.php";
    match facts.parse(FILE) {
        Some(file) if file.parse_errors == 0 => mysql_connection(file.returned()),
        None if !facts.app_dir.join(FILE).exists() => mysql_connection(None),
        _ => Err(crate::Error::new(
            "cannot read the MySQL connection in config/database.php".into(),
        )),
    }
}

fn mysql_connection(root: Option<&Expr>) -> crate::Result<ir::MySqlSettings> {
    let bad = |key: &str| {
        crate::Error::new(format!(
            "unsupported config/database.php setting: connections.mysql.{key}"
        ))
    };
    let mut settings = ir::MySqlSettings::default();
    let mut strict = false;
    let mut value = root.ok_or_else(|| bad("strict"))?;
    for key in ["connections", "mysql"] {
        let entries = fields(value).ok_or_else(|| bad(key))?;
        value = entries
            .filter(|(name, _)| *name == key)
            .last()
            .ok_or_else(|| bad(key))?
            .1;
    }
    for (key, v) in fields(value).ok_or_else(|| bad("options"))? {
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
            ("timezone", Expr::Null) => {}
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
            ("prefix_indexes", _) | ("engine", Expr::Null) => {}
            ("prefix", Expr::Str(s)) if s.is_empty() => {}
            ("charset", _)
                if setting().is_some_and(|s| {
                    s.default == "utf8mb4" && s.env.as_deref().is_none_or(|k| k == "DB_CHARSET")
                }) => {}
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
    if !strict {
        return Err(bad("strict"));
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
mod mysql_tests {
    use super::*;

    fn settings(options: &str) -> crate::Result<ir::MySqlSettings> {
        connection(&format!("'strict'=>true, {options}"))
    }

    #[test]
    fn mysql_requires_explicit_strict_mode() {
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
        mysql_connection(file.returned())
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
