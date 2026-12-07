//! The example's Laravel Rust app: attaches files to the PHP app's posts through
//! spatie/laravel-medialibrary, over the Cognate bridge, and knows who is logged in to the PHP app.
//!
//! `cargo run` serves it; see the example's README for the environment.

use std::process::ExitCode;

fn main() -> ExitCode {
    medialibrary_example::configure().run()
}
