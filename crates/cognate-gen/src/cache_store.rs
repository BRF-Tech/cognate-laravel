//! The PHP app's cache store, proved from its sources (generators v0.12, design D): when
//! `config/cache.php`'s default store is `database`, translated `Cache::` calls read and write
//! the PHP app's own `cache` table (`src/php_cache.rs`), so both apps see the same entries.
//!
//! What is read, at generation time:
//! - the store `cache.default` names by its literal default (`env('CACHE_STORE', 'database')`),
//!   and each store's driver, table, connection and prefix (the app's `config/cache.php`, with
//!   Laravel's own `stores` merged in: `LoadConfiguration::mergeableOptions`, Laravel 13.45
//!   `src/Illuminate/Foundation/Bootstrap/LoadConfiguration.php:140-152`); the store itself is
//!   chosen at run time, from the environment, as PHP chooses it;
//! - listeners of Laravel's cache events (`Illuminate\Cache\Events\*`, fired by
//!   `Repository::event`, Repository.php:1053-1056): the app's own code, its wildcard listeners
//!   (php-facts), and the packages Laravel discovers (`vendor/composer/installed.json`); a
//!   listener makes every call a gap, `(b)` for a package, `not_yet` for the app;
//! - stancl/tenancy: a call that can run inside a tenant is `not_yet` (its cache bootstrapper
//!   changes the store per tenant).

use std::path::Path;

use crate::facts::Facts;
use crate::names;
use crate::php::{self, Expr, UnOp};

/// A text setting of `config/cache.php`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setting {
    /// A literal (`None`: PHP's `null`).
    Lit(Option<String>),
    /// `env($name, $default)`.
    Env {
        name: String,
        default: Option<String>,
    },
}

impl Setting {
    /// The value without the environment.
    fn literal(&self) -> Option<&str> {
        match self {
            Setting::Lit(v) => v.as_deref(),
            Setting::Env { default, .. } => default.as_deref(),
        }
    }

    fn render(&self) -> String {
        match self {
            Setting::Lit(v) => format!("setting(None, {})", opt_lit(v.as_deref())),
            Setting::Env { name, default } => format!(
                "setting(Some({}), {})",
                names::string_literal(name),
                opt_lit(default.as_deref())
            ),
        }
    }

    fn php(&self) -> String {
        let lit = |v: Option<&str>| v.map_or("null".to_owned(), |v| format!("'{v}'"));
        match self {
            Setting::Lit(v) => lit(v.as_deref()),
            Setting::Env {
                name,
                default: None,
            } => format!("env('{name}')"),
            Setting::Env { name, default } => format!("env('{name}', {})", lit(default.as_deref())),
        }
    }
}

fn opt_lit(v: Option<&str>) -> String {
    match v {
        Some(v) => format!("Some({})", names::string_literal(v)),
        None => "None".to_owned(),
    }
}

/// `cache.prefix` (or a store's own `prefix`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prefix {
    Lit(Option<String>),
    /// `env($name, <default>)`.
    Env {
        name: String,
        default: Box<Prefix>,
    },
    /// `Str::slug((string) env($env, $default), $separator).$suffix` (Laravel's own form).
    Slug {
        env: String,
        default: String,
        separator: char,
        suffix: String,
    },
}

impl Prefix {
    /// Rust that computes the prefix as PHP's string concatenation sees the value.
    fn render(&self) -> String {
        match self {
            Prefix::Lit(v) => format!(
                "{}.to_owned()",
                names::string_literal(v.as_deref().unwrap_or(""))
            ),
            Prefix::Env { name, default } => format!(
                "match php_env({}) {{ None => {}, Some(EnvValue::Text(t)) => t, Some(EnvValue::Bool(true)) => \"1\".to_owned(), Some(EnvValue::Bool(false) | EnvValue::Null) => String::new() }}",
                names::string_literal(name),
                default.render()
            ),
            Prefix::Slug {
                env,
                default,
                separator,
                suffix,
            } => format!(
                "format!(\"{{}}{{}}\", slug(&setting_text({}, {}), {separator:?})?, {})",
                names::string_literal(env),
                names::string_literal(default),
                names::string_literal(suffix)
            ),
        }
    }
}

