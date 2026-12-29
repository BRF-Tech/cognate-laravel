//! `cargo cognate generate`: write a Laravel Rust app from a Laravel PHP app's facts.

use std::path::PathBuf;
use std::process::ExitCode;

use cognate_gen::{Options, SchemaSource};

const USAGE: &str = "\
Write a Laravel Rust app from a Laravel PHP app, by rules (beta)

USAGE:
    cargo cognate generate <APP_DIR> --php-facts <FILE> (--database <URL> | --schema <FILE>) [OPTIONS]

APP_DIR is only read (.env files are never opened). The output is a Laravel Rust crate for
laravel-rust, plus cognate/report.json: what was generated, what is a stub and why, and
the decisions left to a human.

OPTIONS:
    --php-facts <FILE>     The app's php-facts.json (php/bin/cognate-facts)
    --audit <FILE>         The app's audit.json (cargo cognate audit); recognises package code
    --database <URL>       Read the live schema: sqlite:<path>, pgsql:<database> or mysql:<database>
                           (psql or mysql, with DB_HOST, DB_PORT, DB_USERNAME and
                           DB_PASSWORD from the environment)
    --pg-schema <NAME>     A PostgreSQL schema to read; repeat for more [default: public]
    --tenant-database <NAME>
                           With mysql:, the database of one tenant (stancl/tenancy): the
                           tenants' tables are read from it
    --schema <FILE>        Read the schema from a cognate.db-schema/1 file instead
    --out <DIR>            Where to write the crate [default: ./cognate-generated]
    --name <NAME>          The crate's package name [default: <app>-rust]
    --cognate-path <DIR>    Take the `cognate` crate (the bridge) from this path, written into
                           Cargo.toml as given [default: crates.io, at this command's version]
    --session php          Keep PHP's session on the web routes through the bridge, for an app
                           whose other pages stay in PHP: PHP logs in and out, and the
                           generated GET pages read who is logged in
    --untranslated <php|501>
                           Who answers a route whose code may answer 501: PHP, through the
                           bridge, or the generated app with the 501, for an app that runs
                           without PHP [default: php]
    --php <8.x>            The PHP version the PHP app runs. The generated code then does what
                           that version does, where the versions composer.json admits differ;
                           PHP answers those routes until it says that it runs it
    --decisions <FILE>     A cognate.decisions/1 file: a human's answers to the report's
                           needs_decision questions, bound to the code they answer
    --diff <FILE>          A cognate.diff/1 report (cargo cognate diff) with this app's generated
                           crate as the candidate: the report then says, per route, whether a
                           recorded request ran it and passed (diff_coverage)
    -h, --help             Print this message

Exit codes: 0 written, 1 failed, 2 bad arguments.
Docs: https://github.com/brf-tech/cognate-laravel/blob/main/docs/generate.md
";

pub fn main(args: &[String]) -> ExitCode {
    let mut app_dir = None;
    let mut php_facts = None;
    let mut audit = None;
    let mut database: Option<String> = None;
    let mut schema_file = None;
    let mut pg_schemas: Vec<String> = Vec::new();
    let mut tenant_database: Option<String> = None;
    let mut out = PathBuf::from("cognate-generated");
    let mut name = None;
    let mut cognate_path: Option<String> = None;
    let mut decisions: Option<PathBuf> = None;
    let mut php_session = false;
    let mut untranslated = cognate_gen::Untranslated::default();
    let mut php = None;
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
                "--tenant-database" => {
                    if tenant_database.replace(value(flag)?).is_some() {
                        return Err("give one --tenant-database".to_owned());
                    }
                }
                "--out" => out = PathBuf::from(value(flag)?),
                "--name" => name = Some(value(flag)?),
                "--cognate-path" => cognate_path = Some(value(flag)?),
                "--session" => match value(flag)?.as_str() {
                    "php" => php_session = true,
                    other => return Err(format!("--session takes `php`, not `{other}`")),
                },
                "--untranslated" => {
                    untranslated = cognate_gen::Untranslated::from_option(&value(flag)?)?;
                }
                "--php" => php = Some(cognate_gen::php_range::from_option(&value(flag)?)?),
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
            } else if let Some(db) = url.strip_prefix("mysql:") {
                if !pg_schemas.is_empty() {
                    return usage("--pg-schema is not supported with mysql:");
                }
                SchemaSource::MySql {
                    database: db.to_owned(),
                    tenant: tenant_database.take(),
                }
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
                return usage(
                    "--database takes sqlite:<path>, pgsql:<database> or mysql:<database>",
                );
            }
        }
    };
    if tenant_database.is_some() {
        return usage("--tenant-database needs --database mysql:<database>");
    }
    let options = Options {
        app_dir: app_dir.clone(),
        php_facts,
        audit,
        schema,
        package: name,
        cognate: cognate_path
            .map(cognate_gen::ir::CognateDep::Path)
            .unwrap_or_default(),
        decisions,
        php_session,
        diff,
        untranslated,
        php,
    };
    eprintln!("Generating from {} ...", app_dir.display());
    if let Ok(Some(unknown)) = cognate_gen::sources::unknown(&options.php_facts) {
        eprintln!("warning: {unknown}");
    }
    let generated = match cognate_gen::generate(&options) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    if let Err(e) = cognate_gen::write(&generated, &app_dir, &out) {
        eprintln!("error: {e}");
        return ExitCode::from(1);
    }
    eprint!("{}", cognate_gen::summary(&generated.report));
    eprintln!(
        "Wrote {} files to {} (report: {}/{})",
        generated.files.len() + 2,
        out.display(),
        out.display(),
        cognate_gen::MARKER
    );
    ExitCode::SUCCESS
}
