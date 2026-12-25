//! The Redis connections the app's queues use: `config/queue.php`'s `redis` connections and
//! `config/database.php`'s `redis` section. The values are read from the environment at run time by
//! both targets (`templates/laravel-rust/queue_redis.rs`, `templates/laravel-go/php/queue_redis.go`);
//! here only where each comes from.

use crate::cache_store::Prefix;
use crate::facts::Facts;
use crate::ir::ConfigText;
use crate::php::{ArrayItem, Expr, Stmt};

/// A `redis` connection of `config/queue.php`.
#[derive(Debug, Clone, PartialEq)]
pub struct RedisQueue {
    pub name: String,
    /// Why it can't be used; a dispatch to it answers 501 with it.
    pub unread: Option<String>,
    /// The Redis connection's name.
    pub connection: ConfigText,
    pub queue: ConfigText,
    /// Seconds a worker waits for a job.
    pub block_for: Option<ConfigText>,
}

/// A connection of `config/database.php`'s `redis` section.
#[derive(Debug, Clone, PartialEq)]
pub struct RedisConnection {
    pub name: String,
    pub unread: Option<String>,
    /// `KEYS`, in that order; a missing one is empty text.
    pub settings: Vec<ConfigText>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RedisQueues {
    pub queues: Vec<RedisQueue>,
    /// Or why the section isn't read.
    pub connections: Result<Vec<RedisConnection>, String>,
    pub prefix: RedisPrefix,
}

/// `redis.options.prefix`, PHP's prefix to every key: the first of `vars` that is set, else
/// Laravel's own default, which it makes of the app's name, else `text`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RedisPrefix {
    pub vars: Vec<String>,
    /// `Str::slug(env($name, $default), $separator)`, before `text`.
    pub app: Option<[String; 3]>,
    pub text: String,
}

impl RedisPrefix {
    fn read(e: &Expr) -> Option<Self> {
        let mut out = Self::default();
        let mut from = crate::cache_store::prefix(e)?;
        loop {
            match from {
                Prefix::Env { name, default } => {
                    out.vars.push(name);
                    from = *default;
                }
                Prefix::Lit(text) => {
                    out.text = text.unwrap_or_default();
                    return Some(out);
                }
                Prefix::Slug {
                    env,
                    default,
                    separator,
                    suffix,
                } => {
                    out.app = Some([env, default, separator.to_string()]);
                    out.text = suffix;
                    return Some(out);
                }
            }
        }
    }

    /// Laravel's own `config/database.php`.
    fn framework() -> Self {
        Self {
            vars: vec!["REDIS_PREFIX".to_owned()],
            app: Some(["APP_NAME", "laravel", "-"].map(str::to_owned)),
            text: "-database-".to_owned(),
        }
    }
}

impl RedisQueues {
    /// Why the queue connection `queue` can't be used, as far as the app's files say, and the
    /// variable that may choose another Redis connection. A Redis connection PHP hasn't got is
    /// PHP's exception, and what the environment's values say is known at run time only.
    pub fn refused(&self, queue: &str) -> Option<(String, Option<String>)> {
        let connections = match &self.connections {
            Ok(connections) => connections,
            Err(why) => return Some((why.clone(), None)),
        };
        let queue = self.queues.iter().find(|q| q.name == queue)?;
        if let Some(why) = &queue.unread {
            return Some((why.clone(), None));
        }
        let (name, var) = match &queue.connection {
            ConfigText::Literal(v) => (v.as_str(), None),
            ConfigText::Env(var, d) => (d.as_deref().unwrap_or_default(), Some(var.clone())),
        };
        let name = if name.is_empty() { "default" } else { name };
        let why = connections
            .iter()
            .find(|c| c.name == name)?
            .unread
            .clone()?;
        Some((
            format!("its Redis connection `{name}` can't be used: {why}"),
            var,
        ))
    }
}

/// The settings of a Redis connection that say where it is.
pub const KEYS: [&str; 7] = [
    "url", "scheme", "host", "port", "username", "password", "database",
];

/// Settings of PHP's client that change nothing the queue's jobs show.
const CLIENT_ONLY: [&str; 12] = [
    "persistent",
    "persistent_id",
    "timeout",
    "read_timeout",
    "read_write_timeout",
    "retry_interval",
    "max_retries",
    "backoff_algorithm",
    "backoff_base",
    "backoff_cap",
    "name",
    "tcp_keepalive",
];

/// Those that `redis.options` has besides: how PHP packs what it keeps, and its clusters.
const SHARED_ONLY: [&str; 4] = ["cluster", "serializer", "compression", "compression_level"];

fn item<'a>(items: &'a [ArrayItem], key: &str) -> Option<&'a Expr> {
    items
        .iter()
        .find(|i| matches!(&i.key, Some(Expr::Str(k)) if k == key))
        .map(|i| &i.value)
}

