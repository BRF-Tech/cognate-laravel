//! `cargo cognate diff`: replay a recording against PHP and candidate targets and compare.

use std::path::PathBuf;
use std::process::ExitCode;

use cognate_diff::run::{Candidate, Options, Reset};

pub const USAGE: &str = "\
Replay recorded Laravel requests against two or more targets and compare (pre-alpha)

USAGE:
    cargo cognate diff <RECORDING_DIR> [OPTIONS]

Record first, with the PHP side of this package:
    php vendor/bin/cognate-diff record <APP_DIR> --out <RECORDING_DIR>

Every request starts from the database snapshot recorded right before it ran. The
primary and the secondary are the recorded app copy, started twice; whatever already
differs between them is noise. The candidate is compared with the primary.

OPTIONS:
    --app <DIR>               App copy for the primary and the secondary
                              [default: the copy named in the recording's manifest]
    --candidate-app <DIR>     A copy made with `cognate-diff copy`, started as a PHP target
    --candidate-url <URL>     Any running target instead (see docs/diff.md for the contract)
    --candidate-db <DB>       Its database, reset before and read after each request:
                              a SQLite file (overwritten) or pgsql:cognate_<name>
    --candidate-token <HEX>   Its replay token (X-Cognate-Replay-Token)
    --no-secondary            Skip the noise baseline (no secondary target)
    --config <FILE>           cognate-diff.toml: headers, normalizers, ignore rules, env
    --out <FILE>              Report path [default: <work>/diff.json]
    --work <DIR>              Run directory [default: next to the recording, replay/]
    --reset <WHEN>            request (default) or test
    --php <BINARY>            PHP binary for the PHP targets [default: php]
    --env <KEY=VALUE>         Environment for the PHP targets (repeatable), e.g. DB_HOST
    --only <GLOB>             Only requests whose route (\"POST posts*\") or test matches
    --limit <N>               Only the first N requests
    --quiet                   No progress messages
    -h, --help                Print this message

EXIT CODES:
    0 no differences (or no candidate)   1 differences or errors
    2 bad arguments                      3 the harness failed

Docs: https://github.com/brf-tech/cognate-laravel/blob/main/docs/diff.md
";

pub fn parse(args: &[String]) -> Result<Option<Options>, String> {
    let mut o = Options::default();
    let mut recording: Option<PathBuf> = None;
    let mut candidate_app: Option<PathBuf> = None;
    let mut candidate_url: Option<String> = None;
    let mut candidate_db: Option<String> = None;
    let mut candidate_token: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n, Some(v.to_owned())),
            _ => (arg, None),
        };
        let mut value = || -> Result<String, String> {
            if let Some(v) = inline.clone() {
                return Ok(v);
            }
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match name {
            "-h" | "--help" => return Ok(None),
            "--app" => o.app = Some(PathBuf::from(value()?)),
            "--candidate-app" => candidate_app = Some(PathBuf::from(value()?)),
            "--candidate-url" => candidate_url = Some(value()?),
            "--candidate-db" => candidate_db = Some(value()?),
            "--candidate-token" => candidate_token = Some(value()?),
            "--no-secondary" => o.secondary = false,
            "--config" => o.config = Some(PathBuf::from(value()?)),
            "--out" => o.out = Some(PathBuf::from(value()?)),
            "--work" => o.work = Some(PathBuf::from(value()?)),
            "--reset" => {
                o.reset = match value()?.as_str() {
                    "request" => Reset::Request,
                    "test" => Reset::Test,
                    other => return Err(format!("--reset must be request or test, not {other}")),
                }
            }
            "--php" => o.php = value()?,
            "--env" => {
                let v = value()?;
                let (k, val) = v
                    .split_once('=')
                    .filter(|(k, _)| !k.is_empty())
                    .ok_or_else(|| format!("--env needs KEY=VALUE, got {v}"))?;
                o.env.push((k.to_owned(), val.to_owned()));
            }
            "--only" => o.only.push(value()?),
            "--limit" => {
                let v = value()?;
                o.limit = Some(
                    v.parse()
                        .map_err(|_| format!("--limit needs a number, got {v}"))?,
                );
            }
            "--quiet" => o.progress = false,
            other if other.starts_with('-') => return Err(format!("unknown option {other}")),
            other => {
                if recording.is_some() {
                    return Err(format!("unexpected argument {other}"));
                }
                recording = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }
    o.recording = recording.ok_or("give the recording directory")?;
    o.candidate = match (candidate_app, candidate_url) {
        (Some(_), Some(_)) => {
            return Err("give --candidate-app or --candidate-url, not both".into());
        }
        (Some(dir), None) => {
            if candidate_db.is_some() || candidate_token.is_some() {
                return Err("--candidate-db and --candidate-token go with --candidate-url".into());
            }
            Some(Candidate::App(dir))
        }
        (None, Some(url)) => {
            if !url.starts_with("http://") && !url.starts_with("https://") {
                return Err(format!("--candidate-url must be an http(s) URL, got {url}"));
            }
            Some(Candidate::Url {
                url,
                db: candidate_db,
                token: candidate_token,
            })
        }
        (None, None) => {
            if candidate_db.is_some() || candidate_token.is_some() {
                return Err("--candidate-db and --candidate-token go with --candidate-url".into());
            }
            None
        }
    };
    Ok(Some(o))
}

pub fn main(args: &[String]) -> ExitCode {
    let options = match parse(args) {
        Ok(Some(o)) => o,
        Ok(None) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("error: {e}\n\nRun `cargo cognate diff --help` for the options.");
            return ExitCode::from(2);
        }
    };
    match cognate_diff::run(&options) {
        Ok(report) => {
            print!("{}", cognate_diff::report::summary(&report));
            if report.summary.outcome == "fail" {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(cognate_diff::Error::Config(e)) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(3)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_diff_options() {
        let o = parse(&args(&[
            "rec",
            "--candidate-app",
            "/w/copies/c/app",
            "--env",
            "DB_PORT=55433",
            "--reset=test",
            "--only",
            "POST *",
            "--limit",
            "5",
            "--quiet",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(o.recording, PathBuf::from("rec"));
        assert!(matches!(o.candidate, Some(Candidate::App(_))));
        assert_eq!(o.env, vec![("DB_PORT".to_owned(), "55433".to_owned())]);
        assert_eq!(o.reset, Reset::Test);
        assert_eq!(o.limit, Some(5));
        assert!(!o.progress);
        assert!(o.secondary);
    }

    #[test]
    fn rejects_bad_diff_input() {
        assert!(parse(&args(&[])).is_err());
        assert!(
            parse(&args(&[
                "rec",
                "--candidate-app",
                "a",
                "--candidate-url",
                "http://x"
            ]))
            .is_err()
        );
        assert!(parse(&args(&["rec", "--candidate-url", "ftp://x"])).is_err());
        assert!(parse(&args(&["rec", "--candidate-db", "x.sqlite"])).is_err());
        assert!(parse(&args(&["rec", "--reset", "never"])).is_err());
        assert!(parse(&args(&["rec", "--env", "=1"])).is_err());
        assert!(parse(&args(&["rec", "--bogus"])).is_err());
        assert!(parse(&args(&["--help"])).unwrap().is_none());
    }
}
