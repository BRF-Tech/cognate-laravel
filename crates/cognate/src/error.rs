//! What can go wrong on a bridge call.

use std::fmt;
use std::time::Duration;

use serde_json::Value;

/// A failed bridge call.
///
/// [`BridgeError::Php`] is an error answer from the host (the PHP app, or a Go or Rust app that
/// hosts packages): it refused the call (such as `invalid_arguments` or `not_exposed`).
/// [`BridgeError::Application`] is the host's uncaught error: the method threw, or the package
/// failed or panicked (`application_error`). The other variants mean no usable answer arrived, or
/// the client refused to send.
///
/// In a Laravel Rust app, `?` turns it into a `laravel::Error` with its own status (the
/// `laravel` feature derives it): `500` for [`BridgeError::Application`] and
/// [`BridgeError::TransactionOpen`], as if the call had failed in the Rust app itself
/// (`docs/bridge-peers.md`, decision 3), and `502 Bad Gateway` for every other variant. The
/// page never shows the host's message. An app can map the type to another status with
/// `with_errors`.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "laravel", derive(laravel::errors::Status))]
#[cfg_attr(feature = "laravel", status(502))]
#[non_exhaustive]
pub enum BridgeError {
    /// The host refused the call. Boxed, so `Result<_, BridgeError>` stays small.
    Php(Box<PhpError>),
    /// The host's uncaught error (`application_error`): its method threw, or its package failed
    /// or panicked. Boxed like [`BridgeError::Php`].
    #[cfg_attr(feature = "laravel", status(500))]
    Application(Box<PhpError>),
    /// The client refused to send a call that touches the host's database (`db: read` or
    /// `write`) from inside an open transaction: the host's work wouldn't see the transaction's
    /// rows, nor roll back with it. Names the call.
    #[cfg_attr(feature = "laravel", status(500))]
    TransactionOpen(String),
    /// The PHP app couldn't be reached, or the connection failed mid-request.
    Transport(String),
    /// No answer in time. `queued` is true when the call waited for a free slot (the client's
    /// concurrency limit) and never started.
    Timeout {
        /// How long the call waited.
        after: Duration,
        /// Whether the call never left the client's queue.
        queued: bool,
    },
    /// An answer arrived that isn't a valid bridge response: a bad or missing signature, or a
    /// body that isn't the bridge's JSON.
    InvalidResponse(String),
    /// A generated client couldn't decode the result into its Rust type.
    Decode(String),
    /// The bridge is misconfigured, such as a missing `APP_KEY` or an invalid `COGNATE_BRIDGE_URL`.
    Config(String),
    /// The PHP app's schema isn't the one this app was generated from.
    SchemaMismatch {
        /// The digest the Rust clients were generated from.
        expected: String,
        /// The digest the PHP app reports.
        actual: String,
    },
    /// The [`PhpBridge`](crate::PhpBridge) implementation doesn't support this operation, such as
    /// a test double without `user`.
    Unsupported(&'static str),
    /// The client refused to forward a request before sending anything to PHP: a path outside
    /// the forwarded prefixes (`404`), a dot segment (`400`), a body over the limit (`413`). The
    /// route answers with `status`.
    Refused {
        /// The status the route answers with.
        status: u16,
        /// Why, for the log.
        reason: String,
    },
}

/// The error part of a PHP error response: `{"ok": false, "error": {...}}`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct PhpError {
    /// The HTTP status of the response.
    #[serde(skip)]
    pub status: u16,
    /// A stable code, such as `invalid_arguments`, `not_exposed` or `application_error`.
    pub code: String,
    /// A message for developers. For `application_error`, it is generic unless the exception
    /// implements `Cognate\Bridge\PublicException`.
    #[serde(default)]
    pub message: String,
    /// The exception class, for `application_error`.
    #[serde(default)]
    pub exception: Option<String>,
    /// The exception class, its parents and its interfaces, when the host sends them (a Go or
    /// Rust package host does), so a caller can match the class as PHP's `catch` would.
    #[serde(default)]
    pub exception_chain: Vec<String>,
    /// The ID under which the PHP app reported the exception (`cognate_trace_id` in its log
    /// context), to find the full error there.
    #[serde(default)]
    pub trace_id: Option<String>,
    /// More detail, such as the validation errors of `validation_failed`.
    #[serde(default)]
    pub details: Option<Value>,
}

impl BridgeError {
    pub(crate) fn config(message: impl Into<String>) -> Self {
        Self::Config(message.into())
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::InvalidResponse(message.into())
    }