fn literal(e: &Expr) -> Option<String> {
    Some(match e {
        Expr::Str(s) => s.clone(),
        Expr::Int(n) => n.to_string(),
        Expr::Null | Expr::Bool(false) => String::new(),
        Expr::Bool(true) => "1".to_owned(),
        _ => return None,
    })
}

/// A literal, or `env()` with a literal default, as text. `null` is empty text: PHP takes both for
/// a setting that isn't there.
pub fn text(e: Option<&Expr>, missing: &str) -> Option<ConfigText> {
    let Some(e) = e else {
        return Some(ConfigText::Literal(missing.to_owned()));
    };
    if let Expr::Call(name, args) = e
        && name == "env"
    {
        let Some(Expr::Str(var)) = args.first().map(|a| &a.value) else {
            return None;
        };
        let default = args
            .get(1)
            .map_or(Some(String::new()), |a| literal(&a.value))?;
        return Some(ConfigText::Env(var.clone(), Some(default)));
    }
    literal(e).map(ConfigText::Literal)
}

/// One `redis` connection of `config/queue.php`.
pub fn queue(name: &str, settings: &[ArrayItem]) -> RedisQueue {
    let mut unread = None;
    let mut read = |key: &str, missing: &str| {
        text(item(settings, key), missing).unwrap_or_else(|| {
            unread.get_or_insert(format!("its `{key}` in config/queue.php is computed"));
            ConfigText::Literal(String::new())
        })
    };
    let connection = read("connection", "default");
    let queue = read("queue", "default");
    let block_for = item(settings, "block_for").map(|_| read("block_for", ""));
    RedisQueue {
        name: name.to_owned(),
        unread,
        connection,
        queue,
        block_for,
    }
}

/// `redis.options`, which PHP lays over every connection's own settings, a `null` too
/// (`PhpRedisConnector::connect()`): its prefix, or why the connections can't be read.
fn options(e: Option<&Expr>) -> Result<RedisPrefix, String> {
    let items = match e {
        None | Some(Expr::Null) => return Ok(RedisPrefix::default()),
        Some(Expr::Array(items)) => items,
        Some(_) => return Err("the `redis.options` of config/database.php are computed".to_owned()),
    };
    let mut prefix = RedisPrefix::default();
    for i in items {
        match &i.key {
            Some(Expr::Str(k)) if k == "prefix" => {
                prefix = RedisPrefix::read(&i.value)
                    .ok_or("the `redis.options.prefix` of config/database.php is computed")?;
            }
            Some(Expr::Str(k))
                if CLIENT_ONLY.contains(&k.as_str()) || SHARED_ONLY.contains(&k.as_str()) => {}
            Some(Expr::Str(k)) => {
                return Err(format!(
                    "the `redis.options.{k}` of config/database.php, which PHP puts over every connection's own, isn't read"
                ));
            }
            _ => {
                return Err(
                    "the `redis.options` of config/database.php have a computed name".to_owned(),
                );
            }
        }
    }
    Ok(prefix)
}

fn connection(name: &str, value: &Expr) -> RedisConnection {
    let mut out = RedisConnection {
        name: name.to_owned(),
        unread: None,
        settings: Vec::new(),
    };
    let Expr::Array(items) = value else {
        out.unread = Some("its settings in config/database.php are computed".to_owned());
        return out;
    };
    for i in items {
        let bad = match &i.key {
            Some(Expr::Str(k))
                if KEYS.contains(&k.as_str()) || CLIENT_ONLY.contains(&k.as_str()) =>
            {
                continue;
            }
            // An empty TLS context is none.
            Some(Expr::Str(_)) if matches!(&i.value, Expr::Null) => continue,
            Some(Expr::Str(_)) if matches!(&i.value, Expr::Array(v) if v.is_empty()) => continue,
            Some(Expr::Str(k)) => format!("its setting `{k}` in config/database.php isn't read"),
            _ => "a setting of it in config/database.php has a computed name".to_owned(),
        };
        out.unread.get_or_insert(bad);
    }
    for key in KEYS {
        out.settings
            .push(text(item(items, key), "").unwrap_or_else(|| {
                out.unread
                    .get_or_insert(format!("its `{key}` in config/database.php is computed"));
                ConfigText::Literal(String::new())
            }));
    }
    out
}

/// Laravel's own `default` and `cache` connections (`config/database.php` in the framework), which an
/// app whose file has no `redis` section gets.
fn framework() -> Vec<RedisConnection> {
    let env = |var: &str, default: &str| ConfigText::Env(var.to_owned(), Some(default.to_owned()));
    let one = |name: &str, var: &str, db: &str| RedisConnection {
        name: name.to_owned(),
        unread: None,
        settings: vec![
            env("REDIS_URL", ""),
            ConfigText::Literal(String::new()),
            env("REDIS_HOST", "127.0.0.1"),
            env("REDIS_PORT", "6379"),
            env("REDIS_USERNAME", ""),
            env("REDIS_PASSWORD", ""),
            env(var, db),
        ],
    };
    vec![
        one("default", "REDIS_DB", "0"),
        one("cache", "REDIS_CACHE_DB", "1"),
    ]
}

