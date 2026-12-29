
//! The app's `redis` queue connections, over the Redis servers `config/database.php` names, in keys of
//! this app's own. laravel-rust keeps a job under the names PHP uses (`queues:<queue>`), in another
//! format, so the names must differ: each queue's starts with `COGNATE_QUEUE_PREFIX`, else with
//! `cognate_`, PHP's Redis prefix in plain characters, and a hash of that prefix (`namespace`), which
//! keeps apart the apps that PHP's prefix does. PHP's keys are never read or written.

use std::collections::BTreeMap;

use laravel::config::queue::{ConnectionConfig, RedisQueue};
use laravel::config::{Config, redis};

/// Where a setting comes from: a literal, or a variable and its default.
pub enum Setting {
    Text(&'static str),
    Env(&'static str, &'static str),
}

/// A `redis` connection of `config/queue.php`.
pub struct Queue {
    name: &'static str,
    unread: Option<&'static str>,
    connection: Setting,
    queue: Setting,
    block_for: Setting,
}

/// A connection of `config/database.php`'s `redis` section: `url`, `scheme`, `host`, `port`,
/// `username`, `password`, `database`.
pub struct Connection {
    name: &'static str,
    unread: Option<&'static str>,
    settings: [Setting; 7],
}

/// PHP's prefix to every key: the first of `vars` that is set, else Laravel's own default,
/// `Str::slug()` of the app's name (a variable, its default and the separator) and `text`, else `text`.
struct Prefix {
    vars: &'static [&'static str],
    app: Option<[&'static str; 3]>,
    text: &'static str,
}

/// What became of each queue connection.
struct Routes(BTreeMap<&'static str, Route>);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Route {
    /// It is in laravel-rust's configuration, with this prefix to its queues.
    Open(String),
    /// PHP has no Redis connection of this name.
    Undefined(String),
    /// Why this app can't use it.
    Refused(String),
}

/// Puts the connections into laravel-rust's configuration. `env` reads a variable.
pub fn configure(config: &mut Config, env: impl Fn(&str) -> Option<String>) {
    let dotenv = std::fs::read_to_string(".env").unwrap_or_default();
    let php = |name: &str| {
        let set = || std::env::var_os(name).is_some() || assigns(&dotenv, name);
        php_text(env(name), set)
    };
    let of = |setting: &Setting| match setting {
        Setting::Text(text) => (*text).to_owned(),
        Setting::Env(name, default) => php(name).unwrap_or_else(|| (*default).to_owned()),
    };
    let namespace = match env("COGNATE_QUEUE_PREFIX") {
        Some(own) => own_namespace(own),
        None => Ok(php_namespace(php)),
    };
    let mut routes = BTreeMap::new();
    for queue in QUEUES {
        let namespace = match &namespace {
            Ok(namespace) => namespace,
            Err(why) => {
                routes.insert(queue.name, Route::Refused(why.clone()));
                continue;
            }
        };
        let name = Some(of(&queue.connection))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "default".to_owned());
        let block_for = of(&queue.block_for);
        let found = match CONNECTIONS {
            Ok(all) => all.iter().find(|c| c.name == name),
            Err(why) => {
                routes.insert(queue.name, Route::Refused((*why).to_owned()));
                continue;
            }
        };
        let route = match (queue.unread, found) {
            (Some(why), _) => Route::Refused(why.to_owned()),
            (None, None) => Route::Undefined(name),
            (None, Some(Connection { unread: Some(why), .. })) => Route::Refused((*why).to_owned()),
            // PHP puts a scheme that is set before the host, a blank one too.
            (None, Some(Connection { settings: [_, Setting::Env(name, _), ..], .. }))
                if php(name).is_some_and(|scheme| scheme.is_empty()) =>
            {
                Route::Refused("its scheme is blank".to_owned())
            }
            (None, Some(connection)) => match address(connection.settings.each_ref().map(of)) {
                Err(why) => Route::Refused(why),
                Ok((url, database)) => {
                    let own = format!("cognate_queue_{}", connection.name);
                    config.redis.add_connection(
                        own.as_str(),
                        redis::ConnectionConfig::new(url).database(database),
                    );
                    let mut jobs = RedisQueue::new()
                        .connection(own)
                        .queue(full_name(namespace, &of(&queue.queue)));
                    if let Ok(seconds @ 1..) = block_for.parse::<u32>() {
                        jobs = jobs.block_for(std::time::Duration::from_secs(seconds.into()));
                    }
                    config
                        .queue
                        .add_connection(queue.name, ConnectionConfig::Redis(jobs));
                    Route::Open(namespace.clone())
                }
            },
        };
        routes.insert(queue.name, route);
    }
    config.set(Routes(routes));
}

