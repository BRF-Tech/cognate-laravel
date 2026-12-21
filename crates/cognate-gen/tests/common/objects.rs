//! PHP passes and keeps its objects by handle: two names of one object see each other's changes,
//! `===` asks whether it is one object, and a subclass's object is one of its parent's. Each
//! route of the fixture handles-app is one case of it, with what PHP answers there recorded on
//! two Laravel versions (`record.php`). A case is translated so that it answers the same
//! (`exact`), or its route isn't complete (`gap`): never a route reported complete that answers
//! something else.

use std::path::Path;

/// What is wrong with the routes of `group`'s cases in a target's `report`, if anything.
pub fn check(
    fixtures: &Path,
    group: &str,
    target: &str,
    report: &serde_json::Value,
) -> Vec<String> {
    let read = |name: &str| -> serde_json::Value {
        let path = fixtures.join("handles-app").join(name);
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
    };
    let cases = read("cases.json");
    let answers = [
        (12, read("answers-laravel-12.json")),
        (13, read("answers-laravel-13.json")),
    ];
    let units = report["units"].as_array().unwrap();
    let mut bad = Vec::new();
    let mut seen = 0;
    for case in cases.as_array().unwrap() {
        if case["group"] != group {
            continue;
        }
        seen += 1;
        let name = format!("{group}/{}", case["case"].as_str().unwrap());
        let what = case["what"].as_str().unwrap();
        let php = answers.each_ref().map(|(major, data)| {
            let answer = data["answers"]
                .get(name.as_str())
                .unwrap_or_else(|| panic!("{name}: missing Laravel {major} response"));
            assert_eq!(
                answer["status"].as_u64(),
                Some(200),
                "{name}: expected HTTP 200 from Laravel {major}"
            );
            answer["body"]
                .as_str()
                .unwrap_or_else(|| panic!("{name}: missing Laravel {major} response body"))
        });
        assert_eq!(php[0], php[1], "{name}: the two Laravel versions differ");
        let id = format!(
            "route:GET|HEAD api/{group}/{{code}}/{}",
            case["case"].as_str().unwrap()
        );
        let route = units
            .iter()
            .find(|u| u["id"] == id.as_str())
            .unwrap_or_else(|| panic!("no unit {id}"));
        let expect = case[target].as_str().or(case["expect"].as_str()).unwrap();
        assert!(["exact", "gap"].contains(&expect), "{name}: {expect}");
        if (route["status"] == "generated") != (expect == "exact") {
            bad.push(format!(
                "{name} ({what}): PHP answers {}; expected {expect}, the route is {} {}",
                php[0], route["status"], route["gaps"],
            ));
        }
    }
    assert!(seen > 0, "no case in {group}");
    bad
}