/// The app's Redis connections for `queues`.
pub fn read(facts: &Facts, queues: Vec<RedisQueue>) -> RedisQueues {
    let mut out = RedisQueues {
        queues,
        connections: Ok(Vec::new()),
        prefix: RedisPrefix::framework(),
    };
    let Some(parsed) = facts.parse("config/database.php") else {
        out.connections = Ok(framework());
        return out;
    };
    let root = parsed.statements.iter().find_map(|s| match s {
        Stmt::Return(_, Some(Expr::Array(items))) => Some(items),
        _ => None,
    });
    let Some(root) = root else {
        out.connections = Err("config/database.php doesn't return an array".to_owned());
        return out;
    };
    let Some(redis) = item(root, "redis") else {
        out.connections = Ok(framework());
        return out;
    };
    let Expr::Array(redis) = redis else {
        out.connections = Err("the `redis` section of config/database.php is computed".to_owned());
        return out;
    };
    match options(item(redis, "options")) {
        Ok(prefix) => out.prefix = prefix,
        Err(why) => {
            out.connections = Err(why);
            return out;
        }
    }
    let mut connections = Vec::new();
    for i in redis {
        match &i.key {
            Some(Expr::Str(k)) if k == "client" || k == "options" => {}
            Some(Expr::Str(k)) if k == "clusters" => {
                let Expr::Array(clusters) = &i.value else {
                    out.connections =
                        Err("the `redis.clusters` of config/database.php are computed".to_owned());
                    return out;
                };
                for c in clusters {
                    if let Some(Expr::Str(name)) = &c.key {
                        connections.push(RedisConnection {
                            name: name.clone(),
                            unread: Some("it is a Redis cluster".to_owned()),
                            settings: vec![ConfigText::Literal(String::new()); KEYS.len()],
                        });
                    }
                }
            }
            Some(Expr::Str(k)) => connections.insert(0, connection(k, &i.value)),
            _ => {
                out.connections = Err(
                    "the `redis` section of config/database.php has a computed name".to_owned(),
                );
                return out;
            }
        }
    }
    out.connections = Ok(connections);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_that_is_not_read_is_named() {
        let text = |t: &str| ConfigText::Literal(t.to_owned());
        let queue = |name: &str, connection| RedisQueue {
            name: name.to_owned(),
            unread: None,
            connection,
            queue: text("default"),
            block_for: None,
        };
        let connection = |name: &str, unread: Option<&str>| RedisConnection {
            name: name.to_owned(),
            unread: unread.map(str::to_owned),
            settings: Vec::new(),
        };
        let env = ConfigText::Env("REDIS_JOBS".to_owned(), Some("fixed".to_owned()));
        let mut queues = RedisQueues {
            queues: vec![
                queue("open", text("")),
                queue("fixed", text("fixed")),
                queue("chosen", env),
                queue("missing", text("nowhere")),
            ],
            connections: Ok(vec![
                connection("default", None),
                connection("fixed", Some("it is a Redis cluster")),
            ]),
            prefix: RedisPrefix::default(),
        };
        let why = "its Redis connection `fixed` can't be used: it is a Redis cluster".to_owned();
        assert_eq!(queues.refused("open"), None);
        assert_eq!(queues.refused("missing"), None);
        assert_eq!(queues.refused("fixed"), Some((why.clone(), None)));
        assert_eq!(
            queues.refused("chosen"),
            Some((why, Some("REDIS_JOBS".to_owned())))
        );
        queues.connections = Err("computed".to_owned());
        assert_eq!(queues.refused("open"), Some(("computed".to_owned(), None)));
    }

    #[test]
    fn a_setting_is_a_literal_or_env() {
        let arg = |value| crate::php::Arg {
            name: None,
            value,
            spread: false,
        };
        let env = |default| {
            Expr::Call(
                "env".to_owned(),
                vec![arg(Expr::Str("REDIS_DB".to_owned())), arg(default)],
            )
        };
        assert_eq!(
            text(Some(&env(Expr::Int(3))), ""),
            Some(ConfigText::Env("REDIS_DB".to_owned(), Some("3".to_owned())))
        );
        assert_eq!(
            text(Some(&Expr::Null), "x"),
            Some(ConfigText::Literal(String::new()))
        );
        assert_eq!(
            text(None, "default"),
            Some(ConfigText::Literal("default".to_owned()))
        );
        assert_eq!(text(Some(&env(Expr::Var("x".to_owned()))), ""), None);
    }
}
