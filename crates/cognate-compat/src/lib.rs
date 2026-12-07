//! Laravel PHP <-> Laravel Rust compatibility kit.
//!
//! Answers one question with tests instead of guesses: can a Laravel PHP app and a Laravel Rust
//! app share the same `APP_KEY` and the same stores? Each side produces fixtures with its own
//! framework code and the other side consumes them:
//!
//! - **Laravel PHP produces, Laravel Rust consumes:** `compat/php/cognate-compat.php generate`
//!   writes `compat/fixtures/php/`, and this crate's tests (`tests/php_fixtures.rs`) decrypt,
//!   verify and load them with Laravel Rust.
//! - **Laravel Rust produces, Laravel PHP consumes:** `cargo run -p cognate-compat -- generate`
//!   writes `compat/fixtures/rust/` with Laravel Rust ([`generate`]), and
//!   `compat/php/cognate-compat.php verify` checks them with Laravel PHP.
//!
//! Areas: `encryptString` / `encrypt_string` (all four ciphers, `APP_PREVIOUS_KEYS` rotation),
//! `encrypt` (PHP `serialize` vs JSON), encrypted cookies, bcrypt hashes, and `file` session
//! records. Tests assert today's behaviour, compatible or not, so an upstream change fails a test
//! and the documented result (`docs/compat.md`) gets updated with it.
//!
//! Laravel Rust is called through its public API only: `laravel::crypt`, `laravel::hash`, and a
//! small application ([`app`]) whose `web` middleware group encrypts cookies and stores sessions.

pub mod app;
pub mod fixtures;
pub mod generate;

/// The areas the kit covers, in the order they are tested.
pub const AREAS: [&str; 4] = ["encryption", "cookies", "bcrypt", "sessions"];

#[cfg(test)]
mod tests {
    use super::AREAS;

    #[test]
    fn areas_are_listed() {
        assert_eq!(AREAS.len(), 4);
    }
}
