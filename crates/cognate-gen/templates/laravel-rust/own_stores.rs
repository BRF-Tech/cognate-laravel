//! Where this app keeps its own sessions and its own cache: never in PHP's tables, whatever PHP's
//! `.env` says. Laravel Rust's `database` drivers use PHP's names (`sessions`, `cache`,
//! `cache_locks`) for rows of another format: they hold times as timestamps where PHP has integers,
//! so an insert fails or PHP can't read the row, and a clean-up may take PHP's rows for expired ones.
//! With the driver `database` this app uses `cognate_sessions`, `cognate_cache` and
//! `cognate_cache_locks`, on the default connection of the configuration. `SESSION_TABLE`,
//! `SESSION_CONNECTION` and the `DB_CACHE_*` settings are PHP's own, and aren't read here.
//!
//! A value this app has no driver for (PHP's `memcached`, `dynamodb`, `file` for the cache) doesn't stop the
//! start: the sessions go to an encrypted cookie, and the cache to this app's own table. So does `redis`
//! without a `REDIS_URL`: laravel-rust doesn't read PHP's `REDIS_HOST`, and would use another server. The
//! translated code's `Cache::` isn't part of this: it uses PHP's store as PHP does.
//!
//! The session's cookie has a name of its own too: a browser sends every app of a host all of its cookies,
//! and the last answer replaces the one of a name. With the driver `file` the sessions are in
//! `storage/framework/cognate_sessions`, as each app deletes what it takes for expired in its directory.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use laravel::config::Config;
use laravel::config::cache::StoreConfig;
use laravel::config::queue::{ConnectionConfig, FailedJobs};
use laravel::config::session::Driver;
use laravel::db::Transaction;

const SESSION_TABLE: &str = "cognate_sessions";
const SESSION_COOKIE: &str = "app_rust_session";
/// Under the base path, beside the `sessions` PHP and laravel-rust have.
const SESSION_FILES: &str = "storage/framework/cognate_sessions";
const CACHE_TABLE: &str = "cognate_cache";
const CACHE_LOCK_TABLE: &str = "cognate_cache_locks";

/// What [`ready`] tells when the app starts to serve or to work.
static NOTES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Points laravel-rust's own stores away from PHP's, after the queue's settings. `redis`: `REDIS_URL`
/// names a server.
pub fn configure(config: &mut Config, redis: bool) {
    let redis = REDIS && redis;
    let central = config.database.default.clone();
    let mut notes = Vec::new();

    let session = &mut config.session;
    SESSION_TABLE.clone_into(&mut session.table);
    session.files = SESSION_FILES.into();
    let kept = match &session.driver {
        Driver::Cookie | Driver::Memory => true,
        Driver::Database => {
            session.connection = Some(central.clone());
            SESSIONS
        }
        Driver::File => SESSIONS,
        Driver::Redis => {
            // `SESSION_CONNECTION` may name one of PHP's, and laravel-rust has these two.
            session
                .connection
                .take_if(|name| !matches!(name.as_str(), "default" | "cache"));
            SESSIONS && redis
        }
        Driver::Custom(_) => false,
    };
    if !kept {
        if SESSIONS {
            let name = match &session.driver {
                Driver::Custom(name) => name.as_str(),
                _ => "redis",
            };
            notes.push(format!(
                "cognate: SESSION_DRIVER={name} has no driver in this app, so it keeps its own sessions in an encrypted cookie. `database`, `file` and `cookie` have one{}.",
                redis_too()
            ));
        }
        // Where the sessions are PHP's (src/php_session.rs), laravel-rust's own lasts one request.
        session.driver = Driver::Cookie;
    }

    let cache = &mut config.cache;
    if let Some(StoreConfig::Database(store)) = cache.stores.get_mut("database") {
        CACHE_TABLE.clone_into(&mut store.table);
        CACHE_LOCK_TABLE.clone_into(&mut store.lock_table);
        store.connection = Some(central);
        store.lock_connection = None;
    }
    let other = match cache.default.as_str() {
        "memory" | "discard" => None,
        "array" => Some("memory"),
        "null" => Some("discard"),
        "database" | "failover" if JOBS => None,
        "redis" if redis => None,
        name if JOBS => {
            notes.push(format!(
                "cognate: CACHE_STORE={name} has no store in this app, so its queue keeps its locks and signals in `{CACHE_TABLE}`. `database` has one{}. PHP's cache isn't changed.",
                redis_too()
            ));
            Some("database")
        }
        // Nothing here uses laravel-rust's cache.
        _ => Some("memory"),
    };
    if let Some(other) = other {
        other.clone_into(&mut cache.default);
    }

    // Only the connections with names of this app's own stay (src/queue_tables.rs, src/queue_redis.rs).
    // On another, `queue:work` would take PHP's jobs, and `queue:clear` and `queue:flush` delete them.
    let queue = &mut config.queue;
    queue.connections.retain(|_, connection| match connection {
        ConnectionConfig::Sync | ConnectionConfig::Discard => true,
        ConnectionConfig::Database(_) => JOBS,
        ConnectionConfig::Redis(_) => JOBS && REDIS,
        // The generated code's own, for a job in the caller's transaction (src/queueing.rs).
        ConnectionConfig::Custom(_) => JOBS,
        _ => false,
    });
    if !JOBS {
        queue.failed = FailedJobs::Discard;
        "cognate_job_batches".clone_into(&mut queue.batches.table);
        "cognate_job_batch_jobs".clone_into(&mut queue.batches.jobs_table);
    }
    // laravel-rust refuses a default it doesn't know, such as PHP's `beanstalkd`. The generated code names
    // the connection of each job itself.
    if !queue.connections.contains_key(&queue.default) {
        "sync".clone_into(&mut queue.default);
    }

    NOTES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .extend(notes);
}

