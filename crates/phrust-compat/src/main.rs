//! `phrust-compat generate [DIR]`: write the Laravel Rust fixtures (default
//! `compat/fixtures/rust`) that `compat/php/phrust-compat.php verify` checks.

use std::path::PathBuf;
use std::process::ExitCode;

use phrust_compat::fixtures::fixtures_dir;
use phrust_compat::generate::{LARAVEL_RUST_VERSION, generate};

const USAGE: &str = "\
Phrust for Laravel: compatibility kit (Laravel Rust side)

USAGE:
    phrust-compat generate [DIR]    Write the Laravel Rust fixtures (default: compat/fixtures/rust)
    phrust-compat version           Print the laravel-rust version the kit was built against
";

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.first().map(String::as_str) {
        Some("generate") => {
            let out = args
                .get(1)
                .map_or_else(|| fixtures_dir("rust"), PathBuf::from);
            match generate(&out).await {
                Ok(()) => {
                    println!(
                        "wrote the laravel-rust {LARAVEL_RUST_VERSION} fixtures to {}",
                        out.display()
                    );
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("couldn't write the fixtures: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("version") => {
            println!("laravel-rust {LARAVEL_RUST_VERSION}");
            ExitCode::SUCCESS
        }
        _ => {
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
