//! What Eloquent adds to a model's write, or leaves out of it: the timestamps (`stamps`), the
//! parents it touches (`touches`) and the keys mass assignment drops (`fills`). Each route of the
//! fixture writes-app writes one row one way and answers the row, with what PHP answers there
//! recorded on two Laravel versions (`record.php`). A case is translated so that it answers the
//! same (`exact`), or its route isn't complete (`gap`): never a route reported complete that
//! writes something else.

use std::path::{Path, PathBuf};

use serde_json::Value;

fn read(fixtures: &Path, name: &str) -> Value {
    let path = fixtures.join("writes-app").join(name);
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap()
}

/// The route of a case in a report.
fn route<'a>(report: &'a Value, group: &str, case: &str) -> &'a Value {
    let id = format!("route:GET|HEAD api/{group}/{{code}}/{case}");
    report["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == id.as_str())
        .unwrap_or_else(|| panic!("no unit {id}"))
}

/// What is wrong with the routes of `group`'s cases in a target's `report` of the app on Laravel
/// `major`, if anything.
pub fn check(
    fixtures: &Path,
    group: &str,
    target: &str,
    major: u32,
    report: &Value,
) -> Vec<String> {
    let cases = read(fixtures, "cases.json");
    let php = read(fixtures, &format!("answers-laravel-{major}.json"));
    let mut bad = Vec::new();
    let mut seen = 0;
    for case in cases.as_array().unwrap() {
        if case["group"] != group {
            continue;
        }
        seen += 1;
        let (name, what) = (text(case, "case"), text(case, "what"));
        let answer = &php["answers"][format!("{group}/{name}")];
        let expect = case[format!("laravel{major}")]
            .as_str()
            .or(case[target].as_str())
            .or(case["expect"].as_str())
            .unwrap();
        assert!(["exact", "gap"].contains(&expect), "{name}: {expect}");
        assert!(
            expect == "gap" || answer["status"] == 200,
            "{name}: Laravel {major} answers {answer}"
        );
        let route = route(report, group, name);
        if (route["status"] == "generated") != (expect == "exact") {
            bad.push(format!(
                "{name} ({what}): Laravel {major} answers {answer}; expected {expect}, the route is {} {}",
                route["status"], route["gaps"],
            ));
        }
    }
    assert!(seen > 0, "no case in {group}");
    bad
}

/// The app's php-facts, changed by `edit`, in `dir`.
pub fn facts(fixtures: &Path, dir: &Path, edit: impl Fn(&mut Value)) -> PathBuf {
    let mut facts = read(fixtures, "php-facts.json");
    edit(&mut facts);
    let path = dir.join("php-facts.json");
    std::fs::write(&path, facts.to_string()).unwrap();
    path
}

/// The Laravel version in php-facts.
pub fn laravel(facts: &mut Value, version: &str) {
    let held = facts
        .pointer_mut("/generator/laravel")
        .expect("the facts' Laravel version");
    *held = version.into();
}

