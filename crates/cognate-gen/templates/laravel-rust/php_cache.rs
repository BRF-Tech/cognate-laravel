//! Laravel's cache, shared with the PHP app (generators v0.12): `Cache::rememberForever()`,
//! `remember()` and `forget()` read and write the store the PHP app's `config/cache.php` names, the
//! way Laravel's own store does, so both apps see the same entry, stale or fresh.
//!
//! - `database`: the PHP app's table (`Illuminate\Cache\DatabaseStore`, Laravel 13.45
//!   `src/Illuminate/Cache/DatabaseStore.php`): one row by `prefix.key`, the value `serialize()`d
//!   (base64 when it holds a NUL byte, on PostgreSQL and SQLite, :603-635), an integer
//!   `expiration` of `now + seconds` (:189-204; `forever()` is 315360000 seconds, :329-332). A
//!   read ignores and deletes an entry whose `expiration` isn't after now (:127-167, :464-478); a
//!   forget deletes the key and its `flexible()` marker (:447-455).
//! - `array`: in memory, for as long as PHP's application lives: one request (the built-in
//!   server and `artisan serve` boot a fresh application per request), or the whole process for
//!   a command (`Illuminate\Cache\ArrayStore`, :85-102, :112-120, :163-166, :204-213, :272-275).
//! - Any other store answers 501 (`crate::php::not_translated`), it never misses.
//!
//! laravel-rust 0.1.5's own cache isn't used: it stores JSON, prefixes keys with `{slug}_cache_`
//! and keeps `expiration` as a rounded timestamp (`laravel-rust-cache` 0.1.5
//! `src/cache/repository.rs:688-717`, `src/cache/database.rs:394-403`), so it can't read or
//! write PHP's entries. An entry that isn't a plain value (an object, a closure) answers 501.

#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use laravel::http::{Next, Request, Response, middleware};

use crate::php::float_export;

/// How long `put` keeps a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ttl {
    /// `forever()` (`rememberForever`, `sear`, `remember` with a `null` time to live).
    Forever,
    /// Seconds, from an integer time to live (`Repository::getSeconds`, :960-971): zero or less
    /// forgets the key instead (`Repository::put`, :368-397).
    Seconds(i64),
}

/// Where the store keeps its values, resolved from the PHP app's `config/cache.php` (see the end
/// of this file) as `CacheManager::store()` resolves it.
#[derive(Debug, Clone)]
enum Store {
    Database {
        connection: Option<String>,
        table: String,
        prefix: String,
    },
    Array,
}

/// The function a cached value is returned by: its name and return type as PHP's `TypeError`
/// says them, and whether its file declares `strict_types=1`.
#[derive(Debug, Clone, Copy)]
pub struct Returns {
    pub function: &'static str,
    pub ty: &'static str,
    pub strict: bool,
}

impl Returns {
    fn array(&self) -> bool {
        self.ty.trim_start_matches('?') == "array"
    }
}

/// A value a translated function keeps in the cache: how it is written and read back.
pub trait CacheValue: Sized {
    fn to_php(&self) -> PhpValue;
    /// The cached value as the function's return type; [`type_error`] when PHP's value isn't one.
    fn from_php(value: PhpValue, returns: Returns) -> laravel::Result<Self>;
}

impl CacheValue for serde_json::Value {
    fn to_php(&self) -> PhpValue {
        json_to_php(self)
    }

    fn from_php(value: PhpValue, _returns: Returns) -> laravel::Result<Self> {
        php_to_json(value)
    }
}

impl CacheValue for String {
    fn to_php(&self) -> PhpValue {
        PhpValue::Str(self.as_bytes().to_vec())
    }

    fn from_php(value: PhpValue, returns: Returns) -> laravel::Result<Self> {
        match value {
            PhpValue::Str(s) => String::from_utf8(s).map_err(|_| fail("a cached string that isn't UTF-8")),
            other => Err(type_error(&other, returns)),
        }
    }
}

impl CacheValue for i64 {
    fn to_php(&self) -> PhpValue {
        PhpValue::Int(*self)
    }

    fn from_php(value: PhpValue, returns: Returns) -> laravel::Result<Self> {
        match value {
            PhpValue::Int(i) => Ok(i),
            other => Err(type_error(&other, returns)),
        }
    }
}

impl CacheValue for f64 {
    fn to_php(&self) -> PhpValue {
        PhpValue::Float(*self)
    }

