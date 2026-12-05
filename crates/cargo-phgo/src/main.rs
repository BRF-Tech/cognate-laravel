//! `cargo phgo`: Phgo for Laravel's CLI (pre-alpha).

use std::process::ExitCode;

mod generate;

const USAGE: &str = "\
Phgo for Laravel: Laravel PHP -> Laravel Go (pre-alpha)

USAGE:
    cargo phgo <COMMAND> [OPTIONS]

COMMANDS:
    generate    Write a Laravel Go app from a Laravel PHP app, by rules

Run `cargo phgo <COMMAND> --help` for a command's options.
Docs: https://github.com/brf-tech/phgo/blob/main/docs/go.md
";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // As a Cargo subcommand, Cargo passes the subcommand's name first.
    if args.first().map(String::as_str) == Some("phgo") {
        args.remove(0);
    }
    match args.first().map(String::as_str) {
        Some("generate") => generate::main(&args[1..]),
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
