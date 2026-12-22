//! Targets: the code a [`crate::ir::App`] becomes, pinned to one Laravel Rust release. Only this
//! layer knows Laravel Rust's API; when 1.0 ships, a `laravel_rust_1` target joins this one and
//! the facts, the IR and the report stay as they are.

mod bridge_0_1;
pub mod laravel_rust_0_1;
mod redirect_0_1;
mod replay_0_1;
mod storage_0_1;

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
    /// The exact release the templates were checked against.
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
pub fn default_target() -> laravel_rust_0_1::LaravelRust01 {
    laravel_rust_0_1::LaravelRust01
}
