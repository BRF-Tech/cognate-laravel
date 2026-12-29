//! `cargo cognate-go generate`: write a Laravel Go app from a Laravel PHP app's facts, with
//! `cargo cognate generate`'s inputs and meaning (Cognate docs/generate.md).

use std::path::PathBuf;
use std::process::ExitCode;

use cognate_gen::{Options, SchemaSource};
use cognate_go_gen::LaravelGo;

const USAGE: &str = "\
Write a Laravel Go app from a Laravel PHP app, by rules (beta)

USAGE:
    cargo cognate-go generate <APP_DIR> --php-facts <FILE> (--database <URL> | --schema <FILE>) [OPTIONS]

APP_DIR is only read (.env files are never opened). The output is a Laravel Go app for
go.laravel.com, plus cognate/report.json: what was generated, what fails closed and why,
and the decisions left to a human (Cognate's report, with this target's gaps).

OPTIONS:
    --php-facts <FILE>     The app's php-facts.json (Cognate's php/bin/cognate-facts)
    --audit <FILE>         The app's audit.json (cargo cognate audit); recognises package code
    --database <URL>       Read the live schema: sqlite:<path>, pgsql:<database> or mysql:<database>
                           (psql or mysql, with DB_HOST, DB_PORT, DB_USERNAME and
                           DB_PASSWORD from the environment)
    --pg-schema <NAME>     A PostgreSQL schema to read; repeat for more [default: public]
    --tenant-database <NAME>
                           With mysql:, the database of one tenant (stancl/tenancy): the
                           tenants' tables are read from it
    --schema <FILE>        Read the schema from a cognate.db-schema/1 file instead
    --out <DIR>            Where to write the app [default: ./cognate-go-generated]
    --name <NAME>          The app's name, for its comments [default: <app>-go]
    --cognate-go-path <DIR>      Take the Go target's Go module (the bridge client) from this path, written into
                           go.mod as a `replace` [default: the published module, at this
                           command's version]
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
    --diff <FILE>          A cognate.diff/1 report (cargo cognate diff) with this app as the
                           candidate: the report then says, per route, whether a recorded request
                           ran it and passed (diff_coverage)
    --all-gaps             List every statement's gap of a body the Go target can't render in the
                           report, not only the first (for measuring which gaps to close first).
                           The generated code is the same: the body still fails closed
    -h, --help             Print this message

Exit codes: 0 written, 1 failed, 2 bad arguments.
Docs: https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/go.md
";

pub fn main(args: &[String]) -> ExitCode {
    let mut app_dir: Option<PathBuf> = None;
    let mut php_facts: Option<PathBuf> = None;
    let mut audit: Option<PathBuf> = None;
    let mut database: Option<String> = None;
    let mut schema_file: Option<PathBuf> = None;
    let mut pg_schemas: Vec<String> = Vec::new();
    let mut tenant_database: Option<String> = None;
    let mut out = PathBuf::from("cognate-go-generated");
    let mut name: Option<String> = None;
    let mut cognate_go_path: Option<String> = None;
    let mut decisions: Option<PathBuf> = None;
    let mut php_session = false;
    let mut untranslated = cognate_gen::Untranslated::default();
    let mut php = None;
    let mut diff: Option<PathBuf> = None;
    let mut all_gaps = false;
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
                "--cognate-go-path" => cognate_go_path = Some(value(flag)?),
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
                "--all-gaps" if inline.is_none() => all_gaps = true,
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
    let mut options = Options {
        app_dir: app_dir.clone(),
        php_facts,
        audit,
        schema,
        package: name,
        cognate: cognate_gen::ir::CognateDep::default(),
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
    let (facts, db) = match cognate_gen::load(&options) {
        Ok(loaded) => loaded,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    if options.package.is_none() {
        options.package = Some(cognate_go_gen::default_name(&facts.app_name()));
    }
    let target = LaravelGo::new(cognate_go_path).with_all_gaps(all_gaps);
    let generated = match cognate_go_gen::generate(&options, facts, db, &target) {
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