    fn from_php(value: PhpValue, returns: Returns) -> laravel::Result<Self> {
        match value {
            PhpValue::Float(f) => Ok(f),
            // PHP widens an integer to a `float` return type, strict or not.
            PhpValue::Int(i) => Ok(i as f64),
            other => Err(type_error(&other, returns)),
        }
    }
}

impl CacheValue for bool {
    fn to_php(&self) -> PhpValue {
        PhpValue::Bool(*self)
    }

    fn from_php(value: PhpValue, returns: Returns) -> laravel::Result<Self> {
        match value {
            PhpValue::Bool(b) => Ok(b),
            other => Err(type_error(&other, returns)),
        }
    }
}

impl<T: CacheValue> CacheValue for Option<T> {
    fn to_php(&self) -> PhpValue {
        match self {
            Some(v) => v.to_php(),
            None => PhpValue::Null,
        }
    }

    fn from_php(value: PhpValue, returns: Returns) -> laravel::Result<Self> {
        match value {
            PhpValue::Null => Ok(None),
            other => T::from_php(other, returns).map(Some),
        }
    }
}

/// What PHP's cache does and this code doesn't: a 501 that says `what`.
fn fail(what: &str) -> laravel::Error {
    crate::php::not_translated(format!("the PHP app's cache isn't followed here: {what}"))
}

/// A cached value of another type than the function returns. PHP throws its
/// `TypeError` for `null`, for an array where a scalar is declared, for anything where an array
/// is, and for every other pair in a file that declares `strict_types=1`. In any other file PHP
/// converts one scalar to another or throws, by rules this code doesn't follow: a 501.
fn type_error(got: &PhpValue, returns: Returns) -> laravel::Error {
    let converts = !returns.array() && !matches!(got, PhpValue::Null | PhpValue::Array(_));
    let got = match got {
        PhpValue::Null => "null",
        PhpValue::Bool(true) => "true",
        PhpValue::Bool(false) => "false",
        PhpValue::Int(_) => "int",
        PhpValue::Float(_) => "float",
        PhpValue::Str(_) => "string",
        PhpValue::Array(_) => "array",
    };
    let Returns { function, ty, strict } = returns;
    if converts && !strict {
        return fail(&format!(
            "a cached {got} that {function}() returns as {ty} without strict_types"
        ));
    }
    crate::errors::Exception::app(
        &["TypeError", "Error", "Throwable"],
        format!("{function}(): Return value must be of type {ty}, {got} returned"),
        Vec::new(),
    )
}

/// A JSON value as the PHP array or scalar it stands for: an object's keys as PHP keeps them
/// (`"5"` is the integer key 5), an integer past PHP's range as the float PHP's `json_decode()`
/// makes of it.
pub fn json_to_php(value: &serde_json::Value) -> PhpValue {
    match value {
        serde_json::Value::Null => PhpValue::Null,
        serde_json::Value::Bool(b) => PhpValue::Bool(*b),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(i) => PhpValue::Int(i),
            None => PhpValue::Float(n.as_f64().unwrap_or(f64::NAN)),
        },
        serde_json::Value::String(s) => PhpValue::Str(s.as_bytes().to_vec()),
        serde_json::Value::Array(items) => PhpValue::Array(
            items
                .iter()
                .enumerate()
                .map(|(i, v)| (PhpKey::Int(i as i64), json_to_php(v)))
                .collect(),
        ),
        serde_json::Value::Object(map) => PhpValue::Array(
            map.iter()
                .map(|(k, v)| (PhpKey::of_text(k.as_bytes()), json_to_php(v)))
                .collect(),
        ),
    }
}

