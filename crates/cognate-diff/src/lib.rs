//! Cognate for Laravel: the differential test harness behind `cargo cognate diff`.
//!
//! `php/bin/cognate-diff record` runs a Laravel app's feature tests in an isolated copy and
//! records every HTTP request (with the user it ran as, the app's clock and a database
//! snapshot taken right before it). This crate replays the recording against two or more
//! targets on the same snapshot and compares what they answer and what they write:
//!
//! - `primary`: the PHP app (the reference);
//! - `secondary`: a second instance of the same PHP app, the noise baseline (Diffy's
//!   pattern): a field that already differs between two PHP runs is not a real difference;
//! - `candidate`: anything with an HTTP base URL (another PHP copy, later a Laravel Rust app).
//!
//! Responses are compared by status, selected headers and body (structurally for JSON, as
//! normalized text for HTML); the database by rows inserted, deleted and updated per table.
//! The report is `cognate.diff/1` JSON plus a terminal summary. See `docs/diff.md`.

pub mod compare;
pub mod config;
pub mod db;
pub mod http;
pub mod normalize;
pub mod pg;
pub mod recording;
pub mod report;
pub mod run;
pub mod setup;
pub mod snapshot;
pub mod target;
pub mod time;

pub use run::{Options, run};

/// The report schema.
pub const SCHEMA: &str = "cognate.diff/1";

/// Errors that stop a run before or while targets are replayed.
#[derive(Debug)]
pub enum Error {
    /// The recording can't be read.
    Recording(String),
    /// A configuration or argument problem.
    Config(String),
    /// A target couldn't be started or prepared.
    Target(String),
    /// A database couldn't be restored or read.
    Database(String),
    /// Anything else on disk.
    Io(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Recording(m) => write!(f, "recording: {m}"),
            Error::Config(m) => write!(f, "configuration: {m}"),
            Error::Target(m) => write!(f, "target: {m}"),
            Error::Database(m) => write!(f, "database: {m}"),
            Error::Io(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Database(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn io_error(what: &str, path: &std::path::Path, e: std::io::Error) -> Error {
    Error::Io(format!("{what} {}: {e}", path.display()))
}
