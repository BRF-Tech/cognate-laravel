//! [`PhpVersion`]: whether the PHP app runs the version a route was translated for.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::bridge::PhpBridge;

/// How long after a question without an answer the next one waits.
const RETRY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy)]
enum Known {
    /// PHP hasn't said. When it was asked last.
    No(Option<Instant>),
    Same,
    Other,
}

/// The PHP version `cargo cognate generate --php` was given, until and after PHP's own health
/// answer says which one it runs. The answer counts for the life of the process: restart the app
/// after a PHP upgrade.
#[derive(Debug)]
pub struct PhpVersion {
    minor: &'static str,
    known: Mutex<Known>,
}

impl PhpVersion {
    /// `minor`: such as `8.4`.
    #[must_use]
    pub const fn new(minor: &'static str) -> Self {
        Self {
            minor,
            known: Mutex::new(Known::No(None)),
        }
    }

    /// Whether PHP runs this minor version. It is asked until it answers once; `false` till then,
    /// also for the requests that come while it is being asked. Another version is logged once.
    pub async fn confirmed(&self, bridge: &dyn PhpBridge) -> bool {
        if let Some(known) = self.known() {
            return known;
        }
        let Ok(health) = bridge.health().await else {
            return false;
        };
        let mut parts = health.php.split('.');
        let minor = (parts.next(), parts.next());
        let same = self.minor.split_once('.') == minor.0.zip(minor.1);
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if !same && !matches!(*known, Known::Other) {
            tracing::warn!(
                "cognate: the app was generated with `--php={}` and PHP runs {}: PHP answers the routes that depend on the version. Generate the app again for the version PHP runs.",
                self.minor,
                health.php
            );
        }
        *known = if same { Known::Same } else { Known::Other };
        same
    }

    /// What is known; `None` when the caller is to ask.
    fn known(&self) -> Option<bool> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        match *known {
            Known::Same => Some(true),
            Known::Other => Some(false),
            Known::No(Some(asked)) if asked.elapsed() < RETRY => Some(false),
            Known::No(_) => {
                *known = Known::No(Some(Instant::now()));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{BridgeFuture, Health};
    use crate::error::BridgeError;

    struct Php(Option<&'static str>);

    impl PhpBridge for Php {
        fn call_with<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: serde_json::Value,
            _: crate::CallOptions,
        ) -> BridgeFuture<'a, serde_json::Value> {
            Box::pin(async { Err(BridgeError::Unsupported("call")) })
        }

        fn health(&self) -> BridgeFuture<'_, Health> {
            Box::pin(async {
                let php = self.0.ok_or(BridgeError::Unsupported("health"))?;
                Ok(Health {
                    protocol: String::new(),
                    package: String::new(),
                    php: php.to_owned(),
                    laravel: String::new(),
                    sapi: String::new(),
                    schema_digest: String::new(),
                    max_execution_time: 0,
                    session_cookie: String::new(),
                })
            })
        }
    }

    #[tokio::test]
    async fn the_first_answer_counts() {
        for (php, same) in [
            ("8.4.28", true),
            ("8.4.0-dev", true),
            ("8.5.1", false),
            ("8.40.1", false),
            ("", false),
        ] {
            let version = PhpVersion::new("8.4");
            assert_eq!(version.confirmed(&Php(Some(php))).await, same, "{php}");
            let other = if same { "8.5.1" } else { "8.4.28" };
            assert_eq!(version.confirmed(&Php(Some(other))).await, same, "{php}");
        }
    }

    #[tokio::test]
    async fn without_an_answer_it_isnt_confirmed() {
        let version = PhpVersion::new("8.4");
        assert!(!version.confirmed(&Php(None)).await);
        // Not asked again at once.
        assert!(!version.confirmed(&Php(Some("8.4.28"))).await);
        *version.known.lock().unwrap() = Known::No(None);
        assert!(version.confirmed(&Php(Some("8.4.28"))).await);
    }
}