/// A PHP value as JSON, the way translated code holds it: an array whose keys are `0..n` in order
/// is a list, any other an object (integer keys as their decimal text). A float JSON can't hold
/// (`INF`, `NAN`) or text that isn't UTF-8 answers 501.
pub fn php_to_json(value: PhpValue) -> laravel::Result<serde_json::Value> {
    Ok(match value {
        PhpValue::Null => serde_json::Value::Null,
        PhpValue::Bool(b) => serde_json::Value::Bool(b),
        PhpValue::Int(i) => serde_json::Value::from(i),
        PhpValue::Float(f) => serde_json::Number::from_f64(f)
            .map(serde_json::Value::Number)
            .ok_or_else(|| fail("a cached float JSON can't hold (INF or NAN)"))?,
        PhpValue::Str(s) => serde_json::Value::String(
            String::from_utf8(s).map_err(|_| fail("a cached string that isn't UTF-8"))?,
        ),
        PhpValue::Array(items) => {
            let list = items
                .iter()
                .enumerate()
                .all(|(i, (k, _))| *k == PhpKey::Int(i as i64));
            if list {
                serde_json::Value::Array(
                    items
                        .into_iter()
                        .map(|(_, v)| php_to_json(v))
                        .collect::<laravel::Result<_>>()?,
                )
            } else {
                let mut map = serde_json::Map::new();
                for (k, v) in items {
                    let name = match k {
                        PhpKey::Int(i) => i.to_string(),
                        PhpKey::Str(s) => String::from_utf8(s)
                            .map_err(|_| fail("a cached array key that isn't UTF-8"))?,
                    };
                    map.insert(name, php_to_json(v)?);
                }
                serde_json::Value::Object(map)
            }
        }
    })
}

/// `Cache::rememberForever($key, fn)` / `remember($key, $ttl, fn)` (`Repository::rememberForever`,
/// :647-661; `rememberWithWarmth`, :606-622): the cached value when the store has one that isn't
/// `null`, else `compute`'s, stored. `returns` decides what PHP does with a cached value of another type
/// ([`type_error`]).
pub async fn remember<T, F>(key: &str, ttl: Ttl, returns: Returns, compute: F) -> laravel::Result<T>
where
    T: CacheValue,
    F: AsyncFnOnce() -> laravel::Result<T>,
{
    crate::php::check_json_gap()?;
    let store = store()?;
    if let Some(value) = get(&store, key).await? {
        if returns.array() && !matches!(value, PhpValue::Array(_)) {
            return Err(type_error(&value, returns));
        }
        return T::from_php(value, returns);
    }
    let value = compute().await?;
    crate::php::check_json_gap()?;
    put(&store, key, &value.to_php(), ttl).await?;
    Ok(value)
}

/// `Cache::forget($key)` (`Repository::forget`, :777-790).
pub async fn forget(key: &str) -> laravel::Result<bool> {
    crate::php::check_json_gap()?;
    let store = store()?;
    forget_in(&store, key).await
}

/// `Repository::FLEXIBLE_CREATED_KEY_PREFIX` (Repository.php:56).
const FLEXIBLE_CREATED: &str = "illuminate:cache:flexible:created:";

/// `Carbon::now()->getTimestamp()` (`InteractsWithTime::currentTime`): the generated clock.
fn now_seconds() -> i64 {
    crate::clock::now().as_second()
}

/// `Carbon::now()->getPreciseTimestamp(3) / 1000` (`ArrayStore`).
fn now_precise() -> f64 {
    let at = crate::clock::now();
    let micros = at.as_microsecond();
    ((micros as f64) / 1000.0).round() / 1000.0
}

fn query(store_connection: &Option<String>, table: &str) -> laravel::db::Builder {
    let q = laravel::db::table(table.to_owned());
    match store_connection {
        Some(name) => q.connection(name.clone()),
        None => q,
    }
}

/// `DatabaseStore::serialize()` / `unserialize()` take base64 on PostgreSQL and SQLite only.
fn base64_driver(connection: &Option<String>) -> laravel::Result<bool> {
    let c = match connection {
        Some(name) => laravel::db::connection(name)?,
        None => laravel::db::default_connection()?,
    };
    Ok(matches!(
        c.driver(),
        laravel::db::Driver::Postgres | laravel::db::Driver::Sqlite
    ))
}

async fn get(store: &Store, key: &str) -> laravel::Result<Option<PhpValue>> {
    let value = match store {
        Store::Array => {
            let now = now_precise();
            with_array(|map| match map.get(key) {
                Some((_, at)) if *at != 0.0 && now >= *at => {
                    map.remove(key);
                    None
                }
                Some((v, _)) => Some(v.clone()),
                None => None,
            })
        }
        Store::Database {
            connection,
            table,
            prefix,
        } => {
            let full = format!("{prefix}{key}");
            let rows: Vec<(String, String, i64)> = query(connection, table)
                .select(["key", "value", "expiration"])
                .filter(laravel::db::col("key").is_in(vec![full.clone()]))
                .get()
                .await?;
            let now = now_seconds();
            let Some((row_key, text, expiration)) = rows.into_iter().find(|(k, _, _)| *k == full)
            else {
                return Ok(None);
            };
            if expiration <= now {
                let marker = format!(
                    "{prefix}{FLEXIBLE_CREATED}{}",
                    row_key.strip_prefix(prefix.as_str()).unwrap_or(&row_key)
                );
                query(connection, table)
                    .filter(laravel::db::col("key").is_in(vec![row_key, marker]))
                    .filter(laravel::db::col("expiration").le(now_seconds()))
                    .delete()
                    .await?;
                return Ok(None);
            }
            let bytes = if base64_driver(connection)? && !text.contains(':') && !text.contains(';') {
                base64_decode(&text).ok_or_else(|| fail("a cached value that is neither serialized nor base64"))?
            } else {
                text.into_bytes()
            };
            Some(php_unserialize(&bytes).map_err(|e| fail(&e))?)
        }
    };
    // `Repository::get`: a stored `null` is a miss.
    Ok(value.filter(|v| *v != PhpValue::Null))
}

