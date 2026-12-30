//! [`PhpBridgeServiceProvider`]: registers the bridge in a Laravel Rust app.

use std::sync::Arc;
use std::time::Duration;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::bridge::{Health, PhpBridge};
use crate::config::BridgeConfig;
use crate::error::BridgeError;
use crate::http::HttpBridge;
use crate::protocol::PROTOCOL;

/// Registers [`HttpBridge`] as `dyn PhpBridge`, so routes take `Inject<dyn PhpBridge>` and
/// [`PhpUser`](crate::PhpUser), and checks the PHP side when the app boots.
///
/// ```no_run
/// use cognate::PhpBridgeServiceProvider;
///
/// # mod php { pub const SCHEMA_DIGEST: &str = "sha256:..."; }
/// let app = laravel::Application::configure()
///     .with_providers(|providers| {
///         // SCHEMA_DIGEST comes from the generated clients (`cargo cognate bridge generate`).
///         providers.add(PhpBridgeServiceProvider::expecting(php::SCHEMA_DIGEST));
///     })
///     .create();
/// ```
///
/// The boot check reads `GET /_cognate-bridge/health` and stops the app when the PHP side speaks
/// another protocol, has another schema than the generated clients, would kill a call
/// (`max_execution_time`) before the client's timeout, or uses the Rust app's session cookie
/// name. When the PHP app can't be reached, the app boots with a warning: calls fail with 502
/// until it is up, and PHP still refuses calls from clients generated from another schema.
/// Turn the check off with `COGNATE_BRIDGE_BOOT_CHECK=false`.
///
/// A route's failed bridge call answers with [`BridgeError`]'s own status: `500` when the PHP
/// method threw (`application_error`, as if it had thrown in the Rust app; `docs/bridge-peers.md`,
/// decision 3) and `502 Bad Gateway` when no usable answer arrived or PHP refused the call. An app
/// can give the type another status with `with_errors`.
#[derive(Debug, Clone, Copy, Default)]
pub struct PhpBridgeServiceProvider {
    expected_digest: Option<&'static str>,
    forward: &'static [&'static str],
    forward_routes: &'static [&'static str],
    forward_policy: Option<&'static str>,
    optional: bool,
}

impl PhpBridgeServiceProvider {
    /// The provider, without a schema check.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            expected_digest: None,
            forward: &[],
            forward_routes: &[],
            forward_policy: None,
            optional: false,
        }
    }

    /// The provider, checking at boot that the PHP app's schema has this digest.
    #[must_use]
    pub const fn expecting(digest: &'static str) -> Self {
        Self {
            expected_digest: Some(digest),
            forward: &[],
            forward_routes: &[],
            forward_policy: None,
            optional: false,
        }
    }

    /// Adds path prefixes the app forwards to PHP (`http_forward`) to the ones
    /// `COGNATE_BRIDGE_FORWARD` lists. `cargo cognate generate` passes the prefixes of the routes a
    /// package owns, so the generated routes and the allow list can't drift apart.
    #[must_use]
    pub const fn forwarding(mut self, prefixes: &'static [&'static str]) -> Self {
        self.forward = prefixes;
        self
    }

    /// Sets the IDs of the PHP routes the app may forward a request to by name
    /// ([`ForwardRoute`](crate::ForwardRoute)): the routes `cargo cognate generate` left to PHP.
    #[must_use]
    pub const fn forwarding_routes(mut self, routes: &'static [&'static str]) -> Self {
        self.forward_routes = routes;
        self
    }

    /// Sets the headers, upload routes and raw body routes the check before PHP lets through, as
    /// `cargo cognate generate` wrote them (`cognate/forward-guard.json`).
    /// `COGNATE_BRIDGE_FORWARD_POLICY` names a file to use instead.
    #[must_use]
    pub const fn forward_policy(mut self, json: &'static str) -> Self {
        self.forward_policy = Some(json);
        self
    }

    /// Lets the app boot without `COGNATE_BRIDGE_URL`, with a warning, when it uses the bridge for
    /// the routes left to PHP and nothing else: they answer 501 then.
    #[must_use]
    pub const fn optional(mut self) -> Self {
        self.optional = true;
        self
    }
}

impl ServiceProvider for PhpBridgeServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        let mut bridge = BridgeConfig::from_env(env)
            .forwarding(self.forward)
            .forwarding_routes(self.forward_routes.iter().copied());
        bridge.forward_guard.embedded = self.forward_policy.map(str::to_owned);
        bridge.forward.sort();
        bridge.forward.dedup();
        config.set(bridge);
    }

    fn register(&self, app: &mut Registrar) {
        // No status mapping for BridgeError here: a mapping would override the status each
        // variant derives (500 for the host's uncaught error, 502 for the rest).
        app.singleton_as(|app: Container| async move {
            let config = app.config().section::<BridgeConfig>().clone();
            let key = app.config().app.key.clone().unwrap_or_default();
            let bridge = HttpBridge::new(config, &key)?;

            Ok(Arc::new(bridge) as Arc<dyn PhpBridge>)
        });
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let config = app.config().section::<BridgeConfig>().clone();
        if self.optional && config.url.is_none() {
            tracing::warn!(
                "cognate: COGNATE_BRIDGE_URL is not set: the {} routes left to PHP run here, and answer 501 where they aren't translated",
                self.forward_routes.len()
            );
            return Ok(());
        }
        if !config.forward.is_empty() || !config.forward_routes.is_empty() {
            // The bridge itself is made when something first asks for it; a list that can't be read
            // stops the app here.
            let key = app.config().app.key.clone().unwrap_or_default();
            let mut guard = config.forward_guard.clone();
            guard.load(&key)?;
            guard.warn_unlisted();
        }
        if !config.boot_check {
            return Ok(());
        }
        let rust_session_cookie = app.config().session.cookie.clone();
        let bridge = app.resolve::<dyn PhpBridge>().await?;

        let health = match bridge.health().await {
            Ok(health) => health,
            Err(BridgeError::Unsupported(_)) => return Ok(()),
            Err(error @ (BridgeError::Transport(_) | BridgeError::Timeout { .. })) => {
                tracing::warn!(
                    "cognate: the PHP app isn't reachable yet, so its schema wasn't checked: {error}"
                );
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        };

        check(&health, self.expected_digest, &config, &rust_session_cookie)?;
        Ok(())
    }
}

