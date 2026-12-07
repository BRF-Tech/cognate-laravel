//! Records the resolved `laravel-rust` version (from the workspace `Cargo.lock`) and the compiler
//! version, so the fixtures say exactly what produced them.

use std::path::Path;
use std::process::Command;

fn main() {
    let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    println!("cargo::rerun-if-changed={}", lock.display());

    let version = std::fs::read_to_string(&lock)
        .ok()
        .and_then(|lock| laravel_rust_version(&lock))
        .unwrap_or_else(|| "unknown".to_owned());
    println!("cargo::rustc-env=COGNATE_COMPAT_LARAVEL_RUST_VERSION={version}");

    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());
    let rustc_version = Command::new(rustc)
        .arg("--version")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map_or_else(
            || "rustc unknown".to_owned(),
            |version| version.trim().to_owned(),
        );
    println!("cargo::rustc-env=COGNATE_COMPAT_RUSTC_VERSION={rustc_version}");
}

/// The version of the `laravel-rust` package in a `Cargo.lock`.
fn laravel_rust_version(lock: &str) -> Option<String> {
    lock.split("[[package]]")
        .find(|package| {
            package
                .lines()
                .any(|line| line.trim() == r#"name = "laravel-rust""#)
        })?
        .lines()
        .find_map(|line| line.trim().strip_prefix("version = "))
        .map(|version| version.trim_matches('"').to_owned())
}