async fn put(store: &Store, key: &str, value: &PhpValue, ttl: Ttl) -> laravel::Result<bool> {
    let seconds = match ttl {
        Ttl::Forever => None,
        Ttl::Seconds(s) if s <= 0 => return forget_in(store, key).await,
        Ttl::Seconds(s) => Some(s),
    };
    match store {
        Store::Array => {
            let at = match seconds {
                None => 0.0,
                Some(s) => now_precise() + s as f64,
            };
            let value = value.clone();
            with_array(|map| {
                map.insert(key.to_owned(), (value, at));
            });
            Ok(true)
        }
        Store::Database {
            connection,
            table,
            prefix,
        } => {
            let expiration = now_seconds() + seconds.unwrap_or(315_360_000);
            let bytes = php_serialize(value);
            let text = if base64_driver(connection)? && bytes.contains(&0) {
                base64_encode(&bytes)
            } else {
                String::from_utf8(bytes)
                    .map_err(|_| fail("a value whose serialized text isn't UTF-8 (the column is text)"))?
            };
            let row = laravel::db::Values::new()
                .set("key", format!("{prefix}{key}"))
                .set("value", text)
                .set("expiration", expiration);
            let n = query(connection, table)
                .upsert(vec![row], ["key"], ["key", "value", "expiration"])
                .await?;
            Ok(n > 0)
        }
    }
}

async fn forget_in(store: &Store, key: &str) -> laravel::Result<bool> {
    match store {
        Store::Array => Ok(with_array(|map| map.remove(key).is_some())),
        Store::Database {
            connection,
            table,
            prefix,
        } => {
            query(connection, table)
                .filter(laravel::db::col("key").is_in(vec![
                    format!("{prefix}{key}"),
                    format!("{prefix}{FLEXIBLE_CREATED}{key}"),
                ]))
                .delete()
                .await?;
            Ok(true)
        }
    }
}

type ArrayMap = HashMap<String, (PhpValue, f64)>;

tokio::task_local! {
    static REQUEST: Arc<Mutex<ArrayMap>>;
}

/// The `array` store outside a request: a command's (or a queue worker's) process.
static PROCESS: LazyLock<Mutex<ArrayMap>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn with_array<R>(f: impl FnOnce(&mut ArrayMap) -> R) -> R {
    let mut f = Some(f);
    if let Ok(r) = REQUEST.try_with(|m| {
        let mut map = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (f.take().expect("once"))(&mut map)
    }) {
        return r;
    }
    let mut map = PROCESS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    (f.take().expect("once"))(&mut map)
}

/// Gives each request its own `array` store, as PHP boots an application per request; appended
/// to the global middleware in `src/app.rs`.
#[middleware]
pub async fn scope(request: Request, next: Next) -> laravel::Result<Response> {
    Ok(REQUEST
        .scope(Arc::new(Mutex::new(HashMap::new())), next.run(request))
        .await)
}

/// laravel-rust 0.1.5 refuses to start when `CACHE_STORE` names a store it doesn't define
/// (`laravel-rust-core` 0.1.5 `src/config/cache.rs:24-25`, `from_env` :75-84): PHP's `array`
/// store is its `memory` store (one per application), which only its own code uses.
#[laravel::config::section]
fn cache(env: &laravel::config::Env) -> laravel::config::cache::Cache {
    let mut cache = laravel::config::cache::Cache::from_env(env);
    cache.add_store("array", laravel::config::cache::StoreConfig::Memory);
    cache
}

