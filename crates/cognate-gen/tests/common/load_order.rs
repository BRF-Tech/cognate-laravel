//! The relations on a model's JSON, in the order PHP loaded them, and the code whose order isn't
//! known: a 501 naming it.

use std::path::Path;

use cognate_gen::Generated;
use cognate_gen::report::Status;
use serde_json::{Value, json};

use crate::framework_routes::route;
use crate::route_middleware::copy;

const CLASS: &str = "App\\Http\\Controllers\\FleetController";
const VARIES: Option<&str> = Some("in an order that varies");
const ONE: &str = "private function shown(Barge $of): JsonResponse\n{\nreturn response()->json(['barge' => $of]);\n}";

/// What it is, a method beside the handler, the handler's body, and the gap of one that isn't
/// translated.
type Case = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
);

const CASES: &[Case] = &[
    (
        "as the class declares them",
        "",
        "$barge->load('anchors', 'moorings');\nreturn $barge;",
        None,
    ),
    (
        "the other way round",
        "",
        "$barge->load('moorings', 'anchors');\nreturn $barge;",
        None,
    ),
    (
        "under a condition",
        "",
        "if ($barge->name === 'rope') {\n$barge->load('anchors');\n}\nreturn $barge;",
        Some("a relation PHP loaded on it"),
    ),
    (
        "passed on as declared",
        ONE,
        "$barge->load('anchors', 'moorings');\nreturn $this->shown($barge);",
        None,
    ),
    (
        "passed on the other way round",
        ONE,
        "$barge->load('moorings', 'anchors');\nreturn $this->shown($barge);",
        VARIES,
    ),
];

/// `generate` takes the app and its php-facts.
pub fn check(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path) {
    let facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    let mut wrong = Vec::new();
    for (what, beside, body, why) in CASES {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("app");
        copy(app, &to);
        std::fs::write(
            to.join("app/Http/Controllers/FleetController.php"),
            format!(
                "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Models\\Barge;\nuse Illuminate\\Http\\JsonResponse;\n\nclass FleetController\n{{\n    public function show(Barge $barge)\n    {{\n{body}\n    }}\n{beside}\n}}\n"
            ),
        )
        .unwrap();
        let mut facts = facts.clone();
        let bind = "Illuminate\\Routing\\Middleware\\SubstituteBindings";
        let mut show = route(
            "fleet/{barge}",
            &format!("{CLASS}@show"),
            &[bind],
            json!([]),
        );
        show["bindings"] = json!([{
            "parameter": "barge", "variable": "barge", "class": "App\\Models\\Barge",
            "field_from": "model", "eloquent": true, "field": "id",
            "route_key_by": "Illuminate\\Database\\Eloquent\\Model", "resolver_by": {},
            "scoped": false, "trashed": false,
        }]);
        facts["laravel"]["routes"]
            .as_array_mut()
            .unwrap()
            .push(show);
        let facts_file = dir.path().join("php-facts.json");
        std::fs::write(&facts_file, facts.to_string()).unwrap();
        let got = generate(&to, &facts_file);
        let id = format!("handler:{CLASS}@show");
        let unit = got
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .unwrap_or_else(|| panic!("{what}: no {id}"));
        let right = match why {
            None => unit.status == Status::Generated,
            Some(why) => {
                unit.status != Status::Generated
                    && unit.gaps.iter().any(|g| g.construct.contains(why))
            }
        };
        if !right {
            wrong.push(format!("{what}: {:?} {:?}", unit.status, unit.gaps));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
