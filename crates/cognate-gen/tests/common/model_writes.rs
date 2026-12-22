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