/// The name of this app's session cookie: `COGNATE_SESSION_COOKIE` as it is, or `SESSION_COOKIE` where it
/// isn't PHP's name, which PHP's `.env` may set. PHP makes its own name of `APP_NAME`, and that may be this
/// app's too.
///
/// `now`: the name PHP's cookie has now, where it is known ([`ask_php`]). It counts before the one php-facts read.
pub fn session_cookie(env: impl Fn(&str) -> Option<String>, now: Option<&str>) -> String {
    let named = |name| env(name).filter(|value| !value.is_empty());
    if let Some(name) = named("COGNATE_SESSION_COOKIE") {
        return name;
    }
    let app_name = named("APP_NAME").map(|name| name + "session");
    let set = named("SESSION_COOKIE");
    let choose = |now: Option<&str>| {
        let set = set
            .as_deref()
            .filter(|name| Some(*name) != PHP_SESSION_COOKIE && Some(*name) != now);
        if let Some(name) = set {
            return name.to_owned();
        }
        let mut own = SESSION_COOKIE.to_owned();
        while [PHP_SESSION_COOKIE, app_name.as_deref(), now]
            .into_iter()
            .flatten()
            .any(|php| alike(php, &own))
        {
            own.push_str("_cognate");
        }
        own
    };
    let name = choose(None);
    let other = choose(now);
    if name == other {
        return name;
    }
    NOTES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(format!(
            "cognate: PHP's session cookie is `{}` now, which is like this app's `{name}`, so this app's is `{other}`. php-facts read another name: run it again and generate again.",
            now.unwrap_or_default()
        ));
    other
}

static PHP_NOW: OnceLock<String> = OnceLock::new();

/// The name of PHP's session cookie, as `ask` got it from PHP when this app started to serve.
pub fn ask_php(ask: impl FnOnce(&laravel::config::Env) -> Option<String>) {
    if crate::php_tables::command() == "serve"
        && let Some(name) = ask(&laravel::config::Env::from_process())
    {
        let _ = PHP_NOW.set(name);
    }
}

pub(crate) fn php_now() -> Option<&'static str> {
    PHP_NOW.get().map(String::as_str)
}

/// Laravel's versions write `App Rust` in several ways: `app_rust_session`, `app-rust-session`.
fn alike(a: &str, b: &str) -> bool {
    let letters = |name: &str| {
        name.chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase()
    };
    letters(a) == letters(b)
}

/// `LOG_CHANNEL` for laravel-rust, where PHP's `.env` names a channel it doesn't have: a new Laravel
/// application's is `stack`, which stops the start.
pub fn log_channel() -> Option<(&'static str, String)> {
    let named: String = laravel::config::Env::from_process().get("LOG_CHANNEL")?;
    let channels = known_channels(&named)?;
    NOTES.lock().unwrap_or_else(PoisonError::into_inner).push(format!(
        "cognate: LOG_CHANNEL={named} names a channel this app doesn't have, so it logs to {channels}. It has `stderr`, `stdout` and `daily`."
    ));
    Some(("LOG_CHANNEL", channels))
}