/// A store of `cache.stores`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreKind {
    Database {
        connection: Setting,
        table: Setting,
        prefix: Option<Prefix>,
    },
    Array,
    /// Another driver (`file`, `redis`, ...), or a store whose settings aren't read: fails closed.
    Other(String),
}

/// The PHP app's cache configuration, as far as `src/php_cache.rs` needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The file it was read from.
    pub file: String,
    pub default: Setting,
    pub stores: Vec<(String, StoreKind)>,
    pub prefix: Prefix,
}

/// What the generator proved about the cache store.
#[derive(Debug, Clone, Default)]
pub struct Proof {
    pub config: Option<Config>,
    /// Why the store isn't proved `database` (the config, its default), for the gap texts.
    pub not_database: Option<String>,
    /// A listener of Laravel's cache events: (a package's name, or `None` for the app; evidence).
    pub listener: Option<(Option<String>, String)>,
    /// stancl/tenancy is installed (evidence).
    pub tenancy: Option<String>,
}

impl Proof {
    /// The default store is the PHP app's `database` store.
    pub fn database(&self) -> bool {
        self.config.is_some() && self.not_database.is_none()
    }
}

/// The cache events' classes (Laravel 13.45 `src/Illuminate/Cache/Events/`).
const EVENTS: &[&str] = &[
    "CacheEvent",
    "CacheFlushed",
    "CacheFlushFailed",
    "CacheFlushing",
    "CacheHit",
    "CacheMissed",
    "ForgettingKey",
    "KeyForgetFailed",
    "KeyForgotten",
    "KeyWriteFailed",
    "KeyWritten",
    "RetrievingKey",
    "RetrievingManyKeys",
    "WritingKey",
    "WritingManyKeys",
];

const EVENTS_NS: &str = "Illuminate\\Cache\\Events";

pub fn prove(facts: &Facts) -> Proof {
    let mut proof = Proof::default();
    match config(facts) {
        Ok(c) => {
            let name = c.default.literal().map(str::to_owned);
            let store = name
                .as_deref()
                .and_then(|n| c.stores.iter().find(|(s, _)| s == n));
            proof.not_database = match (name.as_deref(), store) {
                (None, _) => Some(format!(
                    "{}: `default` is {}, which names no store",
                    c.file,
                    c.default.php()
                )),
                (Some(n), None) => {
                    Some(format!("{}: the default store `{n}` isn't defined", c.file))
                }
                (Some(_), Some((_, StoreKind::Database { .. }))) => None,
                (Some(n), Some((_, k))) => Some(format!(
                    "{}: the default store `{n}` ({}) isn't `database`",
                    c.file,
                    match k {
                        StoreKind::Array => "driver `array`".to_owned(),
                        StoreKind::Other(d) => d.clone(),
                        StoreKind::Database { .. } => String::new(),
                    }
                )),
            };
            proof.config = Some(c);
        }
        Err(why) => proof.not_database = Some(why),
    }
    proof.listener = listener(facts);
    proof.tenancy = tenancy(facts);
    proof
}

/// The return value of a config file.
fn config_root(facts: &Facts, rel: &str) -> Option<Vec<php::ArrayItem>> {
    let parsed = facts.parse(rel)?;
    parsed.statements.iter().find_map(|s| match s {
        php::Stmt::Return(_, Some(Expr::Array(items))) => Some(items.clone()),
        _ => None,
    })
}

fn item<'a>(items: &'a [php::ArrayItem], key: &str) -> Option<&'a Expr> {
    items
        .iter()
        .find(|i| matches!(&i.key, Some(Expr::Str(k)) if k == key))
        .map(|i| &i.value)
}

