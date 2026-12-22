//! The Go target renders Cognate's `ir::App` for one pinned Laravel Go release.

mod errors;
mod handlers;
mod inputs;
pub mod laravel_go;
/// Temporary source compatibility for the previous module path. Use [`laravel_go`].
pub use self::laravel_go as laravel_go_0_2;
mod models;
mod routes;
mod services;
mod views;
