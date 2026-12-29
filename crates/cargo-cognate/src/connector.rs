//! `cargo cognate connector-table`: the connector's routing table (`cognate.routes/1`,
//! docs/connector.md) from php-facts and the generated apps.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cognate_gen::connector::{self, App, Inputs};
use cognate_gen::sources;

const USAGE: &str = "\
Write the connector's routing table (cognate.routes/1) for the generated apps (preview)

USAGE:
    cargo cognate connector-table --php-facts <FILE> --generated <DIR> [--generated <DIR>] [OPTIONS]

The table lists every route of the PHP app in the order PHP's router tries it, with a Go regular
expression that matches what Laravel matches, and its owner: the generated app whose report says
it generated the route in full, or PHP. With a Rust app and a Go app, the one given first owns the
routes both generated. The table has no addresses, version or signature yet: `cognate-connector
table sign` adds them where APP_KEY is.

It stops when the PHP app has changed since its php-facts were taken, and when an app was generated
from other php-facts.

OPTIONS:
    --php-facts <FILE>     The php-facts.json the apps were generated from
    --generated <DIR>      A generated app (its cognate/report.json, cognate/forward-guard.json and
                           .env.example), of either target; twice for both, the preferred one first
    --app <DIR>            The PHP app, to check that its php-facts are up to date
                           [default: where they were taken, if that is on this machine]
    --placement <FILE>     A cognate.placement/1 file:
                           {\"routes\": {\"<route id>\": \"php\" | \"rust\" | \"go\"}}
    --out <FILE>           Where to write the table [default: the first <DIR>/cognate/routes.json]
    --php-config <FILE>    With two apps: where to write their cognate-bridge.php files as one, for
                           the PHP app's config/cognate-bridge.php
                           [default: cognate-bridge.php beside the table]
    -h, --help             Print this message

Exit codes: 0 written, 1 failed, 2 bad arguments.
Docs: https://github.com/brf-tech/cognate-laravel/blob/main/docs/connector.md
";

pub fn main(args: &[String]) -> ExitCode {
    let mut php_facts: Option<PathBuf> = None;
    let mut generated: Vec<PathBuf> = Vec::new();
    let mut app_dir: Option<PathBuf> = None;
    let mut placement: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut php_config: Option<PathBuf> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (arg.as_str(), None),
        };
        let mut value = || inline.clone().or_else(|| iter.next().cloned());
        let mut app = None;
        let target = match flag {
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--php-facts" => &mut php_facts,
            "--generated" => &mut app,
            "--app" => &mut app_dir,
            "--placement" => &mut placement,
            "--out" => &mut out,
            "--php-config" => &mut php_config,
            other => {
                eprintln!("unknown argument `{other}`\n");
                eprint!("{USAGE}");
                return ExitCode::from(2);
            }
        };
        let Some(v) = value() else {
            eprintln!("{flag} needs a value");
            return ExitCode::from(2);
        };
        *target = Some(PathBuf::from(v));
        generated.extend(app);
    }
    let (Some(php_facts), Some(first)) = (php_facts, generated.first()) else {
        eprintln!("--php-facts and --generated are required\n");
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    let out = out.unwrap_or_else(|| first.join("cognate").join("routes.json"));
    let php_config = php_config.unwrap_or_else(|| out.with_file_name("cognate-bridge.php"));
    let written = run(
        &php_facts,
        app_dir.as_deref(),
        &generated,
        placement.as_deref(),
        &out,
    )
    .and_then(|summary| Ok((summary, join_php_config(&generated, &php_config)?)));
    match written {
        Ok((summary, config)) => {
            println!("{summary}");
            if config {
                println!(
                    "{}: what both apps need in PHP's config/cognate-bridge.php",
                    php_config.display()
                );
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn read_json(path: &Path) -> Result<serde_json::Value, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} isn't JSON: {e}", path.display()))
}

/// The generated app's forwarded prefixes: its `.env.example`'s `COGNATE_BRIDGE_FORWARD`, none
/// when the app doesn't use the bridge.
fn forwarded(generated: &Path) -> Result<Vec<String>, String> {
    let path = generated.join(".env.example");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(Vec::new());
    };
    let mut lines = text
        .lines()
        .filter_map(|l| l.strip_prefix("COGNATE_BRIDGE_FORWARD="));
    let Some(list) = lines.next() else {
        return Ok(Vec::new());
    };
    if lines.next().is_some() {
        return Err(format!(
            "{} sets COGNATE_BRIDGE_FORWARD twice",
            path.display()
        ));
    }
    Ok(list
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Writes the two apps' `cognate/php/cognate-bridge.php` as one file. An app that doesn't use the
/// bridge has none; with one app, its own file is all PHP needs.
fn join_php_config(generated: &[PathBuf], out: &Path) -> Result<bool, String> {
    if generated.len() < 2 {
        return Ok(false);
    }
    let mut all: Option<String> = None;
    for dir in generated {
        let path = dir.join("cognate").join("php").join("cognate-bridge.php");
        if !path.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("can't read {}: {e}", path.display()))?;
        all = Some(match all {
            None => text,
            Some(first) => cognate_gen::bridge_php::merged(&first, &text)
                .map_err(|e| format!("{}: {e}; generate the app again", path.display()))?,
        });
    }
    let Some(text) = all else {
        return Ok(false);
    };
    std::fs::write(out, text).map_err(|e| format!("can't write {}: {e}", out.display()))?;
    Ok(true)
}

fn run(
    php_facts: &Path,
    app_dir: Option<&Path>,
    generated: &[PathBuf],
    placement: Option<&Path>,
    out: &Path,
) -> Result<String, String> {
    let stated = sources::stated(php_facts, app_dir).map_err(|e| e.to_string())?;
    for note in &stated.notes {
        eprintln!("warning: {note}");
    }
    let routes = cognate_gen::facts::load_routes(php_facts).map_err(|e| e.to_string())?;
    let mut read = Vec::new();
    for dir in generated {
        let report = read_json(&dir.join(cognate_gen::MARKER))?;
        let name = connector::owner_of(&report).map_err(|e| format!("{}: {e}", dir.display()))?;
        let from = report["inputs"]["php_facts"]["sources"].as_str();
        if let (Some(from), Some(digest)) = (from, &stated.digest)
            && from != digest
        {
            return Err(format!(
                "{} was generated from php-facts of another state of the app than {}: generate it again",
                dir.display(),
                php_facts.display()
            ));
        }
        let policy = dir.join("cognate").join("forward-guard.json");
        let policy = policy.is_file().then(|| read_json(&policy)).transpose()?;
        read.push((name, report, forwarded(dir)?, policy));
    }
    let apps: Vec<App<'_>> = read
        .iter()
        .map(|(name, report, forward, policy)| App {
            name,
            report,
            forward,
            policy: policy.as_ref(),
        })
        .collect();
    let placement = placement.map(read_json).transpose()?;
    let table = connector::table(&Inputs {
        routes: &routes,
        apps: &apps,
        placement: placement.as_ref(),
    })
    .map_err(|e| e.to_string())?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("can't create {}: {e}", parent.display()))?;
    }
    std::fs::write(out, table.to_json())
        .map_err(|e| format!("can't write {}: {e}", out.display()))?;
    let owned = |name: &str| table.routes.iter().filter(|r| r.owner == name).count();
    let mut owners = String::new();
    for app in &apps {
        owners.push_str(&format!("{} owned by {}, ", owned(app.name), app.name));
    }
    let approx = table.routes.iter().filter(|r| r.approx).count();
    Ok(format!(
        "{}: {} routes, {owners}{} by php ({approx} approximate), {} prefixes",
        out.display(),
        table.routes.len(),
        owned(connector::PHP),
        table.prefixes.len()
    ))
}