fn config(facts: &Facts) -> Result<Config, String> {
    const APP: &str = "config/cache.php";
    const LARAVEL: &str = "vendor/laravel/framework/config/cache.php";
    let app = config_root(facts, APP);
    let laravel = config_root(facts, LARAVEL);
    let (file, root) = match (&app, &laravel) {
        (Some(a), _) => (APP, a),
        (None, Some(l)) => (LARAVEL, l),
        (None, None) => {
            return Err(
                "no config/cache.php (nor Laravel's own) to read the cache store from".to_owned(),
            );
        }
    };
    let file = file.to_owned();
    let default = match item(root, "default") {
        Some(e) => setting(e).ok_or_else(|| {
            format!("{file}: `default` isn't a literal or env() with a literal default")
        })?,
        None => match laravel.as_deref().and_then(|l| item(l, "default")) {
            Some(e) => setting(e).ok_or_else(|| format!("{LARAVEL}: `default` isn't read"))?,
            None => Setting::Lit(None),
        },
    };
    // The app's stores, then Laravel's (`mergeableOptions`: `cache` => `stores`).
    let mut stores: Vec<(String, StoreKind)> = Vec::new();
    for items in [
        app.as_deref().and_then(|a| item(a, "stores")),
        laravel.as_deref().and_then(|l| item(l, "stores")),
    ]
    .into_iter()
    .flatten()
    {
        let Expr::Array(list) = items else { continue };
        for i in list {
            let Some(Expr::Str(name)) = &i.key else {
                continue;
            };
            if stores.iter().any(|(n, _)| n == name) {
                continue;
            }
            stores.push((name.clone(), store(&i.value)));
        }
    }
    let prefix = match item(root, "prefix") {
        Some(e) => {
            prefix(e).ok_or_else(|| format!("{file}: `prefix` isn't a form the generator reads"))?
        }
        None => Prefix::Lit(None),
    };
    Ok(Config {
        file,
        default,
        stores,
        prefix,
    })
}

/// `'x'`, `null`, `env('X')` or `env('X', 'x' | null)`.
fn setting(e: &Expr) -> Option<Setting> {
    match e {
        Expr::Str(s) => Some(Setting::Lit(Some(s.clone()))),
        Expr::Null => Some(Setting::Lit(None)),
        Expr::Call(name, args) if name == "env" && !args.is_empty() && args.len() <= 2 => {
            let Expr::Str(var) = &args[0].value else {
                return None;
            };
            let default = match args.get(1).map(|a| &a.value) {
                None | Some(Expr::Null) => None,
                Some(Expr::Str(d)) => Some(d.clone()),
                Some(_) => return None,
            };
            Some(Setting::Env {
                name: var.clone(),
                default,
            })
        }
        _ => None,
    }
}

fn store(e: &Expr) -> StoreKind {
    let Expr::Array(items) = e else {
        return StoreKind::Other("a store that isn't an array".to_owned());
    };
    let driver = match item(items, "driver") {
        Some(Expr::Str(d)) => d.clone(),
        _ => return StoreKind::Other("a driver that isn't a literal".to_owned()),
    };
    match driver.as_str() {
        "array" => StoreKind::Array,
        "database" => {
            let connection = match item(items, "connection") {
                None => Some(Setting::Lit(None)),
                Some(e) => setting(e),
            };
            let table = item(items, "table").and_then(setting);
            let own_prefix = match item(items, "prefix") {
                None => Some(None),
                Some(Expr::Str(p)) => Some(Some(Prefix::Lit(Some(p.clone())))),
                Some(_) => None,
            };
            match (connection, table, own_prefix) {
                (Some(connection), Some(table), Some(prefix)) => StoreKind::Database {
                    connection,
                    table,
                    prefix,
                },
                _ => StoreKind::Other(
                    "driver `database` with a connection, table or prefix the generator doesn't read"
                        .to_owned(),
                ),
            }
        }
        other => StoreKind::Other(format!("driver `{other}`")),
    }
}