/// What is wrong when a dropped key may throw or be filled: the app's switches aren't known, it is
/// strict, or its code turns the guards off. A case whose key PHP drops without a word (it throws
/// under `preventSilentlyDiscardingAttributes()`) isn't translated then; every other case is as
/// before. `report` generates the app at its second argument with the facts at its first.
pub fn check_drops(
    fixtures: &Path,
    target: &str,
    report: impl Fn(&Path, &Path) -> Value,
) -> Vec<String> {
    let cases = read(fixtures, "cases.json");
    let php = read(fixtures, "answers-laravel-13.json");
    let source = fixtures.join("writes-app/app");
    let call = |code: &str| {
        Some(format!(
            "<?php\n\nnamespace App\\Support;\n\nuse Illuminate\\Database\\Eloquent\\Model;\n\nclass Loose\n{{\n    public static function run(\\Closure $write): mixed\n    {{\n        {code}\n    }}\n}}\n"
        ))
    };
    let switches = |unguarded: bool, strict: bool| {
        Some(serde_json::json!({"unguarded": unguarded, "prevents_silent_discards": strict}))
    };
    let mut bad = Vec::new();
    for (mode, held, code) in [
        ("facts without the switches", None, None),
        ("a strict app", switches(false, true), None),
        (
            "code that lifts the guards for a while",
            switches(false, false),
            call("return Model::unguarded($write);"),
        ),
        (
            "code that lifts the guards",
            switches(false, false),
            call("Model::unguard(); return $write();"),
        ),
        (
            "code that makes models strict",
            switches(false, false),
            call("Model::shouldBeStrict(); return $write();"),
        ),
        (
            "code that puts the guards back",
            switches(true, false),
            call("Model::reguard(); return $write();"),
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        copy(&source, &app);
        if let Some(code) = code {
            std::fs::write(app.join("app/Support/Loose.php"), code).unwrap();
        }
        let facts = facts(fixtures, dir.path(), |f| {
            let laravel = f["laravel"].as_object_mut().unwrap();
            laravel.remove("mass_assignment");
            if let Some(held) = &held {
                laravel.insert("mass_assignment".to_owned(), held.clone());
            }
        });
        let report = report(&facts, &app);
        let mut dropped = 0;
        for case in cases.as_array().unwrap() {
            if case["group"] != "fills" {
                continue;
            }
            let name = text(case, "case");
            let key = format!("fills/{name}");
            let drops =
                php["answers"][&key]["status"] == 200 && php["strict"][&key]["status"] != 200;
            let expect = case[target].as_str().or(case["expect"].as_str()).unwrap();
            dropped += usize::from(drops && expect == "exact");
            let exact = expect == "exact" && !drops;
            let route = route(&report, "fills", name);
            if (route["status"] == "generated") != exact {
                bad.push(format!(
                    "{mode}: {name}: the route is {} {}",
                    route["status"], route["gaps"]
                ));
            }
        }
        assert!(dropped > 5, "{dropped} cases drop a key");
    }
    bad
}

/// The model events PHP fires on the way of an `exact` case's write: those it always fires, and
/// those another run of the same code fires (a `firstOrNew()` that finds a row, say).
fn fired(case: &str) -> (&'static [&'static str], &'static [&'static str]) {
    let is = |ends: &[&str]| ends.iter().any(|e| case.ends_with(e));
    if is(&["Forced", "Mass"]) {
        (&[], &[])
    } else if is(&["Increment"]) {
        (&["updating"], &[])
    } else if is(&["Update", "UpdateArray", "Save", "Set"]) {
        (&["saving", "updating"], &[])
    } else if is(&["Upserted"]) {
        (&["saving", "updating"], &["creating"])
    } else if is(&["New", "Inserted"]) {
        (&["saving", "creating"], &["updating"])
    } else if is(&["Create", "Array", "Kept", "Local", "Keyed"]) {
        (&["saving", "creating"], &[])
    } else {
        panic!("{case}: which events does its write fire?")
    }
}

/// What is wrong when PHP runs a listener on the models' events: a write whose stamps, parents and
/// keys are known still isn't translated when it fires one. The writes that fire none (a query's
/// `update()`, `saveQuietly()`) are as before, and without the listeners in php-facts no model is
/// translated at all. `report` generates the app with the facts at its argument.
pub fn check_listeners(
    fixtures: &Path,
    target: &str,
    report: impl Fn(&Path) -> Value,
) -> Vec<String> {
    let cases = read(fixtures, "cases.json");
    let mut bad = Vec::new();
    for (mode, event, why) in [
        ("a listener", "saving", "`Stamped`'s `saving` event"),
        ("a listener", "creating", "`Stamped`'s `creating` event"),
        ("a listener", "updating", "`Stamped`'s `updating` event"),
        ("a wildcard", "saving", "`Stamped`'s `saving` event"),
        ("facts without the listeners", "", "collect the facts again"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let facts = facts(fixtures, dir.path(), |f| {
            if mode == "a wildcard" {
                f["laravel"]["events"]["wildcards"] =
                    serde_json::json!([format!("eloquent.{event}: *")]);
                return;
            }
            for m in f["laravel"]["models"].as_array_mut().unwrap() {
                let raw = m["raw"].as_object_mut().unwrap();
                if event.is_empty() {
                    raw.remove("observers");
                } else {
                    raw["observers"] =
                        serde_json::json!([{"event": event, "observer": ["Closure"]}]);
                }
            }
        });
        let report = report(&facts);
        if !report.to_string().contains(why) {
            bad.push(format!("{mode} {event}: the report doesn't say {why:?}"));
        }
        let (mut kept, mut open) = (0, 0);
        for case in cases.as_array().unwrap() {
            let (group, name) = (text(case, "group"), text(case, "case"));
            let expect = case[target].as_str().or(case["expect"].as_str()).unwrap();
            let route = route(&report, group, name);
            let exact = expect == "exact" && !event.is_empty() && {
                let (always, sometimes) = fired(name);
                if sometimes.contains(&event) {
                    continue;
                }
                !always.contains(&event)
            };
            kept += usize::from(expect == "exact" && !exact);
            open += usize::from(exact);
            if (route["status"] == "generated") != exact {
                bad.push(format!(
                    "{mode} {event}: {name}: the route is {} {}",
                    route["status"], route["gaps"]
                ));
            }
        }
        assert!(kept > 5, "{mode} {event}: {kept} writes fire it");
        assert!(event.is_empty() || open > 3, "{mode} {event}: {open} don't");
    }
    bad
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (path, to) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            copy(&path, &to);
        } else {
            std::fs::copy(&path, &to).unwrap();
        }
    }
}
