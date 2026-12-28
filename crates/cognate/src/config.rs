//! The bridge's config section, read from `COGNATE_BRIDGE_*` environment variables.

use std::path::PathBuf;
use std::time::Duration;

#[cfg(feature = "laravel")]
use laravel::config::Env;

use crate::error::BridgeError;

/// The bridge's settings.
///
/// [`PhpBridgeServiceProvider`](crate::PhpBridgeServiceProvider) reads them from the environment;
/// an app can replace them in a config file with `config.set(BridgeConfig { .. })` or
/// `config.section_mut::<BridgeConfig>()`.
///
/// | Variable | Default | |
/// |---|---|---|
/// | `COGNATE_BRIDGE_URL` | none | `unix:///path/to/php.sock` or `http://127.0.0.1:8000` |
/// | `COGNATE_BRIDGE_PREFIX` | `_cognate-bridge` | the PHP routes' prefix |
/// | `COGNATE_BRIDGE_HOST` | `localhost` | the `Host` header over a Unix socket |
/// | `COGNATE_BRIDGE_TIMEOUT` | `10` | seconds per call; keep it under PHP's `max_execution_time` |
/// | `COGNATE_BRIDGE_QUEUE_TIMEOUT` | `5` | seconds a call may wait for a free slot |
/// | `COGNATE_BRIDGE_MAX_CONCURRENCY` | `8` | calls in flight at once |
/// | `COGNATE_BRIDGE_RETRIES` | `2` | retries of idempotent calls |
/// | `COGNATE_BRIDGE_MAX_RESPONSE` | `16777216` | bytes |
/// | `COGNATE_BRIDGE_SESSION_COOKIE` | from `/health` | the PHP app's session cookie |
/// | `COGNATE_BRIDGE_GUARD` | PHP's first allowed guard | the guard `PhpUser` asks about |
/// | `COGNATE_BRIDGE_BOOT_CHECK` | `true` | check `/health` when the app boots |
/// | `COGNATE_BRIDGE_POOL` | `true` | keep connections to PHP open between calls |
/// | `COGNATE_BRIDGE_POOL_IDLE_TIMEOUT` | `20` | seconds an idle connection stays open |
/// | `COGNATE_BRIDGE_FORWARD` | none | comma-separated path prefixes forwarded to PHP, such as `/admin,/livewire` |
/// | `COGNATE_BRIDGE_FORWARD_MAX_BODY` | `67108864` | bytes of a forwarded request's body |
/// | `COGNATE_BRIDGE_FORWARD_MAX_CONCURRENCY` | `32` | forwarded requests in flight at once |
/// | `COGNATE_BRIDGE_CALLBACK_ALLOW` | `loopback` | who may send callbacks: `loopback`, `unix`, CIDRs |
/// | `COGNATE_BRIDGE_CALLBACK_MAX_BODY` | `1048576` | bytes of a callback's body |
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeConfig {
    /// Where the PHP app listens.
    pub url: Option<String>,
    /// The prefix of the PHP routes, without slashes.
    pub prefix: String,
    /// The `Host` header of requests over a Unix socket.
    pub host: String,
    /// How long one call may take, end to end.
    pub timeout: Duration,
    /// How long a call may wait for one of the `max_concurrency` slots.
    pub queue_timeout: Duration,
    /// How many calls may be in flight at once.
    pub max_concurrency: usize,
    /// How many times an idempotent call is repeated after a transient error.
    pub retries: u32,
    /// The largest response body accepted, in bytes.
    pub max_response: usize,
    /// The PHP app's session cookie name; read from `/health` when unset.
    pub session_cookie: Option<String>,
    /// The guard [`PhpUser`](crate::PhpUser) asks about; PHP's default when unset.
    pub guard: Option<String>,
    /// Whether the provider checks `/health` (protocol, schema digest, timeout, session cookie)
    /// when the app boots.
    pub boot_check: bool,
    /// Whether connections to PHP are kept open and reused (HTTP/1.1 keep-alive). Off, every
    /// call opens its own connection.
    pub pool: bool,
    /// How long an idle pooled connection stays open. Keep it shorter than the PHP server's
    /// keep-alive timeout, so the client never reuses a connection the server is closing.
    pub pool_idle_timeout: Duration,
    /// The path prefixes [`forward`](crate::PhpBridge::forward) may send to PHP. Empty: nothing
    /// is forwarded. The PHP side has its own list (`cognate-bridge.forward.prefixes`).
    pub forward: Vec<String>,
    /// The IDs of the PHP routes a request may be forwarded to by name
    /// ([`ForwardRoute`](crate::ForwardRoute)), such as `POST posts`. The PHP side has its own list
    /// (`cognate-bridge.forward.routes`).
    pub forward_routes: Vec<String>,
    /// Additional checks for HTTP requests sent to PHP.
    pub forward_guard: crate::forward_guard::ForwardGuard,
    /// The largest forwarded request body, in bytes.
    pub forward_max_body: usize,
    /// How many forwarded requests may be in flight at once, bodies included.
    pub forward_max_concurrency: usize,
    /// Who may send callbacks (`callback_routes`): `loopback` (always), `unix` (a request without
    /// a peer address, as a server on a Unix socket gives), and CIDRs such as `10.0.0.0/8`.
    pub callback_allow: Vec<String>,
    /// The largest callback body, in bytes.
    pub callback_max_body: usize,
}