pub(crate) fn prefix(e: &Expr) -> Option<Prefix> {
    match e {
        Expr::Str(s) => Some(Prefix::Lit(Some(s.clone()))),
        Expr::Null => Some(Prefix::Lit(None)),
        Expr::Call(name, args) if name == "env" && !args.is_empty() && args.len() <= 2 => {
            let Expr::Str(var) = &args[0].value else {
                return None;
            };
            let default = match args.get(1) {
                None => Prefix::Lit(None),
                Some(a) => prefix(&a.value)?,
            };
            Some(Prefix::Env {
                name: var.clone(),
                default: Box::new(default),
            })
        }
        // `Str::slug((string) env('APP_NAME', 'laravel')).'-cache-'` (Laravel 13), or with `'_'`.
        Expr::Binary(php::BinOp::Concat, l, r) => {
            let Expr::Str(suffix) = &**r else {
                return None;
            };
            let Expr::StaticCall {
                class,
                method,
                args,
            } = &**l
            else {
                return None;
            };
            let class = class.trim_start_matches('\\');
            if !(class == "Illuminate\\Support\\Str" || class == "Str")
                || method != "slug"
                || args.is_empty()
                || args.len() > 2
                || args.iter().any(|a| a.name.is_some() || a.spread)
            {
                return None;
            }
            let separator = match args.get(1).map(|a| &a.value) {
                None => '-',
                Some(Expr::Str(s)) if s.chars().count() == 1 => s.chars().next()?,
                Some(_) => return None,
            };
            let inner = match &args[0].value {
                Expr::Unary(UnOp::CastString, inner) => &**inner,
                other => other,
            };
            let Expr::Call(name, env_args) = inner else {
                return None;
            };
            if name != "env" || env_args.len() != 2 {
                return None;
            }
            let (Expr::Str(env), Expr::Str(default)) = (&env_args[0].value, &env_args[1].value)
            else {
                return None;
            };
            Some(Prefix::Slug {
                env: env.clone(),
                default: default.clone(),
                separator,
                suffix: suffix.clone(),
            })
        }
        _ => None,
    }
}

/// A listener of Laravel's cache events: the app's code that names them, a wildcard listener
/// php-facts saw that matches one, or a package Laravel discovers whose code names them.
fn listener(facts: &Facts) -> Option<(Option<String>, String)> {
    let names = |text: &str| text.lines().position(|l| l.contains(EVENTS_NS));
    if let Some(at) = in_app(facts, &names) {
        return Some((None, at));
    }
    if let Some(events) = &facts.events {
        for w in &events.wildcards {
            if EVENTS.iter().any(|e| glob(w, &format!("{EVENTS_NS}\\{e}"))) {
                return Some((None, format!("a wildcard listener `{w}` (php-facts)")));
            }
        }
        for event in events.listeners.keys() {
            if event.starts_with(EVENTS_NS) {
                return Some((None, format!("a listener of `{event}` (php-facts)")));
            }
        }
    }
    in_packages(facts, &names).map(|(package, at)| (Some(package), at))
}

/// Where a file's text holds what is looked for: the line, from 0.
pub(crate) type Find<'f> = dyn Fn(&str) -> Option<usize> + 'f;

/// The first place in the app's own code `find` finds, as `file:line`.
pub(crate) fn in_app(facts: &Facts, find: &Find<'_>) -> Option<String> {
    ["app", "Modules", "routes", "bootstrap", "config", "src"]
        .iter()
        .find_map(|dir| mentions(&facts.app_dir, dir, 6, find))
}

