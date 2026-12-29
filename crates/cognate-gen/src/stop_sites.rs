//! Every place in the two runtimes that answers 501, and what sees to it that PHP answers instead
//! (`stop_sites.txt`: target, file, function, places in it, class). A new place without a line
//! fails the test.
//!
//! The app keeps a request until its code is through (`php_routes.rs`), so a stop costs PHP's
//! answer only after something that can't be taken back. The classes say how such a route is found:
//!
//! - `op`, `late:<op>`: the operation has a reason in `late::why`, by the function's own name or the
//!   one that calls it. The test has the walk of `effects.rs` name it after an effect, and the
//!   same for `also`, `view` and `http`.
//! - `also:<text>`: `sifted::also`, the service analysis or `open_stops.rs` names it so; `|` parts
//!   the texts of a place with more than one reason.
//! - `rows`, `view`, `service`, `http`, `login`: the analysis counts the read, the view, the service,
//!   the HTTP client or the login itself.
//! - `judged`: the look at the request asks the same rules before the route's code.
//! - `asked`: the queue's connection is checked before the route's code.
//! - `before`, `session`: it runs before the route's code, or keeps PHP's session unsaved.
//! - `start`: it keeps the app from starting, or is never reached.
//! - `raise`: it makes the 501 of another place.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use crate::ir::{Driver, FieldType};

const SITES: &str = include_str!("stop_sites.txt");

static STOP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\bnot_translated\(|\bNotTranslatedHere\(|\bNotTranslated\(|\bstop_request\(|(^|[^\w.])stop\("|::NOT_IMPLEMENTED|StatusNotImplemented"#).unwrap()
});
static FUNCTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\s*(?:pub(?:\([^)]*\))? )?(?:const )?(?:async )?fn (\w+)|^func (?:\([^)]*\) )?(\w+)",
    )
    .unwrap()
});

fn files(dir: &Path, under: &str, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = format!("{under}{}", path.file_name().unwrap().to_str().unwrap());
        if path.is_dir() {
            files(&path, &format!("{name}/"), out);
        } else if [".rs", ".go", ".inc"].iter().any(|e| name.ends_with(e))
            && !name.ends_with("_test.go")
            && !name.ends_with("_tests.rs")
        {
            out.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
}

fn found() -> BTreeMap<String, usize> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut out = BTreeMap::new();
    for (target, dir) in [
        ("rust", "cognate-gen/templates/laravel-rust"),
        ("go", "cognate-go-gen/templates/laravel-go"),
    ] {
        let mut all = Vec::new();
        files(&crates.join(dir), "", &mut all);
        assert!(all.len() > 30, "{dir}");
        for (file, text) in all {
            let mut function = "-".to_owned();
            for line in text.lines() {
                let start = line.trim_start();
                if start.starts_with("#[cfg(test)]") || start.starts_with("mod tests") {
                    break;
                }
                if let Some(c) = FUNCTION.captures(line) {
                    function = c.get(1).or(c.get(2)).unwrap().as_str().to_owned();
                    let own = ["not_translated", "NotTranslated", "NotTranslatedHere"];
                    if own.contains(&function.as_str()) || function == "stop_request" {
                        continue;
                    }
                }
                if start.starts_with("//") {
                    continue;
                }
                let places = STOP.find_iter(line).count();
                if places > 0 {
                    *out.entry(format!("{target} {file} {function}"))
                        .or_default() += places;
                }
            }
        }
    }
    out
}

/// `BindOptInt` as the operation is called.
fn snake(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() && out.chars().last().is_some_and(|p| p.is_ascii_lowercase()) {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

#[test]
fn every_place_that_answers_501_is_accounted_for() {
    let ops: Vec<String> = SITES
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(5, ' ').skip(2);
            let (function, class) = (parts.next()?, parts.nth(1)?);
            match class.split_once(':') {
                Some(("late", of)) => Some(of.to_owned()),
                _ => (class == "op").then(|| snake(function)),
            }
        })
        .chain(["input_integer".to_owned()])
        .collect();
    let mut counted = crate::effects::counted(&ops);
    for driver in [Driver::Postgres, Driver::Sqlite, Driver::MySql] {
        for ty in [
            FieldType::Json,
            FieldType::Decimal,
            FieldType::F64,
            FieldType::Date,
        ] {
            counted.extend(crate::open_stops::column(driver, &ty).map(str::to_owned));
        }
    }
    let named = |text: &str| counted.iter().any(|why| why.contains(text));
    let op = |op: &str| crate::late::why(op).is_some_and(named);
    let mut listed = BTreeMap::new();
    for line in SITES.lines() {
        let mut parts = line.splitn(5, ' ');
        let [target, file, function, places, class] =
            std::array::from_fn(|_| parts.next().unwrap_or_else(|| panic!("{line}")));
        let (kind, of) = class.split_once(':').unwrap_or((class, ""));
        let fits = match kind {
            "op" => op(&snake(function)),
            "late" => op(of),
            "also" => of.split('|').all(named),
            "view" => of.is_empty() && named("the view `a.view`"),
            "http" => of.is_empty() && named("the HTTP client"),
            "rows" | "service" | "login" | "judged" | "asked" | "before" | "session" | "start"
            | "raise" => of.is_empty(),
            _ => false,
        };
        assert!(fits, "nothing counts it as the list says: {line}");
        let key = format!("{target} {file} {function}");
        let twice = listed.insert(key, places.parse::<usize>().unwrap());
        assert!(twice.is_none(), "listed twice: {line}");
    }
    assert_eq!(
        found(),
        listed,
        "left: the templates, right: stop_sites.txt"
    );
}
