//! Targets render a [`crate::ir::App`]. The Rust target pins one Laravel Rust release.

mod bridge;
pub mod laravel_rust;
/// Not an API: public for the Go target.
#[doc(hidden)]
pub mod marks;
/// Temporary source compatibility for the previous module path. Use [`laravel_rust`].
pub use self::laravel_rust as laravel_rust_0_1;
mod redirect;
mod replay;
mod storage;

use crate::ir::App;

/// One file of the generated crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutFile {
    /// Relative to the crate root, with `/`.
    pub path: String,
    pub contents: String,
}

pub trait Target {
    /// Target identifier recorded in the report.
    fn id(&self) -> &'static str;
    /// The framework release reported by this target.
    fn version(&self) -> &'static str {
        self.laravel_rust()
    }
    /// Legacy implementation hook. Existing targets keep implementing this method
    /// during the transition. Callers should use [`Target::version`].
    fn laravel_rust(&self) -> &'static str;
    fn render(&self, app: &App) -> Vec<OutFile>;
    /// The differences of its responses from PHP's that are there by design (php-session-csrf: the target's
    /// own framework session cookie), each also an `[[ignore]]` in `cognate/cognate-diff.toml`.
    fn known_differences(&self, app: &App) -> Vec<crate::report::KnownDifference> {
        let _ = app;
        Vec::new()
    }
}

/// The target this version of Cognate generates for.
pub fn default_target() -> laravel_rust::LaravelRust {
    laravel_rust::LaravelRust
}