/// The first place `find` finds in a package whose providers Laravel discovers: the package and
/// `file:line`.
pub(crate) fn in_packages(facts: &Facts, find: &Find<'_>) -> Option<(String, String)> {
    let installed =
        std::fs::read_to_string(facts.app_dir.join("vendor/composer/installed.json")).ok()?;
    let doc: serde_json::Value = serde_json::from_str(&installed).ok()?;
    let packages = doc
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .or_else(|| doc.as_array())?;
    for p in packages {
        let Some(name) = p.get("name").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let providers = &p["extra"]["laravel"]["providers"];
        if name == "laravel/framework" || !providers.as_array().is_some_and(|a| !a.is_empty()) {
            continue;
        }
        let dir = format!("vendor/{name}");
        if let Some(at) = mentions(&facts.app_dir, &dir, 12, find) {
            return Some((name.to_owned(), at));
        }
    }
    None
}

/// The first `.php` file under `root/rel` where `find` finds something, as `file:line`.
fn mentions(root: &Path, rel: &str, depth: usize, find: &Find<'_>) -> Option<String> {
    let dir = root.join(rel);
    let mut entries: Vec<_> = std::fs::read_dir(&dir).ok()?.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = e.path();
        let child = format!("{rel}/{name}");
        let skipped = matches!(
            name.as_str(),
            "vendor" | "node_modules" | "storage" | "tests" | ".git"
        );
        if path.is_dir() {
            if depth > 0
                && !skipped
                && let Some(at) = mentions(root, &child, depth - 1, find)
            {
                return Some(at);
            }
        } else if name.ends_with(".php")
            && let Ok(text) = std::fs::read_to_string(&path)
            && let Some(i) = find(&text)
        {
            return Some(format!("{child}:{}", i + 1));
        }
    }
    None
}

/// `Str::is`'s `*` pattern.
fn glob(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let mut rest = name;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            let Some(r) = rest.strip_prefix(part) else {
                return false;
            };
            rest = r;
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    true
}

/// Where the app says that it uses stancl/tenancy.
pub(crate) fn tenancy(facts: &Facts) -> Option<String> {
    if facts.app_dir.join("vendor/stancl/tenancy").is_dir() {
        return Some("vendor/stancl/tenancy".to_owned());
    }
    if facts.app_dir.join("config/tenancy.php").is_file() {
        return Some("config/tenancy.php".to_owned());
    }
    facts
        .packages()
        .iter()
        .any(|p| p.eq_ignore_ascii_case("stancl/tenancy"))
        .then(|| "stancl/tenancy (the audit's packages)".to_owned())
}