/// PHP's `env($name)` (`Illuminate\Support\Env::get`): unset is `None`; `true`, `false`, `empty`
/// and `null` (bare or in parentheses) become those values, quotes around the value are dropped.
#[derive(Debug, Clone, PartialEq)]
enum EnvValue {
    Text(String),
    Bool(bool),
    Null,
}

fn php_env(name: &str) -> Option<EnvValue> {
    let raw = std::env::var(name).ok()?;
    Some(match raw.to_ascii_lowercase().as_str() {
        "true" | "(true)" => EnvValue::Bool(true),
        "false" | "(false)" => EnvValue::Bool(false),
        "empty" | "(empty)" => EnvValue::Text(String::new()),
        "null" | "(null)" => EnvValue::Null,
        _ => {
            let b = raw.as_bytes();
            if b.len() >= 2 && (b[0] == b'"' || b[0] == b'\'') && b[b.len() - 1] == b[0] {
                EnvValue::Text(raw[1..raw.len() - 1].to_owned())
            } else {
                EnvValue::Text(raw)
            }
        }
    })
}

/// A config text setting: `env($name, $default)` (or the literal, `name` `None`): `None` for PHP's
/// `null`; a boolean answers 501 (PHP would use `"1"` / `""` as a name).
fn setting(name: Option<&str>, default: Option<&str>) -> laravel::Result<Option<String>> {
    let value = match name.and_then(php_env) {
        Some(v) => v,
        None => return Ok(default.map(str::to_owned)),
    };
    match value {
        EnvValue::Text(t) => Ok(Some(t)),
        EnvValue::Null => Ok(None),
        EnvValue::Bool(_) => Err(fail(&format!(
            "the cache setting `{}` is a boolean",
            name.unwrap_or_default()
        ))),
    }
}

/// `(string) env($name, $default)`.
fn setting_text(name: &str, default: &str) -> String {
    match php_env(name) {
        None => default.to_owned(),
        Some(EnvValue::Text(t)) => t,
        Some(EnvValue::Bool(true)) => "1".to_owned(),
        Some(EnvValue::Bool(false) | EnvValue::Null) => String::new(),
    }
}

/// `Str::slug($title, $separator)` (Laravel 13.45 `src/Illuminate/Support/Str.php:1665-1688`)
/// for printable ASCII text, which `Str::ascii()` keeps as it is (voku/portable-ascii's fast
/// path); other text answers 501 (its transliteration isn't followed).
fn slug(title: &str, separator: char) -> laravel::Result<String> {
    if !title.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return Err(fail(
            "Str::slug() of text that isn't printable ASCII (the cache prefix): its transliteration isn't followed",
        ));
    }
    let flip = if separator == '-' { '_' } else { '-' };
    let sep = separator.to_string();
    let mut s = String::new();
    let mut in_flip = false;
    for c in title.chars() {
        if c == flip {
            if !in_flip {
                s.push(separator);
            }
            in_flip = true;
        } else {
            in_flip = false;
            s.push(c);
        }
    }
    let s = s.replace('@', &format!("{sep}at{sep}"));
    let kept: String = s
        .to_lowercase()
        .chars()
        .filter(|c| *c == separator || c.is_ascii_alphanumeric() || is_space(*c))
        .collect();
    let mut out = String::new();
    let mut in_run = false;
    for c in kept.chars() {
        if c == separator || is_space(c) {
            if !in_run {
                out.push(separator);
            }
            in_run = true;
        } else {
            in_run = false;
            out.push(c);
        }
    }
    Ok(out.trim_matches(separator).to_owned())
}