/// PHP's `env($name)` as text, from what laravel-rust reads: it has no value for a variable that is
/// blank or `null`, where PHP's default isn't taken either (`set`).
fn php_text(given: Option<String>, set: impl Fn() -> bool) -> Option<String> {
    match given {
        Some(text) => Some(match text.to_ascii_lowercase().as_str() {
            "true" | "(true)" => "1".to_owned(),
            "false" | "(false)" => String::new(),
            _ => text,
        }),
        None => set().then(String::new),
    }
}

/// Whether a `.env` file names the variable. laravel-rust puts the file's variables into the process
/// only when the app runs, after this.
fn assigns(dotenv: &str, name: &str) -> bool {
    dotenv.lines().any(|line| {
        let line = line.trim_start();
        let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
        line.strip_prefix(name)
            .is_some_and(|rest| rest.trim_start().starts_with('='))
    })
}

/// The queue's name in this app. After one `COGNATE_QUEUE_PREFIX` the other target's names start with `go:`,
/// so a queue PHP names like that has `rust:` before it, and so has one that starts with `rust:` itself.
fn full_name(namespace: &str, queue: &str) -> String {
    if queue.starts_with("go:") || queue.starts_with("rust:") {
        format!("{namespace}rust:{queue}")
    } else {
        format!("{namespace}{queue}")
    }
}

/// `COGNATE_QUEUE_PREFIX`, as it is. A worker's `--queue` list and Redis Cluster's `{..}` give some
/// characters a meaning; another prefix in their place could be another app's.
pub fn own_namespace(prefix: String) -> Result<String, String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':');
    if prefix.chars().all(plain) {
        Ok(prefix)
    } else {
        Err("COGNATE_QUEUE_PREFIX has a character that isn't an ASCII letter, a digit or one of `-_.:`".to_owned())
    }
}

/// What a queue's name starts with, from PHP's own prefix. `php`: PHP's `env()`.
pub fn php_namespace(php: impl Fn(&str) -> Option<String>) -> String {
    if let Some(prefix) = PREFIX.vars.iter().find_map(|name| php(name)) {
        return namespace(&prefix, &prefix);
    }
    match PREFIX.app {
        None => namespace(PREFIX.text, PREFIX.text),
        // Laravel's `Str::slug()` isn't followed: no two names it keeps apart may become one here.
        Some([name, default, separator]) => {
            let name = php(name).unwrap_or_else(|| default.to_owned());
            let text = PREFIX.text;
            namespace(&format!("{name}{text}"), &format!("{name}\0{separator}{text}"))
        }
    }
}

/// `cognate_<shown>_<hash of prefix>:`. The hash keeps apart the prefixes that `shown` doesn't. The name
/// up to the first `:` is this app's and what follows is the queue's, as `queues:` divides PHP's keys.
pub fn namespace(shown: &str, prefix: &str) -> String {
    use sha2::Digest as _;
    let shown: String = shown
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' => c,
            _ => '_',
        })
        .collect();
    let hash = hex::encode(sha2::Sha256::digest(prefix.as_bytes()));
    format!("cognate_{}_{}:", shown.trim_end_matches(['-', '_']), &hash[..12])
}

