//! A model PHP soft-deletes: each query a handler, a job or a command makes of it has the
//! condition PHP's `SoftDeletingScope` adds, and what isn't translated answers 501.
//!
//! errors-app has one model per way it uses `SoftDeletes`: on the class (`Trashlet`), through a
//! parent (`Heaplet`) and through a trait (`Droplet`). `Holdlet` has relations to them.

use std::collections::BTreeMap;

use serde_json::Value;

/// What a handler's queries ask of `deleted_at`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Rows {
    /// The rows that aren't deleted.
    Live,
    /// Only the deleted ones: `onlyTrashed()`.
    Deleted,
    /// Every row: `withTrashed()`, `restore()`, a query's `forceDelete()`, or no query at all (`create()`).
    Every,
    /// The rest of the body, or all of it, isn't translated.
    NotTranslated,
}
use Rows::{Deleted, Every, Live, NotTranslated};

type Methods = &'static [(&'static str, Rows)];

/// The handlers `Trashlet`'s, `Heaplet`'s and `Droplet`'s controllers have.
const EACH: Methods = &[
    ("index", Live),
    ("bind", Live),
    ("save", Live),
    ("delete", Live),
    ("forceDelete", Live),
    ("fail", Live),
    ("queryDelete", Live),
    ("relationQuery", Live),
    ("relationWith", Live),
    ("create", Every),
    ("restore", Every),
    ("withTrashed", Every),
    ("destroy", NotTranslated),
    ("relation", NotTranslated),
];

const TRASHLET: Methods = &[
    ("trashed", Live),
    ("count", Live),
    ("exists", Live),
    ("find", Live),
    ("first", Live),
    ("where", Live),
    ("queryUpdate", Live),
    ("onlyTrashed", Deleted),
    ("queryRestore", Every),
    // `Builder::forceDelete()` runs without the scope: the deleted rows go too.
    ("queryForceDelete", Every),
    ("appMethod", NotTranslated),
    ("bindTrashed", NotTranslated),
    ("firstOrCreate", NotTranslated),
    ("pluck", NotTranslated),
    // `$holdlet->trashlets` read by a view: loaded without the deleted rows.
    ("relationPage", Live),
];

/// (fixture, controller, its handlers).
const CONTROLLERS: &[(&str, &str, Methods)] = &[
    ("errors-app", "TrashletController", EACH),
    ("errors-app", "TrashletController", TRASHLET),
    ("errors-app", "HeapletController", EACH),
    ("errors-app", "DropletController", EACH),
    (
        "tenant-app",
        "ShelfController",
        &[
            ("show", Live),
            ("createdAt", Live),
            ("deletedAt", Live),
            ("storeLabel", Every),
        ],
    ),
    // Route model bindings: `{post:slug}`, `{post?}` and `{post}`, then a child scoped to its
    // parent, `withTrashed()` and a route without `SubstituteBindings`.
    (
        "keyed-app",
        "KeyedController",
        &[
            ("post", Live),
            ("draft", Live),
            ("byId", Live),
            ("authorPost", NotTranslated),
            ("archived", NotTranslated),
            ("raw", NotTranslated),
        ],
    ),
];

fn unit<'r>(report: &'r Value, id: &str) -> Option<&'r Value> {
    report["units"].as_array()?.iter().find(|u| u["id"] == id)
}

/// `live` and `deleted`: the conditions as the target writes them. `files`: errors-app's job and
/// command over `Trashlet`, where the target generates them.
pub fn check(live: &str, deleted: &str, files: &[&str]) {
    let mut bad = Vec::new();
    let mut apps: BTreeMap<&str, BTreeMap<String, String>> = BTreeMap::new();
    for &(fixture, controller, methods) in CONTROLLERS {
        let out = apps
            .entry(fixture)
            .or_insert_with(|| super::outputs(fixture));
        let report: Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        for &(method, want) in methods {
            let name = format!("{fixture} {controller}@{method}");
            let id = format!("handler:App\\Http\\Controllers\\{controller}@{method}");
            let Some(unit) = unit(&report, &id) else {
                bad.push(format!("{name}: no unit"));
                continue;
            };
            let translated = unit["status"] == "generated";
            if translated != (want != NotTranslated) {
                bad.push(format!("{name}: want {want:?}, {unit}"));
                continue;
            }
            let Some(code) = super::handler_fn(out, controller, method)
                .or_else(|| super::handler_fn(out, controller, &format!("{method}_")))
            else {
                bad.push(format!("{name}: no handler"));
                continue;
            };
            let ok = match want {
                Live => code.contains(live) && !code.contains(deleted),
                Deleted => code.contains(deleted) && !code.contains(live),
                Every => !code.contains(live) && !code.contains(deleted),
                NotTranslated => !unit["gaps"].as_array().is_none_or(Vec::is_empty),
            };
            if !ok {
                bad.push(format!("{name}: want {want:?} in\n{code}"));
            }
        }
    }
    for path in files {
        if !apps["errors-app"]
            .get(*path)
            .is_some_and(|text| text.contains(live))
        {
            bad.push(format!("{path} doesn't leave out the deleted rows"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
