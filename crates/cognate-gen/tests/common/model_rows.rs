//! Writes of a whole array and deletes, one route of the fixture cellar-app per case: what each
//! target answers was compared with PHP's answer and row on Laravel 12 and 13.

use serde_json::Value;

/// A case, and what a gap of its handler says on the Laravel Rust and on the Laravel Go target;
/// empty: translated in full, with PHP's answer.
const ROWS: &[(&str, &str, &str)] = &[
    ("create", "", ""),
    ("quiet", "", ""),
    ("quietid", "", ""),
    ("quietupdate", "", ""),
    ("direct", "", ""),
    ("returned", "", ""),
    ("inline", "", ""),
    ("inlinejson", "", ""),
    ("needed", "", ""),
    (
        "plainrules",
        "text written to a date column in a form only strtotime() reads",
        "text written to a date column in a form only strtotime() reads",
    ),
    ("merge", "", ""),
    ("mergefill", "", ""),
    ("mergeunder", "", ""),
    ("spread", "", ""),
    ("plus", "", ""),
    ("set", "", ""),
    ("setread", "", ""),
    ("setif", "", ""),
    ("unset", "", ""),
    ("renamed", "", ""),
    ("literal", "", ""),
    ("related", "", ""),
    ("relatedset", "", ""),
    ("update", "", ""),
    ("updatemerge", "", ""),
    ("updateplain", "", ""),
    ("updateinline", "", ""),
    ("updateopen", "", ""),
    ("fillsave", "", ""),
    ("fillthen", "", ""),
    ("dirtyone", "", ""),
    ("dirtytwo", "", ""),
    (
        "updateoptions",
        "update() with options",
        "update() with options",
    ),
    ("newsave", "", ""),
    ("newset", "", ""),
    ("newfill", "", ""),
    ("newreturned", "", ""),
    ("transaction", "", ""),
    ("guarded", "", ""),
    (
        "twice",
        "JSON of a model the request created",
        "JSON of a model the request created",
    ),
    (
        "state",
        "read of a column a create() wasn't given",
        "read of a column a create() wasn't given",
    ),
    ("kindread", "", ""),
    (
        "firstor",
        "firstOrCreate() with values the request may leave out",
        "firstOrCreate() with values the request may leave out",
    ),
    (
        "upsert",
        "updateOrCreate() with values the request may leave out",
        "updateOrCreate() with values the request may leave out",
    ),
    (
        "only",
        "create() with a computed array",
        "create() with a computed array",
    ),
    (
        "all",
        "create() with a computed array",
        "create() with a computed array",
    ),
    (
        "helper",
        "call of `MassController::store()`, not translated",
        "call of `MassController::store()`, not translated",
    ),
    ("whole", "", ""),
    ("setelse", "", ""),
    (
        "setnew",
        "text written to a date column in a form only strtotime() reads",
        "text written to a date column in a form only strtotime() reads",
    ),
    ("unsetif", "", ""),
    ("updateset", "", ""),
    ("updateunset", "", ""),
    ("plusunder", "", ""),
    (
        "txinside",
        "validate() whose rules weren't translated",
        "validate() whose rules weren't translated",
    ),
    (
        "txreturned",
        "`return DB::transaction(..)` outside one of the app's functions",
        "`return DB::transaction(..)` outside one of the app's functions",
    ),
    ("upsertall", "", ""),
    ("firstorall", "", ""),
    ("gone", "", ""),
    ("goneempty", "", ""),
    ("goneshown", "", ""),
    ("gonechain", "", ""),
    ("gonefirst", "", ""),
    ("gonemissing", "", ""),
    ("goneif", "", ""),
    ("goneforce", "", ""),
    ("gonetx", "", ""),
    ("goneeach", "", ""),
    ("destroyed", "", ""),
    (
        "destroyedmany",
        "destroy() of anything but one key",
        "destroy() of anything but one key",
    ),
    ("queried", "", ""),
    ("counted", "", ""),
    ("crewgone", "", ""),
    ("nocontent", "", ""),
    (
        "observed",
        "write to a model with observers or model events",
        "write to a model with observers or model events",
    ),
];

/// What is wrong with the handlers in a target's `report` of cellar-app.
pub fn check(target: &str, report: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    for (case, rust, go) in ROWS {
        let words = if target == "go" { go } else { rust };
        let id = format!("handler:App\\Http\\Controllers\\MassController@{case}Row");
        let units = report["units"].as_array().unwrap();
        let Some(unit) = units.iter().find(|u| u["id"] == id.as_str()) else {
            bad.push(format!("{target} {case}: no unit"));
            continue;
        };
        let gaps = unit["gaps"].as_array().map_or(&[][..], Vec::as_slice);
        let right = if words.is_empty() {
            unit["status"] == "generated" && gaps.is_empty()
        } else {
            unit["status"] != "generated"
                && gaps.iter().any(|g| {
                    ["construct", "evidence"]
                        .iter()
                        .any(|k| g[*k].as_str().is_some_and(|t| t.contains(words)))
                })
        };
        if !right {
            bad.push(format!("{target} {case}: {} {gaps:?}", unit["status"]));
        }
    }
    bad
}
