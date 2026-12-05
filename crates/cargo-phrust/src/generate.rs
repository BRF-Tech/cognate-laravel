//! `cargo phrust generate`: write a Laravel Rust app from a Laravel PHP app's facts.

use std::path::PathBuf;
use std::process::ExitCode;

use phrust_gen::{Options, SchemaSource};

const USAGE: &str = "\
Write a Laravel Rust app from a Laravel PHP app, by rules (pre-alpha)

USAGE:
    cargo phrust generate <APP_DIR> --php-facts <FILE> (--database <URL> | --schema <FILE>) [OPTIONS]

APP_DIR is only read (.env files are never opened). The output is a Laravel Rust crate for
laravel-rust 0.1.5, plus phrust/report.json: what was generated, what is a stub and why, and
the decisions left to a human.

OPTIONS:
    --php-facts <FILE>     The app's php-facts.json (php/bin/phrust-facts)
    --audit <FILE>         The app's audit.json (cargo phrust audit); recognises package code
    --database <URL>       Read the live schema: sqlite:<path> or pgsql:<database>
                           (PostgreSQL through psql, with DB_HOST, DB_PORT, DB_USERNAME and
                           DB_PASSWORD from the environment)
    --pg-schema <NAME>     A PostgreSQL schema to read; repeat for more [default: public]
    --schema <FILE>        Read the schema from a phrust.db-schema/1 file instead
    --out <DIR>            Where to write the crate [default: ./phrust-generated]
    --name <NAME>          The crate's package name [default: <app>-rust]
    --phrust-path <DIR>    Take the `phrust` crate (the bridge) from this path, written into
                           Cargo.toml as given [default: the git repository]
    --decisions <FILE>     A phrust.decisions/1 file: a human's answers to the report's
                           needs_decision questions, bound to the code they answer
    --diff <FILE>          A phrust.diff/1 report (cargo phrust diff) with this app's generated
                           crate as the candidate: the report then says, per route, whether a
                           recorded request ran it and passed (diff_coverage)
    -h, --help             Print this message

Exit codes: 0 written, 1 failed, 2 bad arguments.
Docs: https://github.com/brf-tech/phrust/blob/main/docs/generate.md
";

pub fn main(args: &[String]) -> ExitCode {
    let mut app_dir = None;
    let mut php_facts = None;
    let mut audit = None;
    let mut database: Option<String> = None;
    let mut schema_file = None;
    let mut pg_schemas: Vec<String> = Vec::new();
    let mut out = PathBuf::from("phrust-generated");
    let mut name = None;
    let mut phrust_path: Option<String> = None;
    let mut decisions: Option<PathBuf> = None;
    let mut diff: Option<PathBuf> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (arg.as_str(), None),
        };
        let mut value = |n: &str| -> Result<String, String> {
            inline
                .clone()
                .or_else(|| iter.next().cloned())
                .ok_or_else(|| format!("{n} needs a value"))
        };
        let result: Result<(), String> = (|| {
            match flag {
                "-h" | "--help" => return Err(String::new()),
                "--php-facts" => php_facts = Some(PathBuf::from(value(flag)?)),
                "--audit" => audit = Some(PathBuf::from(value(flag)?)),
                "--database" => database = Some(value(flag)?),
                "--schema" => schema_file = Some(PathBuf::from(value(flag)?)),
                "--pg-schema" => pg_schemas.push(value(flag)?),
                "--out" => out = PathBuf::from(value(flag)?),
                "--name" => name = Some(value(flag)?),
                "--phrust-path" => phrust_path = Some(value(flag)?),
                "--decisions" => decisions = Some(PathBuf::from(value(flag)?)),
                "--diff" => diff = Some(PathBuf::from(value(flag)?)),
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
            Ok(())
        })();
        if let Err(e) = result {
            if e.is_empty() {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            eprintln!("error: {e}\n");
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    }
    let usage = |e: &str| {
        eprintln!("error: {e}\n");
        eprint!("{USAGE}");
        ExitCode::from(2)
    };
    let Some(app_dir) = app_dir else {
        return usage("missing <APP_DIR>");
    };
    let Some(php_facts) = php_facts else {
        return usage("missing --php-facts");
    };
    let schema = match (database, schema_file) {
        (Some(_), Some(_)) => return usage("give --database or --schema, not both"),
        (None, None) => return usage("missing --database or --schema"),
        (None, Some(f)) => SchemaSource::File(f),
        (Some(url), None) => {
            if let Some(path) = url.strip_prefix("sqlite:") {
                SchemaSource::Sqlite(PathBuf::from(path))
            } else if let Some(db) = url
                .strip_prefix("pgsql:")
                .or_else(|| url.strip_prefix("postgres:"))
            {
                if pg_schemas.is_empty() {
                    pg_schemas.push("public".to_owned());
                }
                SchemaSource::Postgres {
                    database: db.trim_start_matches('/').to_owned(),
                    schemas: pg_schemas.clone(),
                }
            } else {
                return usage("--database takes sqlite:<path> or pgsql:<database>");
            }
        }
    };
    let options = Options {
        app_dir: app_dir.clone(),
        php_facts,
        audit,
        schema,
        package: name,
        phrust: phrust_path
            .map(phrust_gen::ir::PhrustDep::Path)
            .unwrap_or_default(),
        decisions,
        diff,
    };
    eprintln!("Generating from {} ...", app_dir.display());
    let generated = match phrust_gen::generate(&options) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    if let Err(e) = phrust_gen::write(&generated, &app_dir, &out) {
        eprintln!("error: {e}");
        return ExitCode::from(1);
    }
    eprint!("{}", phrust_gen::summary(&generated.report));
    eprintln!(
        "Wrote {} files to {} (report: {}/{})",
        generated.files.len() + 2,
        out.display(),
        out.display(),
        phrust_gen::MARKER
    );
    ExitCode::SUCCESS
}