    pub(crate) fn refused(status: u16, reason: impl Into<String>) -> Self {
        Self::Refused {
            status,
            reason: reason.into(),
        }
    }

    /// The host's error code, when the host answered with an error.
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Php(error) | Self::Application(error) => Some(&error.code),
            _ => None,
        }
    }

    /// The HTTP status of the host's error answer, when the host answered with an error.
    #[must_use]
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Php(error) | Self::Application(error) => Some(error.status),
            _ => None,
        }
    }

    /// The host's error answer, when it answered with one: refused or failed.
    #[must_use]
    pub fn answer(&self) -> Option<&PhpError> {
        match self {
            Self::Php(error) | Self::Application(error) => Some(error),
            _ => None,
        }
    }

    /// An error answer as its variant: [`BridgeError::Application`] for `application_error`,
    /// [`BridgeError::Php`] for the rest.
    #[must_use]
    pub fn from_answer(error: PhpError) -> Self {
        if error.code == "application_error" {
            Self::Application(Box::new(error))
        } else {
            Self::Php(Box::new(error))
        }
    }

    /// Whether repeating the call might succeed: the call may not have reached PHP, or PHP was
    /// unavailable. The client repeats only idempotent calls, and calls with an
    /// `Idempotency-Key`, on these errors.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Transport(_) => true,
            Self::Timeout { queued, .. } => !queued,
            Self::Php(error) => error.status == 503,
            _ => false,
        }
    }
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Php(error) | Self::Application(error) => {
                write!(f, "the PHP app answered {} `{}`", error.status, error.code)?;
                if !error.message.is_empty() {
                    write!(f, ": {}", error.message)?;
                }
                if let Some(exception) = &error.exception {
                    write!(f, " ({exception})")?;
                }
                if let Some(trace_id) = &error.trace_id {
                    write!(f, " [trace {trace_id}]")?;
                }
                Ok(())
            }
            Self::Transport(message) => write!(f, "the PHP app couldn't be reached: {message}"),
            Self::Timeout {
                after,
                queued: true,
            } => {
                write!(
                    f,
                    "no free bridge connection within {after:?} (raise COGNATE_BRIDGE_MAX_CONCURRENCY?)"
                )
            }
            Self::Timeout {
                after,
                queued: false,
            } => write!(f, "the PHP app didn't answer within {after:?}"),
            Self::InvalidResponse(message) => write!(f, "invalid bridge response: {message}"),
            Self::Decode(message) => write!(
                f,
                "the bridge result doesn't match the generated type: {message}"
            ),
            Self::Config(message) => write!(f, "bridge misconfigured: {message}"),
            Self::SchemaMismatch { expected, actual } => write!(
                f,
                "the PHP app's bridge schema is {actual}, but this app's clients were generated from {expected}; \
                 run `cargo cognate bridge generate` again"
            ),
            Self::Unsupported(operation) => write!(f, "this bridge doesn't support `{operation}`"),
            Self::Refused { status, reason } => {
                write!(f, "the request wasn't forwarded ({status}): {reason}")
            }
            Self::TransactionOpen(call) => write!(
                f,
                "`{call}` touches the host's database, so it isn't sent from inside an open transaction"
            ),
        }
    }
}

impl std::error::Error for BridgeError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_name_the_code_and_the_trace() {
        let error = BridgeError::from_answer(PhpError {
            status: 500,
            code: "application_error".into(),
            message: "The method threw an exception.".into(),
            exception: Some("RuntimeException".into()),
            exception_chain: Vec::new(),
            trace_id: Some("abc".into()),
            details: None,
        });
        assert!(matches!(error, BridgeError::Application(_)));

        assert_eq!(
            error.to_string(),
            "the PHP app answered 500 `application_error`: The method threw an exception. (RuntimeException) [trace abc]"
        );
        assert_eq!(error.code(), Some("application_error"));
        assert!(!error.is_transient());
    }

    #[test]
    fn transient_errors() {
        assert!(BridgeError::Transport("refused".into()).is_transient());
        assert!(
            BridgeError::Timeout {
                after: Duration::from_secs(1),
                queued: false
            }
            .is_transient()
        );
        assert!(
            !BridgeError::Timeout {
                after: Duration::from_secs(1),
                queued: true
            }
            .is_transient()
        );
        assert!(!BridgeError::InvalidResponse("x".into()).is_transient());
    }
}
