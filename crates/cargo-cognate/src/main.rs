//! `cargo cognate`: audit and convert Laravel PHP apps to Laravel Rust.
//!
//! Beta: `audit` is a preview (Phase 1); `convert` is a placeholder until Phase 3-4.

use std::path::PathBuf;
use std::process::ExitCode;

use cognate_audit::report::Report;

mod bridge;
mod connector;
mod diff;
mod generate;

const USAGE: &str = "\
Cognate for Laravel (beta)

USAGE:
    cargo cognate <COMMAND>

COMMANDS:
    audit      Report what a Laravel PHP app needs to move to Laravel Rust (preview)
    bridge     Write typed Rust clients for a PHP app's #[Expose] methods (preview)
    connector-table
               Write the connector's routing table for a generated app (preview)
    diff       Replay recorded requests against PHP and candidate targets and compare
    generate   Write a Laravel Rust app from a Laravel PHP app's facts, by rules (beta)
    convert    Convert a Laravel PHP app to Laravel Rust, unit by unit (Phase 3-4)
    version    Print the CLI and framework versions
    help       Print this message

Run `cargo cognate audit --help` for the audit's options.
";

const AUDIT_USAGE: &str = "\
Audit a Laravel PHP app for a move to Laravel Rust (preview)

USAGE:
    cargo cognate audit <APP_DIR> [OPTIONS]

The audit only reads APP_DIR. It never opens .env files and never writes into the app.

OPTIONS:
    --out <DIR>            Where to write the report [default: ./cognate-audit]
    --format <LIST>        html, json or both, comma-separated [default: html,json]
    --php-facts <FILE>     Merge a php-facts.json (types, routes, models) from the PHP side
    --offline              Don't call crates.io; use the seed table and the cache only
    --crates-cache <DIR>   crates.io cache directory [default: ~/.cache/cognate-audit/crates-io]
    -h, --help             Print this message

Docs: https://github.com/brf-tech/cognate-laravel/blob/main/docs/audit.md
";

