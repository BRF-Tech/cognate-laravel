//! `cargo cognate-go`: Cognate for Laravel (Go target)'s CLI (pre-alpha).

use std::process::ExitCode;

mod generate;

const USAGE: &str = "\
Cognate for Laravel (Go target): Laravel PHP -> Laravel Go (pre-alpha)

USAGE:
    cargo cognate-go <COMMAND> [OPTIONS]

COMMANDS:
    generate    Write a Laravel Go app from a Laravel PHP app, by rules
    version     Print the CLI and framework versions

Run `cargo cognate-go <COMMAND> --help` for a command's options.
Docs: https://github.com/brf-tech/cognate-laravel/blob/main/docs/go.md
";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // As a Cargo subcommand, Cargo passes the subcommand's name first.
    if args.first().map(String::as_str) == Some("cognate-go") {
        args.remove(0);
    }
    match args.first().map(String::as_str) {
        Some("generate") => cognate_gen::own_stack::run(|| generate::main(&args[1..]))
            .unwrap_or_else(|e| {
                eprintln!("error: {e}");
                ExitCode::from(1)
            }),
        Some("version" | "-V" | "--version") => {
            use cognate_gen::target::Target;

            let target = cognate_go_gen::LaravelGo::default();
            println!("cargo-cognate-go {}", env!("CARGO_PKG_VERSION"));
            println!("{} ({})", target.id(), target.version());
            ExitCode::SUCCESS
        }
        Some("-h" | "--help") | None => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("error: unknown command `{other}`\n");
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