/// How long [`php_session_cookie`] waits for PHP.
const ASK: Duration = Duration::from_secs(3);

/// The name PHP's session cookie has now, for an app that chooses its own before it starts:
/// `COGNATE_BRIDGE_SESSION_COOKIE`, or what `/health` says. `None` where PHP doesn't answer within 3 seconds, without
/// `COGNATE_BRIDGE_URL`, and with `COGNATE_BRIDGE_BOOT_CHECK=false`.
///
/// Call it from `main`, outside a Tokio runtime: it blocks.
#[must_use]
pub fn php_session_cookie(env: &Env) -> Option<String> {
    let config = BridgeConfig::from_env(env);
    if config.session_cookie.is_some() {
        return config.session_cookie;
    }
    if config.url.is_none() || !config.boot_check {
        return None;
    }
    let key = env.get::<String>("APP_KEY").unwrap_or_default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let health = runtime.block_on(async {
        // What is wrong with the settings, the app's own bridge says.
        let bridge = HttpBridge::new(config, &key).ok()?;
        tokio::time::timeout(ASK, bridge.health()).await.ok()?.ok()
    })?;

    Some(health.session_cookie).filter(|name| !name.is_empty())
}

/// What the boot check refuses.
pub(crate) fn check(
    health: &Health,
    expected_digest: Option<&str>,
    config: &BridgeConfig,
    rust_session_cookie: &str,
) -> Result<(), BridgeError> {
    if health.protocol != PROTOCOL {
        return Err(BridgeError::config(format!(
            "the PHP app speaks `{}`, this client speaks `{PROTOCOL}`; update brf-tech/cognate-laravel and the cognate crate together",
            health.protocol
        )));
    }
    if let Some(expected) = expected_digest
        && expected != health.schema_digest
    {
        return Err(BridgeError::SchemaMismatch {
            expected: expected.to_owned(),
            actual: health.schema_digest.clone(),
        });
    }
    if let Ok(seconds) = u64::try_from(health.max_execution_time)
        && seconds > 0
        && config.timeout >= Duration::from_secs(seconds)
    {
        return Err(BridgeError::config(format!(
            "COGNATE_BRIDGE_TIMEOUT ({:?}) must be shorter than PHP's max_execution_time ({seconds}s), \
             or PHP stops a call before the client gives up on it",
            config.timeout
        )));
    }
    if !health.session_cookie.is_empty() && health.session_cookie == rust_session_cookie {
        return Err(BridgeError::config(format!(
            "both apps use the session cookie `{rust_session_cookie}`; give the Rust app its own (COGNATE_SESSION_COOKIE in a generated app, SESSION_COOKIE in another), \
             because the two apps' session stores aren't shared"
        )));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn health() -> Health {
        Health {
            protocol: PROTOCOL.to_owned(),
            package: "0.0.1".to_owned(),
            php: "8.4.0".to_owned(),
            laravel: "13.0.0".to_owned(),
            sapi: "frankenphp".to_owned(),
            schema_digest: "sha256:abc".to_owned(),
            max_execution_time: 30,
            session_cookie: "php_session".to_owned(),
        }
    }

    #[test]
    fn a_matching_php_app_passes() {
        assert!(
            check(
                &health(),
                Some("sha256:abc"),
                &BridgeConfig::default(),
                "rust_session"
            )
            .is_ok()
        );
        assert!(check(&health(), None, &BridgeConfig::default(), "rust_session").is_ok());
    }

    #[test]
    fn mismatches_stop_the_app() {
        let config = BridgeConfig::default();

        let error = check(&health(), Some("sha256:def"), &config, "rust_session").unwrap_err();
        assert!(
            matches!(error, BridgeError::SchemaMismatch { .. }),
            "{error}"
        );

        let other_protocol = Health {
            protocol: "cognate.bridge/2".to_owned(),
            ..health()
        };
        assert!(check(&other_protocol, None, &config, "rust_session").is_err());

        let short_limit = Health {
            max_execution_time: 10,
            ..health()
        };
        assert!(check(&short_limit, None, &config, "rust_session").is_err());
        let unlimited = Health {
            max_execution_time: 0,
            ..health()
        };
        assert!(check(&unlimited, None, &config, "rust_session").is_ok());

        let error = check(&health(), None, &config, "php_session").unwrap_err();
        assert!(error.to_string().contains("SESSION_COOKIE"), "{error}");
    }
}