/// The server's URL and database from PHP's settings (`ConfigurationUrlParser`,
/// `PhpRedisConnector`): what the URL names wins. The error never holds a value.
pub fn address(settings: [String; 7]) -> Result<(String, u32), String> {
    let [url, mut scheme, mut host, mut port, mut user, mut password, mut database] = settings;
    if !url.is_empty() {
        let bad = |what: &str| Err(format!("its URL {what}"));
        let Some((kind, rest)) = url.split_once("://") else {
            return bad("has no scheme");
        };
        scheme = match kind.to_ascii_lowercase().as_str() {
            "redis" | "tcp" => "tcp".to_owned(),
            "rediss" | "tls" => "tls".to_owned(),
            _ => return bad("has a scheme that isn't read"),
        };
        if rest.contains(['?', '#']) {
            return bad("has options, which aren't read");
        }
        let (server, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (login, server) = server
            .rsplit_once('@')
            .map_or((None, server), |(login, server)| (Some(login), server));
        if let Some(login) = login {
            let (name, secret) = login
                .split_once(':')
                .map_or((login, None), |(name, secret)| (name, Some(secret)));
            user = decoded(name)?;
            if let Some(secret) = secret {
                password = decoded(secret)?;
            }
        }
        let (name, number) = server
            .rsplit_once(':')
            .map_or((server, None), |(name, number)| (name, Some(number)));
        host = decoded(name)?;
        if let Some(number) = number {
            number.clone_into(&mut port);
        }
        if !path.is_empty() {
            database = decoded(path)?;
        }
    }
    for (prefix, kind) in [("tcp://", "tcp"), ("tls://", "tls")] {
        if let Some(name) = host.strip_prefix(prefix) {
            kind.clone_into(&mut scheme);
            host = name.to_owned();
        }
    }
    let tls = match scheme.as_str() {
        "" | "tcp" => "",
        "tls" => "s",
        _ => return Err("its scheme isn't read".to_owned()),
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err("its host isn't a name or an IPv4 address".to_owned());
    }
    // PHP's client takes no blank port.
    let port: u16 = port
        .parse()
        .map_err(|_| "its port isn't a number".to_owned())?;
    let database: u32 = if database.is_empty() {
        0
    } else {
        database
            .parse()
            .map_err(|_| "its database isn't a number".to_owned())?
    };
    // PHP sends a user only with a password.
    let login = if password.is_empty() {
        String::new()
    } else {
        format!("{}:{}@", encoded(&user), encoded(&password))
    };
    Ok((format!("redis{tls}://{login}{host}:{port}"), database))
}

/// PHP's `rawurldecode()`.
fn decoded(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| {
            bytes
                .get(at)
                .and_then(|b| char::from(*b).to_digit(16))
                .and_then(|d| u8::try_from(d).ok())
        };
        if bytes[i] == b'%'
            && let (Some(high), Some(low)) = (hex(i + 1), hex(i + 2))
        {
            out.push(high * 16 + low);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "its URL isn't UTF-8 text".to_owned())
}

fn encoded(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn route(queue: &str) -> Route {
    laravel::config()
        .get::<Routes>()
        .and_then(|routes| routes.0.get(queue).cloned())
        .unwrap_or_else(|| Route::Refused("it isn't configured".to_owned()))
}

/// Whether this app can send a job there, from its settings alone: a server that is down is PHP's
/// exception where the job is sent, and so is a Redis connection PHP hasn't got.
pub fn sendable(queue: &str) -> laravel::Result<()> {
    match route(queue) {
        Route::Open(_) | Route::Undefined(_) => Ok(()),
        Route::Refused(why) => Err(crate::php::not_translated(format!(
            "a job on the queue connection `{queue}`: the Redis connection it uses can't be translated: {why}"
        ))),
    }
}

/// What the log says of the queues' names, which a worker of another queue than the connection's own is
/// given.
pub fn names(connection: &str) -> String {
    match route(connection) {
        Route::Open(namespace) => format!(
            " Its queues' names start with `{namespace}`, as in `--queue={namespace}high,{namespace}low`."
        ),
        _ => String::new(),
    }
}

/// The queue of this app that `queue` is (`None`: the connection's own).
pub fn queue_name(connection: &str, queue: Option<String>) -> laravel::Result<Option<String>> {
    match route(connection) {
        Route::Open(namespace) => Ok(queue.map(|queue| full_name(&namespace, &queue))),
        Route::Undefined(name) => Err(crate::errors::Exception {
            classes: &["InvalidArgumentException", "LogicException", "Exception", "Throwable"],
            message: format!("Redis connection [{name}] not configured."),
            status: None,
            props: Vec::new(),
            errors: serde_json::Value::Null,
        }
        .raise()),
        Route::Refused(_) => sendable(connection).map(|()| None),
    }
}

#[cfg(test)]
mod tests {
    use super::{address, assigns, full_name, namespace, own_namespace, php_text};

    fn settings(of: [&str; 7]) -> [String; 7] {
        of.map(str::to_owned)
    }

    #[test]
    fn the_server_is_the_one_php_connects_to() {
        for (given, url, database) in [
            (["", "", "127.0.0.1", "6379", "", "", "0"], "redis://127.0.0.1:6379", 0),
            (["", "", "tls://cache", "6379", "app", "a b/@", "3"], "rediss://app:a%20b%2F%40@cache:6379", 3),
            // The URL's parts win; what it leaves out stays.
            (["redis://:p%40ss@one:7000/2", "", "two", "1", "app", "x", "5"], "redis://:p%40ss@one:7000", 2),
            (["rediss://one", "", "two", "7001", "app", "x", "5"], "rediss://app:x@one:7001", 5),
            // A user without a password isn't sent.
            (["", "", "one", "6379", "app", "", ""], "redis://one:6379", 0),
        ] {
            assert_eq!(address(settings(given)), Ok((url.to_owned(), database)), "{given:?}");
        }
        for given in [
            ["", "", "/run/redis.sock", "0", "", "secret", "0"],
            ["", "", "unix:///run/redis.sock", "", "", "secret", "0"],
            ["redis://:secret@one?timeout=1", "", "", "6379", "", "", ""],
            ["", "", "one", "6379", "", "secret", "jobs"],
            ["", "", "one", "", "", "secret", "0"],
        ] {
            let why = address(settings(given)).unwrap_err();
            assert!(!why.contains("secret"), "{why}");
        }
    }

    #[test]
    fn a_queues_name_is_this_apps_own() {
        for (prefix, name) in [
            ("shop/a_", "cognate_shop_a_0674ac9660c8:"),
            ("shop_a_", "cognate_shop_a_e4b82886e123:"),
            ("a_", "cognate_a_571fb0e30b4d:"),
            ("a_b_", "cognate_a_b_0d95fb310c00:"),
            ("ma\u{11f}aza_", "cognate_ma_aza_444eadf3542a:"),
            ("magaza_", "cognate_magaza_f4fc17ad8c14:"),
            ("", "cognate__e3b0c44298fc:"),
        ] {
            assert_eq!(namespace(prefix, prefix), name, "{prefix}");
        }
        assert_eq!(own_namespace("shop:".to_owned()), Ok("shop:".to_owned()));
        for bad in ["shop/", "{shop}", "a,b", "ma\u{11f}aza_"] {
            assert!(own_namespace(bad.to_owned()).unwrap_err().starts_with("COGNATE_QUEUE_PREFIX"), "{bad}");
        }
    }

    /// With one `COGNATE_QUEUE_PREFIX` in both apps, the other one's `default` is `shop_go:default`.
    #[test]
    fn a_queue_of_another_target_isnt_named() {
        for (queue, name) in [
            ("default", "shop_default"),
            ("golf", "shop_golf"),
            ("go:default", "shop_rust:go:default"),
            ("rust:go:default", "shop_rust:rust:go:default"),
        ] {
            assert_eq!(full_name("shop_", queue), name);
        }
    }

    #[test]
    fn a_blank_variable_is_set() {
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(php_text(some("shop_"), || true), some("shop_"));
        assert_eq!(php_text(some("(false)"), || true), some(""));
        assert_eq!(php_text(None, || true), some(""));
        assert_eq!(php_text(None, || false), None);
        let dotenv = "# REDIS_URL=\nMY_REDIS_HOST=one\nexport REDIS_PREFIX =\nREDIS_PORT=1\n";
        for (name, set) in [("REDIS_PREFIX", true), ("REDIS_PORT", true), ("REDIS_URL", false), ("REDIS_HOST", false)] {
            assert_eq!(assigns(dotenv, name), set, "{name}");
        }
    }
}