impl Default for BridgeConfig {
    fn default() -> Self {
        Self {
            url: None,
            prefix: "_cognate-bridge".to_owned(),
            host: "localhost".to_owned(),
            timeout: Duration::from_secs(10),
            queue_timeout: Duration::from_secs(5),
            max_concurrency: 8,
            retries: 2,
            max_response: 16 * 1024 * 1024,
            session_cookie: None,
            guard: None,
            boot_check: true,
            pool: true,
            pool_idle_timeout: Duration::from_secs(20),
            forward: Vec::new(),
            forward_routes: Vec::new(),
            forward_guard: crate::forward_guard::ForwardGuard::default(),
            forward_max_body: 64 * 1024 * 1024,
            forward_max_concurrency: 32,
            callback_allow: vec!["loopback".to_owned()],
            callback_max_body: 1024 * 1024,
        }
    }
}

impl BridgeConfig {
    /// The defaults, with this URL.
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: Some(url.into()),
            ..Self::default()
        }
    }

    /// Reads the `COGNATE_BRIDGE_*` variables, starting from the defaults.
    #[cfg(feature = "laravel")]
    #[must_use]
    pub fn from_env(env: &Env) -> Self {
        let defaults = Self::default();
        let list = |key: &str| {
            env.get::<String>(key)
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        };
        let seconds = |key: &str, default: Duration| {
            env.get::<f64>(key)
                .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
                .map_or(default, Duration::from_secs_f64)
        };

        Self {
            url: env
                .get::<String>("COGNATE_BRIDGE_URL")
                .filter(|url| !url.is_empty()),
            prefix: env
                .get::<String>("COGNATE_BRIDGE_PREFIX")
                .map_or(defaults.prefix, |prefix| {
                    prefix.trim_matches('/').to_owned()
                }),
            host: env.get("COGNATE_BRIDGE_HOST").unwrap_or(defaults.host),
            timeout: seconds("COGNATE_BRIDGE_TIMEOUT", defaults.timeout),
            queue_timeout: seconds("COGNATE_BRIDGE_QUEUE_TIMEOUT", defaults.queue_timeout),
            max_concurrency: env
                .get::<usize>("COGNATE_BRIDGE_MAX_CONCURRENCY")
                .filter(|max| *max > 0)
                .unwrap_or(defaults.max_concurrency),
            retries: env
                .get("COGNATE_BRIDGE_RETRIES")
                .unwrap_or(defaults.retries),
            max_response: env
                .get("COGNATE_BRIDGE_MAX_RESPONSE")
                .unwrap_or(defaults.max_response),
            session_cookie: env
                .get::<String>("COGNATE_BRIDGE_SESSION_COOKIE")
                .filter(|name| !name.is_empty()),
            guard: env
                .get::<String>("COGNATE_BRIDGE_GUARD")
                .filter(|name| !name.is_empty()),
            boot_check: env
                .get("COGNATE_BRIDGE_BOOT_CHECK")
                .unwrap_or(defaults.boot_check),
            pool: env.get("COGNATE_BRIDGE_POOL").unwrap_or(defaults.pool),
            pool_idle_timeout: seconds(
                "COGNATE_BRIDGE_POOL_IDLE_TIMEOUT",
                defaults.pool_idle_timeout,
            ),
            forward: env
                .get::<String>("COGNATE_BRIDGE_FORWARD")
                .map(|prefixes| parse_prefixes(&prefixes))
                .unwrap_or_default(),
            forward_routes: defaults.forward_routes,
            forward_guard: crate::forward_guard::ForwardGuard {
                policy: env
                    .get::<String>("COGNATE_BRIDGE_FORWARD_POLICY")
                    .filter(|s| !s.is_empty()),
                disabled: !env
                    .get::<bool>("COGNATE_BRIDGE_FORWARD_GUARD")
                    .unwrap_or(true),
                form_max_body: env
                    .get::<usize>("COGNATE_BRIDGE_FORWARD_FORM_MAX_BODY")
                    .filter(|n| *n > 0)
                    .unwrap_or(2 << 20),
                json_depth: env
                    .get::<usize>("COGNATE_BRIDGE_FORWARD_JSON_DEPTH")
                    .filter(|n| *n > 0)
                    .unwrap_or(64),
                headers: list("COGNATE_BRIDGE_FORWARD_HEADERS"),
                raw: list("COGNATE_BRIDGE_FORWARD_RAW"),
                uploads: list("COGNATE_BRIDGE_FORWARD_UPLOADS"),
                ..Default::default()
            },
            forward_max_body: env
                .get("COGNATE_BRIDGE_FORWARD_MAX_BODY")
                .unwrap_or(defaults.forward_max_body),
            forward_max_concurrency: env
                .get::<usize>("COGNATE_BRIDGE_FORWARD_MAX_CONCURRENCY")
                .filter(|max| *max > 0)
                .unwrap_or(defaults.forward_max_concurrency),
            callback_allow: env
                .get::<String>("COGNATE_BRIDGE_CALLBACK_ALLOW")
                .map(|list| {
                    list.split(',')
                        .map(str::trim)
                        .filter(|entry| !entry.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or(defaults.callback_allow),
            callback_max_body: env
                .get("COGNATE_BRIDGE_CALLBACK_MAX_BODY")
                .unwrap_or(defaults.callback_max_body),
        }
    }

    /// Adds path prefixes that [`forward`](crate::PhpBridge::forward) may send to PHP.
    #[must_use]
    pub fn forwarding<I, S>(mut self, prefixes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        for prefix in prefixes {
            self.forward.extend(parse_prefixes(prefix.as_ref()));
        }
        self
    }

    /// Adds the IDs of PHP routes a request may be forwarded to by name.
    #[must_use]
    pub fn forwarding_routes<I, S>(mut self, routes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.forward_routes
            .extend(routes.into_iter().map(Into::into));
        self
    }

    /// Whether `path` is under one of the forwarded prefixes. A prefix matches itself and the
    /// paths below it: `/admin` matches `/admin` and `/admin/users`, not `/administrator`. A
    /// prefix ending in `$` matches only its exact path: `/$` is the home page alone.
    #[must_use]
    pub fn forwards(&self, path: &str) -> bool {
        self.forward_prefix_for(path).is_some()
    }

    pub(crate) fn forward_prefix_for(&self, path: &str) -> Option<&str> {
        self.forward.iter().map(String::as_str).find(|&prefix| {
            if let Some(exact) = prefix.strip_suffix('$') {
                return path == exact;
            }
            prefix == "/"
                || path == prefix
                || path
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }

    pub(crate) fn endpoint(&self) -> Result<Endpoint, BridgeError> {
        let url = self
            .url
            .as_deref()
            .ok_or_else(|| BridgeError::config("COGNATE_BRIDGE_URL is not set"))?;
        Endpoint::parse(url)
    }
}

/// Splits `/admin, /livewire/` into `/admin` and `/livewire`. Each prefix starts with `/`, has no
/// trailing `/` (except `/` itself), and no `.` or `..` segment.
fn parse_prefixes(list: &str) -> Vec<String> {
    list.split(',')
        .map(str::trim)
        .filter(|prefix| !prefix.is_empty())
        .filter_map(|prefix| {
            // `{livewire}`: Livewire's endpoint prefix for this app's key.
            let prefix = if prefix == crate::forward::LIVEWIRE_PREFIX {
                crate::forward::forward_prefix(prefix)
            } else {
                prefix.to_owned()
            };
            let prefix = format!("/{}", prefix.trim_matches('/'));
            let valid = prefix
                .split('/')
                .skip(1)
                .all(|segment| segment != "." && segment != "..");
            valid.then_some(prefix)
        })
        .collect()
}

/// Where the PHP app listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Endpoint {
    /// `unix:///run/php/app.sock`
    Unix(PathBuf),
    /// `http://127.0.0.1:8000/base`
    Tcp {
        host: String,
        port: u16,
        base: String,
    },
}

impl Endpoint {
    pub(crate) fn parse(url: &str) -> Result<Self, BridgeError> {
        if let Some(path) = url.strip_prefix("unix://") {
            if !path.starts_with('/') && !path.starts_with('.') {
                return Err(BridgeError::config(format!(
                    "`{url}`: write a Unix socket as unix:///absolute/path.sock or unix://./relative.sock"
                )));
            }
            return Ok(Self::Unix(PathBuf::from(path)));
        }
        if url.starts_with("https://") {
            return Err(BridgeError::config(
                "the bridge speaks plain HTTP over a Unix socket or a private network; https:// isn't supported",
            ));
        }
        let rest = url.strip_prefix("http://").ok_or_else(|| {
            BridgeError::config(format!(
                "`{url}` is neither unix:///path.sock nor http://host:port"
            ))
        })?;
        let (authority, base) = rest
            .find('/')
            .map_or((rest, ""), |slash| rest.split_at(slash));
        let invalid_port = || BridgeError::config(format!("`{url}` has an invalid port"));
        let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
            let (host, after) = bracketed.split_once(']').ok_or_else(|| {
                BridgeError::config(format!("`{url}` has an unclosed IPv6 address"))
            })?;
            let port = match after {
                "" => 80,
                port => port
                    .strip_prefix(':')
                    .and_then(|port| port.parse::<u16>().ok())
                    .ok_or_else(invalid_port)?,
            };
            (host, port)
        } else {
            match authority.split_once(':') {
                Some((host, port)) => (host, port.parse::<u16>().map_err(|_| invalid_port())?),
                None => (authority, 80),
            }
        };
        if host.is_empty() {
            return Err(BridgeError::config(format!("`{url}` has no host")));
        }

        Ok(Self::Tcp {
            host: host.to_owned(),
            port,
            base: base.trim_end_matches('/').to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(
            Endpoint::parse("unix:///run/php/app.sock").unwrap(),
            Endpoint::Unix(PathBuf::from("/run/php/app.sock"))
        );
        assert_eq!(
            Endpoint::parse("http://127.0.0.1:8000").unwrap(),
            Endpoint::Tcp {
                host: "127.0.0.1".into(),
                port: 8000,
                base: String::new()
            }
        );
        assert_eq!(
            Endpoint::parse("http://php.internal/app/").unwrap(),
            Endpoint::Tcp {
                host: "php.internal".into(),
                port: 80,
                base: "/app".into()
            }
        );
        assert_eq!(
            Endpoint::parse("http://[::1]:9000").unwrap(),
            Endpoint::Tcp {
                host: "::1".into(),
                port: 9000,
                base: String::new()
            }
        );
        assert!(Endpoint::parse("https://example.com").is_err());
        assert!(Endpoint::parse("ftp://example.com").is_err());
        assert!(Endpoint::parse("unix://relative.sock").is_err());
        assert!(Endpoint::parse("http://:80").is_err());
        assert!(Endpoint::parse("http://host:port").is_err());
        assert_eq!(
            Endpoint::parse("http://[::1]").unwrap(),
            Endpoint::Tcp {
                host: "::1".into(),
                port: 80,
                base: String::new()
            }
        );
    }

    #[cfg(feature = "laravel")]
    #[test]
    fn the_environment_overrides_the_defaults() {
        let env = Env::from_iter([
            ("COGNATE_BRIDGE_URL", "http://127.0.0.1:8000"),
            ("COGNATE_BRIDGE_PREFIX", "/bridge/"),
            ("COGNATE_BRIDGE_TIMEOUT", "2.5"),
            ("COGNATE_BRIDGE_MAX_CONCURRENCY", "0"),
            ("COGNATE_BRIDGE_BOOT_CHECK", "false"),
        ]);
        let config = BridgeConfig::from_env(&env);

        assert_eq!(config.url.as_deref(), Some("http://127.0.0.1:8000"));
        assert_eq!(config.prefix, "bridge");
        assert_eq!(config.timeout, Duration::from_millis(2500));
        assert_eq!(config.max_concurrency, 8);
        assert!(!config.boot_check);
        assert_eq!(
            BridgeConfig::from_env(&Env::default()),
            BridgeConfig::default()
        );
        let config = BridgeConfig::from_env(&Env::from_iter([
            ("COGNATE_BRIDGE_FORWARD", "/admin/, livewire,,/a/../b"),
            ("COGNATE_BRIDGE_POOL", "false"),
        ]));
        assert_eq!(config.forward, ["/admin", "/livewire"]);
        assert!(!config.pool);
    }

    #[test]
    fn forwarded_prefixes_match_whole_segments() {
        let config = BridgeConfig::default().forwarding(["/admin", "/livewire/"]);

        assert!(config.forwards("/admin"));
        assert!(config.forwards("/admin/users/1"));
        assert!(config.forwards("/livewire/update"));
        assert!(!config.forwards("/administrator"));
        assert!(!config.forwards("/"));
        assert!(!BridgeConfig::default().forwards("/admin"));
        assert!(
            BridgeConfig::default()
                .forwarding(["/"])
                .forwards("/anything")
        );
    }

    #[test]
    fn an_exact_entry_matches_one_path() {
        let config = BridgeConfig::default().forwarding(["/$", "/home$"]);

        assert!(config.forwards("/"));
        assert!(config.forwards("/home"));
        assert!(!config.forwards("/home/x"));
        assert!(!config.forwards("/anything"));
        assert!(!config.forwards("/homepage"));
    }
}
