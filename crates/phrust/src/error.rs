//! What can go wrong on a bridge call.

use std::fmt;
use std::time::Duration;

use serde_json::Value;

/// A failed bridge call.
///
/// [`BridgeError::Php`] is an answer from the PHP app: the call reached PHP, which refused it
/// (such as `invalid_arguments` or `not_exposed`) or whose method threw (`application_error`).
/// The other variants mean no usable answer arrived.
///
/// In a Laravel Rust app, `?` turns it into a `laravel::Error`; [`PhpBridgeServiceProvider`]
/// gives it the status 502, so a route whose bridge call fails answers `502 Bad Gateway` without
/// showing the PHP side's message.
///
/// [`PhpBridgeServiceProvider`]: crate::PhpBridgeServiceProvider
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum BridgeError {
    /// The PHP app answered with an error. Boxed, so `Result<_, BridgeError>` stays small.
    Php(Box<PhpError>),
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
    /// The bridge is misconfigured, such as a missing `APP_KEY` or an invalid `PHRUST_BRIDGE_URL`.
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
    /// implements `Phrust\Bridge\PublicException`.
    #[serde(default)]
    pub message: String,
    /// The exception class, for `application_error`.
    #[serde(default)]
    pub exception: Option<String>,
    /// The ID under which the PHP app reported the exception (`phrust_trace_id` in its log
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

    /// The PHP error code, when PHP answered with an error.
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Php(error) => Some(&error.code),
            _ => None,
        }
    }

    /// The HTTP status of PHP's error answer, when PHP answered with an error.
    #[must_use]
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Php(error) => Some(error.status),
            _ => None,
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
            Self::Php(error) => {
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
                    "no free bridge connection within {after:?} (raise PHRUST_BRIDGE_MAX_CONCURRENCY?)"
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
                 run `cargo phrust bridge generate` again"
            ),
            Self::Unsupported(operation) => write!(f, "this bridge doesn't support `{operation}`"),
            Self::Refused { status, reason } => {
                write!(f, "the request wasn't forwarded ({status}): {reason}")
            }
        }
    }
}

impl std::error::Error for BridgeError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_name_the_code_and_the_trace() {
        let error = BridgeError::Php(Box::new(PhpError {
            status: 500,
            code: "application_error".into(),
            message: "The method threw an exception.".into(),
            exception: Some("RuntimeException".into()),
            trace_id: Some("abc".into()),
            details: None,
        }));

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