/// PCRE's `\s` with `/u` on ASCII: space, `\t`, `\n`, `\v`, `\f`, `\r`.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{0b}' | '\u{0c}' | '\r')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_follow_laravel() {
        assert_eq!(slug("Laravel", '-').unwrap(), "laravel");
        assert_eq!(slug("My App_Name  2", '-').unwrap(), "my-app-name-2");
        assert_eq!(slug("a@b.c", '-').unwrap(), "a-at-bc");
        assert_eq!(slug("__x--y__", '-').unwrap(), "x-y");
        assert_eq!(slug("My App", '_').unwrap(), "my_app");
        assert!(slug("Grüße", '-').is_err());
    }

    #[test]
    fn json_keeps_php_keys() {
        let v: serde_json::Value = serde_json::json!({"5": "a", "x": [1, 2.5, null]});
        let php = json_to_php(&v);
        assert_eq!(
            String::from_utf8(php_serialize(&php)).unwrap(),
            "a:2:{i:5;s:1:\"a\";s:1:\"x\";a:3:{i:0;i:1;i:1;d:2.5;i:2;N;}}"
        );
        assert_eq!(php_to_json(php).unwrap(), v);
    }

    /// What PHP's cache does and this one can't is Cognate's 501.
    #[test]
    fn what_the_store_cant_hold_is_a_guard() {
        use crate::errors::guard_tests::assert_guard;
        assert_guard("a title past ASCII", &slug("Grüße", '-').unwrap_err());
        assert_guard("INF", &php_to_json(PhpValue::Float(f64::INFINITY)).unwrap_err());
        assert_guard("bytes", &php_to_json(PhpValue::Str(vec![0xff])).unwrap_err());
    }

    /// A cached value of another type than the function returns: PHP's `TypeError` where PHP
    /// throws it whatever the file declares (an array for a scalar), and no error where PHP
    /// widens (an integer for a `float`).
    #[test]
    fn a_cached_value_of_another_type() {
        for error in [
            String::from_php(PhpValue::Array(Vec::new()), returns("int", false)).unwrap_err(),
            i64::from_php(PhpValue::Array(Vec::new()), returns("int", false)).unwrap_err(),
            f64::from_php(PhpValue::Array(Vec::new()), returns("int", false)).unwrap_err(),
            bool::from_php(PhpValue::Array(Vec::new()), returns("int", false)).unwrap_err(),
            Option::<String>::from_php(PhpValue::Array(Vec::new()), returns("int", false)).unwrap_err(),
        ] {
            let thrown = crate::errors::Exception::caught(&error, &[]);
            assert_eq!(thrown.classes, ["TypeError", "Error", "Throwable"], "{thrown:?}");
            assert_eq!(error.status().as_u16(), 500);
        }
        for strict in [false, true] {
            let float = returns("float", strict);
            assert_eq!(f64::from_php(PhpValue::Int(3), float).unwrap(), 3.0);
            assert_eq!(Option::<f64>::from_php(PhpValue::Int(3), float).unwrap(), Some(3.0));
        }
    }

    fn returns(ty: &'static str, strict: bool) -> Returns {
        Returns {
            function: "App\\Models\\Ferry::fareCount",
            ty,
            strict,
        }
    }

    /// A cached scalar of another type: PHP's `TypeError` in a file with `strict_types`, with the
    /// message PHP 8.4 gives; in any other, PHP converts it or throws, and this code answers 501.
    #[test]
    fn a_cached_scalar_of_another_type_by_strict_types() {
        type Read = fn(PhpValue, Returns) -> Option<laravel::Error>;
        let text = || PhpValue::Str(b"5".to_vec());
        let pairs: [(&'static str, Read, PhpValue, &str); 6] = [
            ("int", |v, r| i64::from_php(v, r).err(), text(), "string"),
            ("float", |v, r| f64::from_php(v, r).err(), text(), "string"),
            ("bool", |v, r| bool::from_php(v, r).err(), text(), "string"),
            ("string", |v, r| String::from_php(v, r).err(), PhpValue::Int(5), "int"),
            ("int", |v, r| i64::from_php(v, r).err(), PhpValue::Float(5.0), "float"),
            ("?int", |v, r| Option::<i64>::from_php(v, r).err(), PhpValue::Bool(true), "true"),
        ];
        for (ty, read, value, got) in pairs {
            let weak = read(value.clone(), returns(ty, false)).expect(ty);
            crate::errors::guard_tests::assert_guard(ty, &weak);
            let strict = read(value, returns(ty, true)).expect(ty);
            let thrown = crate::errors::Exception::caught(&strict, &[]);
            assert_eq!(thrown.classes, ["TypeError", "Error", "Throwable"], "{got} as {ty}");
            assert_eq!(
                thrown.message,
                format!("App\\Models\\Ferry::fareCount(): Return value must be of type {ty}, {got} returned")
            );
        }
        for strict in [false, true] {
            for (error, message) in [
                (type_error(&text(), returns("?array", strict)), "?array, string returned"),
                (String::from_php(PhpValue::Null, returns("string", strict)).unwrap_err(), "string, null returned"),
            ] {
                let thrown = crate::errors::Exception::caught(&error, &[]);
                assert!(thrown.is("TypeError"), "{message}: {thrown:?}");
                assert!(thrown.message.ends_with(message), "{thrown:?}");
            }
        }
    }
}
