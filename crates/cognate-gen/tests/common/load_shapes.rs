//! `load()` and `loadMissing()` in a handler, a method beside it and an action: PHP keeps what they
//! load on the object. Where the generated code can't follow that, the handler answers 501 naming it.

use std::path::Path;

use cognate_gen::Generated;
use cognate_gen::report::Status;
use serde_json::{Value, json};

use crate::framework_routes::route;
use crate::route_middleware::copy;

const CLASS: &str = "App\\Http\\Controllers\\FleetController";

/// What it is, a method beside the handler, the handler's body, what the action does first (none:
/// no action), and the gap of a handler that isn't translated.
type Case = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
);

const CASES: &[Case] = &[
    (
        "in a method, whole relations",
        "private function seen(Barge $of): int\n{\n$of->loadMissing('anchors.barge', 'moorings');\nreturn $of->anchors->count();\n}",
        "return response()->json(['n' => $this->seen($barge)]);",
        "",
        None,
    ),
    (
        "in a method, a condition",
        "private function seen(Barge $of): int\n{\n$of->load(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn $of->anchors->count();\n}",
        "return response()->json(['n' => $this->seen($barge)]);",
        "",
        Some("load() with a constraint"),
    ),
    (
        "in a method, a condition where missing",
        "private function seen(Barge $of): int\n{\n$of->loadMissing(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn $of->anchors->count();\n}",
        "return response()->json(['n' => $this->seen($barge)]);",
        "",
        Some("load() with a constraint"),
    ),
    (
        "in a method, names from a call",
        "private function seen(Barge $of): int\n{\n$of->load($this->with());\nreturn $of->anchors->count();\n}\nprivate function with(): array\n{\nreturn ['anchors' => fn ($q) => $q->where('name', '!=', 'bow')];\n}",
        "return response()->json(['n' => $this->seen($barge)]);",
        "",
        Some("load() of something other than whole relations by name"),
    ),
    (
        "in a method, some columns",
        "private function seen(Barge $of): int\n{\n$of->load('anchors:id,barge_id');\nreturn $of->anchors->count();\n}",
        "return response()->json(['n' => $this->seen($barge)]);",
        "",
        Some("load() of something other than whole relations by name"),
    ),
    (
        "in an action, whole relations",
        "",
        "return response()->json(['n' => app(CountAnchors::class)->handle($barge)]);",
        "$of->load('anchors');",
        None,
    ),
    (
        "in an action, a condition",
        "",
        "return response()->json(['n' => app(CountAnchors::class)->handle($barge)]);",
        "$of->loadMissing(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);",
        Some("load() with a constraint"),
    ),
    (
        "in the handler, a condition",
        "",
        "$barge->load(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn response()->json(['n' => $barge->anchors->count()]);",
        "",
        None,
    ),
    (
        "read by a method after it",
        "private function seen(Barge $of): int\n{\n\nreturn $of->anchors->count();\n}",
        "$barge->load(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn response()->json(['n' => $this->seen($barge)]);",
        "",
        Some("read in a method the model is passed to"),
    ),
    (
        "read by an action after it",
        "",
        "$barge->load(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn response()->json(['n' => app(CountAnchors::class)->handle($barge)]);",
        " ",
        Some("read in a method the model is passed to"),
    ),
    (
        "under another name",
        "",
        "$same = $barge;\n$same->load(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn response()->json(['n' => $barge->anchors->count()]);",
        "",
        Some("on a model with two names"),
    ),
    (
        "missing, after a read",
        "",
        "$n = $barge->anchors->count();\n$barge->loadMissing(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn response()->json(['n' => [$n, $barge->anchors->count()]]);",
        "",
        Some("read or loaded before"),
    ),
    (
        "missing, after a method's read",
        "private function seen(Barge $of): int\n{\n\nreturn $of->anchors->count();\n}",
        "$n = $this->seen($barge);\n$barge->loadMissing(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn response()->json(['n' => [$n, $barge->anchors->count()]]);",
        "",
        Some("read or loaded before"),
    ),
    (
        "again, after a read",
        "",
        "$n = $barge->anchors->count();\n$barge->load(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn response()->json(['n' => [$n, $barge->anchors->count()]]);",
        "",
        None,
    ),
    (
        "missing, after a load",
        "",
        "$barge->load('anchors');\n$barge->loadMissing(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn response()->json(['n' => $barge->anchors->count()]);",
        "",
        None,
    ),
    (
        "through one with a condition",
        "",
        "$barge->load(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\n$barge->loadMissing('anchors.barge');\nreturn response()->json(['n' => $barge->anchors->count()]);",
        "",
        Some("through a relation loaded with a constraint"),
    ),
    (
        "missing, after a load, the model itself shown",
        "",
        "$barge->load('anchors');\n$barge->loadMissing(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn $barge;",
        "",
        None,
    ),
    (
        "again, after a load, the model itself shown",
        "",
        "$barge->load('anchors');\n$barge->load(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn $barge;",
        "",
        Some("load() of a relation loaded before"),
    ),
    (
        "missing, under one that is loaded, the model itself shown",
        "",
        "$barge->load('anchors');\n$barge->loadMissing(['anchors.barge' => fn ($q) => $q->where('name', 'x')]);\nreturn $barge;",
        "",
        Some("read or loaded before"),
    ),
    (
        "whole, after one with a condition, the model itself shown",
        "",
        "$barge->loadMissing(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\n$barge->loadMissing('anchors');\nreturn $barge;",
        "",
        None,
    ),
    (
        "missing, loaded in one branch only",
        "",
        "if ($barge->id > 7) {\n$barge = Barge::with('anchors')->findOrFail(7);\n}\n$barge->loadMissing(['anchors' => fn ($q) => $q->where('name', '!=', 'bow')]);\nreturn response()->json(['n' => $barge->anchors->count()]);",
        "",
        Some("may be loaded before"),
    ),
];

/// `generate` takes the app and its php-facts.
pub fn check(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path) {
    let facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    let mut wrong = Vec::new();
    for (what, beside, body, action, why) in CASES {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("app");
        copy(app, &to);
        std::fs::write(
            to.join("app/Http/Controllers/FleetController.php"),
            format!(
                "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Actions\\CountAnchors;\nuse App\\Models\\Barge;\n\nclass FleetController\n{{\n    public function show(Barge $barge)\n    {{\n{body}\n    }}\n{beside}\n}}\n"
            ),
        )
        .unwrap();
        if !action.is_empty() {
            std::fs::create_dir_all(to.join("app/Actions")).unwrap();
            std::fs::write(
                to.join("app/Actions/CountAnchors.php"),
                format!(
                    "<?php\n\nnamespace App\\Actions;\n\nuse App\\Models\\Barge;\n\nclass CountAnchors\n{{\n    public function handle(Barge $of): int\n    {{\n{action}\nreturn $of->anchors->count();\n    }}\n}}\n"
                ),
            )
            .unwrap();
        }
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
        let gaps = serde_json::to_string(&unit.gaps).unwrap();
        let right = match why {
            None => unit.status == Status::Generated,
            Some(why) => unit.status != Status::Generated && gaps.contains(why),
        };
        if !right {
            wrong.push(format!("{what}: {:?} {gaps}", unit.status));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
