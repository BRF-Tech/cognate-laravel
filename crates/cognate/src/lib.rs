//! Cognate for Laravel: call native PHP Composer packages from a Laravel Rust app.
//!
//! Beta. The PHP app keeps running as it is, with the `brf-tech/cognate-laravel`
//! Composer package: classes marked `#[Cognate\Bridge\Expose]` become callable at
//! `POST /_cognate-bridge/call`, over a Unix socket or loopback, signed with a key derived from the
//! `APP_KEY` both apps share. Only plain data crosses: JSON values, enums, dates, and models as
//! `{"type": alias, "id": key}`.
//!
//! - [`PhpBridge`] is what Rust code calls; [`HttpBridge`] implements it over HTTP.
//! - [`PhpBridgeServiceProvider`] registers it, so routes take `Inject<dyn PhpBridge>`.
//! - [`PhpUser`] is the user logged in to the PHP app.
//! - `cargo cognate bridge generate` writes typed clients from the PHP app's schema, including
//!   the adapters `cargo cognate bridge adapters` writes for third-party package calls
//!   (`adapter_call`).
//! - `forward_to_php` sends a whole request to a route a PHP package owns (`http_forward`).
//! - [`PhpBridge::resolve_context`] and [`InContext`] run calls in a PHP context, such as a
//!   stancl/tenancy tenant (`tenant_context`).
//! - [`CallOptions::acting_as`] runs a call as the PHP user; [`CallOptions::attach`] sends a file
//!   with it ([`Upload`]); [`PhpBridge::download_with`] gets a file back ([`Download`]).
//! - [`PhpBridge::call_batch`] runs many small calls in one request.
//! - [`PhpBridge::dispatch`] puts a call on the PHP app's queue; the outcome, and any other
//!   signed callback from PHP, arrives through [`callback_routes`] and [`Callbacks`].
//!
//! The protocol, `cognate.bridge/1`, is described in `docs/bridge.md` and in [`protocol`].
//!
//! Not affiliated with Laravel Holdings Inc. or the Filament project.

mod bridge;
#[cfg(feature = "laravel")]
mod callback;
mod config;
#[cfg(any(feature = "mysql", feature = "postgres"))]
mod database;
mod download;
mod error;
pub mod forward;
pub mod forward_guard;
#[cfg(feature = "laravel")]
mod front;
mod http;
#[cfg(feature = "laravel")]
mod php_version;
pub mod protocol;
#[cfg(feature = "laravel")]
mod provider;
mod queue;
mod transport;
#[cfg(feature = "laravel")]
mod unread;
#[cfg(feature = "laravel")]
mod user;

#[doc(hidden)]
#[path = "private.rs"]
pub mod __private;

pub use bridge::{
    ActingAs, BatchCall, BridgeFuture, CallOptions, Health, InContext, PhpBridge, PhpContext,
    PhpUserData, PreviousUrl, ReplayActAs, SessionAsk, SessionCookie, SessionLogin,
    SessionPassword, SessionSettings, SessionTouched, SessionUser, SessionVisitor, SessionWritten,
    Upload, current_context, with_context, without_context,
};
#[cfg(feature = "laravel")]
pub use callback::{Callback, Callbacks, JOB_CALLBACK, callback_routes};
pub use config::BridgeConfig;
#[cfg(any(feature = "mysql", feature = "postgres"))]
pub use database::{context_connection, using_context_connection};
pub use download::Download;
pub use error::{BridgeError, PhpError};
pub use forward::{
    ForwardClient, ForwardContexts, ForwardReplay, ForwardRequest, ForwardResponse, ForwardRoute,
};
pub use forward::{LIVEWIRE_PREFIX, forward_prefix, livewire_prefix};
#[cfg(feature = "laravel")]
pub use forward::{forward_routes, forward_to_php};
#[cfg(feature = "laravel")]
pub use front::{FrontRoute, FrontRoutes, OwnRoute, look_at_body};
pub use http::{HttpBridge, forwarded_cookies};
#[cfg(feature = "laravel")]
pub use php_version::PhpVersion;
pub use protocol::PROTOCOL;
#[cfg(feature = "laravel")]
pub use provider::{PhpBridgeServiceProvider, php_session_cookie};
pub use queue::{DispatchOptions, Dispatched, JobOutcome};
pub use transport::{BoxError, BridgeBody};
#[cfg(feature = "laravel")]
pub use unread::{Unread, keep_unread};
#[cfg(feature = "laravel")]
pub use user::PhpUser;

/// Crate version, as published.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::VERSION;

    #[test]
    fn version_is_set() {
        assert!(!VERSION.is_empty());
    }
}