/// The end of the generated `src/php_cache.rs`: the store `config/cache.php` names, resolved at
/// run time as `CacheManager::store()` resolves it (Laravel 13.45 `src/Illuminate/Cache/
/// CacheManager.php:65-70, :116-127, :184-218, :460-497`).
pub fn render(c: &Config) -> String {
    let mut s = format!(
        "\n// ---------------------------------------------------------------------------------------------\n// The PHP app's cache configuration ({}), read when the generator ran.\n// ---------------------------------------------------------------------------------------------\n\n",
        c.file
    );
    s.push_str(&format!(
        "/// `cache.default`: {}.\nfn store() -> laravel::Result<Store> {{\n    let Some(name) = {}? else {{\n        return Err(fail(\"`cache.default` is null: Laravel's `null` store keeps nothing\"));\n    }};\n    match name.as_str() {{\n",
        c.default.php(),
        c.default.render()
    ));
    for (name, kind) in &c.stores {
        let arm = match kind {
            StoreKind::Array => "Ok(Store::Array)".to_owned(),
            StoreKind::Database {
                connection,
                table,
                prefix,
            } => {
                // An empty connection is the default one (`DatabaseManager::connection()`).
                // `$config['prefix'] ?? config('cache.prefix')` (CacheManager::getPrefix).
                let p = prefix.as_ref().unwrap_or(&c.prefix);
                format!(
                    "Ok(Store::Database {{\n            connection: {}?.filter(|name| !name.is_empty()),\n            table: {}?.ok_or_else(|| fail({}))?,\n            prefix: {},\n        }})",
                    connection.render(),
                    table.render(),
                    names::string_literal(&format!("the `{name}` store's table is null")),
                    p.render()
                )
            }
            StoreKind::Other(what) => format!(
                "Err(fail({}))",
                names::string_literal(&format!(
                    "the store `{name}` ({what}) isn't shared with the PHP app"
                ))
            ),
        };
        s.push_str(&format!(
            "        {} => {arm},\n",
            names::string_literal(name)
        ));
    }
    s.push_str(
        "        // `CacheManager::resolve()`.\n        other => Err(crate::errors::Exception::app(\n            &[\"InvalidArgumentException\", \"LogicException\", \"Exception\", \"Throwable\"],\n            format!(\"Cache store [{other}] is not defined.\"),\n            Vec::new(),\n        )),\n    }\n}\n",
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expr(src: &str) -> Expr {
        let file =
            php::parse(format!("<?php use Illuminate\\Support\\Str; return {src};").as_bytes());
        match file.statements.last() {
            Some(php::Stmt::Return(_, Some(e))) => e.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn laravels_prefix_forms_are_read() {
        assert_eq!(
            prefix(&expr(
                "env('CACHE_PREFIX', Str::slug((string) env('APP_NAME', 'laravel')).'-cache-')"
            )),
            Some(Prefix::Env {
                name: "CACHE_PREFIX".to_owned(),
                default: Box::new(Prefix::Slug {
                    env: "APP_NAME".to_owned(),
                    default: "laravel".to_owned(),
                    separator: '-',
                    suffix: "-cache-".to_owned(),
                }),
            })
        );
        assert_eq!(
            prefix(&expr(
                "Str::slug(env('APP_NAME', 'laravel'), '_').'_cache_'"
            )),
            Some(Prefix::Slug {
                env: "APP_NAME".to_owned(),
                default: "laravel".to_owned(),
                separator: '_',
                suffix: "_cache_".to_owned(),
            })
        );
        assert_eq!(
            prefix(&expr("'shop:'")),
            Some(Prefix::Lit(Some("shop:".to_owned())))
        );
        assert_eq!(prefix(&expr("strtolower(env('APP_NAME'))")), None);
    }

    #[test]
    fn a_database_store_is_read_with_its_settings() {
        let store = store(&expr(
            "['driver' => 'database', 'connection' => env('DB_CACHE_CONNECTION'), 'table' => env('DB_CACHE_TABLE', 'cache')]",
        ));
        assert_eq!(
            store,
            StoreKind::Database {
                connection: Setting::Env {
                    name: "DB_CACHE_CONNECTION".to_owned(),
                    default: None
                },
                table: Setting::Env {
                    name: "DB_CACHE_TABLE".to_owned(),
                    default: Some("cache".to_owned())
                },
                prefix: None,
            }
        );
        assert_eq!(
            store_of("['driver' => 'redis', 'connection' => 'cache']"),
            StoreKind::Other("driver `redis`".to_owned())
        );
        assert!(matches!(
            store_of("['driver' => 'database', 'table' => config('x')]"),
            StoreKind::Other(_)
        ));
    }

    fn store_of(src: &str) -> StoreKind {
        store(&expr(src))
    }

    #[test]
    fn wildcards_match_like_str_is() {
        assert!(glob(
            "Illuminate\\Cache\\Events\\*",
            "Illuminate\\Cache\\Events\\CacheHit"
        ));
        assert!(glob("*", "Illuminate\\Cache\\Events\\KeyWritten"));
        assert!(glob("*Cache*Hit", "Illuminate\\Cache\\Events\\CacheHit"));
        assert!(!glob("orders.*", "Illuminate\\Cache\\Events\\CacheHit"));
        assert!(!glob(
            "Illuminate\\Cache\\Events\\Key*",
            "Illuminate\\Cache\\Events\\CacheHit"
        ));
    }
}