/// The channels of `named` laravel-rust has, or `stderr`. `None`: it has all of them.
pub(crate) fn known_channels(named: &str) -> Option<String> {
    let all: Vec<&str> = named
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    let known: Vec<&str> = all
        .iter()
        .copied()
        .filter(|name| {
            ["stderr", "stdout", "daily", "laravel-cloud-socket"]
                .iter()
                .any(|channel| channel.eq_ignore_ascii_case(name))
        })
        .collect();
    if known.len() == all.len() && !all.is_empty() {
        return None;
    }
    Some(if known.is_empty() {
        "stderr".to_owned()
    } else {
        known.join(",")
    })
}

fn redis_too() -> &'static str {
    if REDIS {
        ", and `redis` with REDIS_URL set"
    } else {
        ""
    }
}

/// Whether the program itself runs, and not a test of it.
static STARTED: AtomicBool = AtomicBool::new(false);

/// `main` says so. `APP_ENV=testing` doesn't: a server may have it too.
pub fn started() {
    STARTED.store(true, Ordering::Relaxed);
}

pub(crate) fn runs() -> bool {
    STARTED.load(Ordering::Relaxed)
}

/// Stops the start where a table of this app's own that it would use isn't there, and a `cache:clear`
/// that would take PHP's keys.
pub async fn ready() -> laravel::Result<()> {
    let config = laravel::config();
    let command = crate::php_tables::command();
    let command = command.as_str();
    if command == "cache:clear" {
        let named: Vec<String> = std::env::args()
            .skip(1)
            .filter(|arg| !arg.starts_with('-') && arg != "cache:clear")
            .collect();
        if named.is_empty() {
            return clears(&config.cache.default);
        }
        return named.iter().try_for_each(|name| clears(name));
    }
    // A test makes the tables it needs.
    if !runs() {
        return Ok(());
    }
    let signals = matches!(
        command,
        "queue:work" | "queue:restart" | "queue:pause" | "queue:continue"
    );
    if command != "serve" && !signals {
        return Ok(());
    }
    for note in NOTES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain(..)
    {
        eprintln!("{note}");
    }
    let (what, table) =
        if signals && matches!(config.cache.default.as_str(), "database" | "failover") {
            ("the queue's locks and signals (CACHE_STORE)", CACHE_TABLE)
        } else if !signals && SESSIONS && matches!(config.session.driver, Driver::Database) {
            ("its sessions (SESSION_DRIVER)", SESSION_TABLE)
        } else {
            return Ok(());
        };
    if laravel::db::default_connection()?
        .schema()
        .has_table(table)
        .await?
    {
        return Ok(());
    }
    Err(laravel::Error::msg(format!(
        "this app keeps {what} in a table of its own, `{table}`, which isn't there. `{} migrate --force` makes it, and leaves PHP's tables as they are",
        crate::php_tables::program()
    )))
}

/// laravel-rust empties a Redis store with `FLUSHDB`, which has no idea whose keys those are.
fn clears(name: &str) -> laravel::Result<()> {
    let config = laravel::config();
    let stores = &config.cache.stores;
    let redis = |name: &str| matches!(stores.get(name), Some(StoreConfig::Redis(_)));
    let empties = redis(name)
        || matches!(stores.get(name), Some(StoreConfig::Failover(all)) if all.stores.iter().any(|name| redis(name)));
    if !empties {
        return Ok(());
    }
    Err(laravel::Error::msg(format!(
        "cache:clear would empty the whole Redis database of the cache store `{name}`, PHP's keys and the queues in it too, so it doesn't run. This app's own cache keys start with `{}`: delete those",
        config.cache.prefix
    )))
}

/// The migration of the cache's two tables.
pub async fn create_cache(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create(CACHE_TABLE, |table| {
            table.string("key").primary();
            table.medium_text("value");
            table.timestamp("expiration").index();
        })
        .await?;
    tx.schema()
        .create(CACHE_LOCK_TABLE, |table| {
            table.string("key").primary();
            table.string("owner");
            table.timestamp("expiration").index();
        })
        .await
}

/// The migration of the sessions' table.
pub async fn create_sessions(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create(SESSION_TABLE, |table| {
            table.string("id").primary();
            if TEXT_USERS {
                table.string("user_id").nullable().index();
            } else {
                table.foreign_id("user_id").nullable().index();
            }
            table.string("ip_address").length(45).nullable();
            table.text("user_agent").nullable();
            table.long_text("payload");
            table.timestamp("last_activity").index();
        })
        .await
}