fn main() -> ExitCode {
    // Cargo runs `cargo-cognate cognate <args>`; plain `cargo-cognate <args>` works too.
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("cognate") {
        args.remove(0);
    }

    match args.first().map(String::as_str) {
        None | Some("help") | Some("-h") | Some("--help") => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some("version") | Some("-V") | Some("--version") => {
            use cognate_gen::target::{Target, default_target};

            let target = default_target();
            println!("cargo-cognate {}", env!("CARGO_PKG_VERSION"));
            println!("{} ({})", target.id(), target.version());
            ExitCode::SUCCESS
        }
        Some("audit") => audit(&args[1..]),
        Some("bridge") => bridge::run(&args[1..]),
        Some("connector-table") => connector::main(&args[1..]),
        Some("diff") => diff::main(&args[1..]),
        Some("generate") => cognate_gen::own_stack::run(|| generate::main(&args[1..]))
            .unwrap_or_else(|e| {
                eprintln!("error: {e}");
                ExitCode::from(1)
            }),
        Some("convert") => {
            eprintln!("`cargo cognate convert` is not implemented yet.");
            eprintln!("Roadmap: https://github.com/brf-tech/cognate-laravel#roadmap");
            ExitCode::from(2)
        }
        Some(other) => {
            eprintln!("unknown command `{other}`\n");
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

struct AuditArgs {
    app_dir: PathBuf,
    out: PathBuf,
    json: bool,
    html: bool,
    php_facts: Option<PathBuf>,
    offline: bool,
    crates_cache: Option<PathBuf>,
}

enum Parsed {
    Run(AuditArgs),
    Help,
}

fn parse_audit(args: &[String]) -> Result<Parsed, String> {
    let mut app_dir = None;
    let mut out = PathBuf::from("cognate-audit");
    let (mut json, mut html) = (true, true);
    let mut php_facts = None;
    let mut offline = false;
    let mut crates_cache = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (arg.as_str(), None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            inline
                .clone()
                .or_else(|| iter.next().cloned())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match flag {
            "-h" | "--help" => return Ok(Parsed::Help),
            "--out" => out = PathBuf::from(value("--out")?),
            "--format" => {
                let list = value("--format")?;
                (json, html) = (false, false);
                for format in list.split(',').map(str::trim).filter(|f| !f.is_empty()) {
                    match format {
                        "json" => json = true,
                        "html" => html = true,
                        other => {
                            return Err(format!(
                                "unknown format `{other}` (use html, json or html,json)"
                            ));
                        }
                    }
                }
                if !json && !html {
                    return Err("--format needs html, json or both".to_owned());
                }
            }
            "--php-facts" => php_facts = Some(PathBuf::from(value("--php-facts")?)),
            "--offline" => offline = true,
            "--crates-cache" => crates_cache = Some(PathBuf::from(value("--crates-cache")?)),
            other if other.starts_with('-') => return Err(format!("unknown option `{other}`")),
            other => {
                if app_dir.is_some() {
                    return Err(format!(
                        "unexpected argument `{other}`: give one app directory"
                    ));
                }
                app_dir = Some(PathBuf::from(other));
            }
        }
    }
    let app_dir = app_dir.ok_or("missing <APP_DIR>")?;
    Ok(Parsed::Run(AuditArgs {
        app_dir,
        out,
        json,
        html,
        php_facts,
        offline,
        crates_cache,
    }))
}

fn audit(args: &[String]) -> ExitCode {
    let args = match parse_audit(args) {
        Ok(Parsed::Run(args)) => args,
        Ok(Parsed::Help) => {
            print!("{AUDIT_USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("error: {error}\n");
            eprint!("{AUDIT_USAGE}");
            return ExitCode::from(2);
        }
    };
    let options = cognate_audit::Options {
        app_dir: args.app_dir.clone(),
        php_facts: args.php_facts.clone(),
        offline: args.offline,
        crates_cache: args.crates_cache.clone(),
        now: None,
    };
    eprintln!("Auditing {} ...", args.app_dir.display());
    if !args.offline {
        eprintln!(
            "Packages the seed table doesn't know are looked up on crates.io (one request per second, cached)."
        );
    }
    let mut report = match cognate_audit::audit(&options) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    // The audit's own numbers come from the source; only what it repeats of the facts is old.
    if let Some(php_facts) = &args.php_facts {
        match cognate_gen::sources::stated(php_facts, Some(&args.app_dir)) {
            Ok(stated) => report.warnings.extend(stated.notes),
            Err(error) => report.warnings.push(error.to_string()),
        }
    }
    let written =
        match cognate_audit::write_outputs(&report, &args.app_dir, &args.out, args.json, args.html)
        {
            Ok(written) => written,
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::from(1);
            }
        };
    print_summary(&report);
    for path in written {
        println!("Wrote {}", path.display());
    }
    ExitCode::SUCCESS
}

fn print_summary(r: &Report) {
    let t = &r.inventory.totals;
    println!(
        "{}: {} files, {} lines without tests ({} test files); {} modules; {} files with parse errors",
        r.app.name,
        t.files - t.test_files,
        t.lines - t.test_lines,
        t.test_files,
        r.inventory.modules.len(),
        t.files_with_parse_errors
    );
    let buckets: Vec<String> = r
        .estimate
        .buckets
        .iter()
        .map(|b| format!("{} {}%", b.bucket, b.lines_pct))
        .collect();
    println!("Estimate (rough, by lines): {}", buckets.join(", "));
    let c = &r.constructs;
    println!(
        "Constructs: raw SQL {}, process {}, dynamic {}, magic methods {}, inline validation {}, form requests {}, lazy loading (estimate) {}, global scopes {}, soft deletes {}, morph {}",
        c.raw_sql.count,
        c.process.count,
        c.dynamic.count,
        c.magic_methods.count,
        c.inline_validation.count,
        c.form_requests.count,
        c.lazy_loading.count,
        c.global_scopes.count,
        c.soft_deletes.count,
        c.morph.count
    );
    let packages: Vec<String> = r
        .packages
        .summary
        .iter()
        .map(|(k, v)| format!("{k} {v}"))
        .collect();
    println!("Direct packages: {}", packages.join(", "));
    for warning in &r.warnings {
        println!("warning: {warning}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_audit_options() {
        let Ok(Parsed::Run(a)) = parse_audit(&args(&[
            "app",
            "--out=out",
            "--format",
            "json",
            "--offline",
            "--php-facts",
            "f.json",
        ])) else {
            panic!("expected a run");
        };
        assert_eq!(a.app_dir, PathBuf::from("app"));
        assert_eq!(a.out, PathBuf::from("out"));
        assert!(a.json && !a.html && a.offline);
        assert_eq!(a.php_facts, Some(PathBuf::from("f.json")));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse_audit(&args(&[])).is_err());
        assert!(parse_audit(&args(&["a", "b"])).is_err());
        assert!(parse_audit(&args(&["a", "--format", "pdf"])).is_err());
        assert!(parse_audit(&args(&["a", "--nope"])).is_err());
        assert!(matches!(parse_audit(&args(&["--help"])), Ok(Parsed::Help)));
    }
}
