//! What a model's JSON shows and what its JSON columns hold, one route of the fixture yard-app
//! per case: a case answers what PHP answers on Laravel 12 and 13 (`EXACT`), or its handler is a
//! 501 naming the reason (`GAPS`), on both targets.

use serde_json::Value;

/// The cases translated in full.
const EXACT: &[&str] = &[
    // A JSON column under an `array` or `json` cast, and one without a cast (the text).
    "basinShow",
    "basinRead",
    "basinMake",
    "basinSave",
    "deckShow",
    "deckRead",
    "deckMake",
    "deckSave",
    "lockerShow",
    "lockerRead",
    // increment() and decrement(): the row's `updated_at` moves, the model's doesn't.
    "up",
    "down",
    "empty",
    "twice",
    "again",
    "stamp",
    // Relations loaded where the JSON is made, or by with(); or not in the JSON.
    "valued",
    "inlined",
    "used",
    "plain",
    // Columns named `key`, `load`, `first` and `get`.
    "tileShow",
    "tileRead",
    "tileList",
    "tileSort",
    "tilePluck",
    "tileMake",
    "tileUp",
    // A model the request created: its JSON shows the attributes create() was given, then the
    // timestamps and the key.
    "made",
    "bare",
    "straight",
    "wrapped",
    "whole",
    "turned",
    "fresh",
    "renew",
    "found",
    "either",
    "under",
    "kPlain",
    "kOrder",
    "kOutside",
    "kCast",
    "kHidden",
    "kNull",
    "cMake",
    "kPicked",
    "kDirect",
    "kReturned",
    "kLoad",
    "kSeen",
    "kUnseen",
    "kUnseenDirect",
    "kSeenDirect",
    "kMade",
    "kKind",
    "kSetLater",
    // A model returned as it is: 201 when the request created it.
    "kBack",
    "kFresh",
    "kFound",
    "kBrewed",
    "kAgain",
    // A transaction's value.
    "kTx",
    "kTxMade",
    "kTxArrow",
    "kTxModel",
    "kMapped",
    // `update([...])` as a statement, a validated array.
    "basinUpdate",
    "deckUpdate",
    "tileFill",
    "set",
    "kValid",
];

/// Translated in full by the Laravel Rust target only: `count()` of a loaded relation.
const RUST_ONLY: &[&str] = &["eager"];

const LEFT_OUT: &str = "the model leaves";
const UNCAST: &str = "write of a value that isn't text into a JSON column without a cast";
const LOADED: &str = "JSON of a model with a relation PHP loaded on it";
const PIVOT: &str = "JSON of a many-to-many relation's models";
const CREATED: &str = "JSON of a model the request created";
const MAYBE_NEW: &str = "a returned model that may be new";
const NOT_GIVEN: &str = "read of a column a create() wasn't given";
const OTHERS: &str = "increment() that writes other columns too";

/// The cases that answer 501, and what a gap of theirs says.
const GAPS: &[(&str, &str)] = &[
    ("lockerMake", UNCAST),
    ("lockerSave", UNCAST),
    ("lockerUpdate", UNCAST),
    ("extra", OTHERS),
    ("less", OTHERS),
    ("each", "incrementEach()"),
    ("decrementEach", "decrementEach()"),
    ("incrementQuietly", "incrementQuietly()"),
    ("decrementQuietly", "decrementQuietly()"),
    ("berths", LOADED),
    ("missing", LOADED),
    ("touched", LOADED),
    ("helped", LOADED),
    ("looped", LOADED),
    ("loaded", LOADED),
    ("flags", PIVOT),
    ("ranked", PIVOT),
    ("named", PIVOT),
    ("slabMake", NOT_GIVEN),
    ("kState", NOT_GIVEN),
    ("jMake", CREATED),
    ("jOver", CREATED),
    ("oMake", CREATED),
    ("kPassed", CREATED),
    ("kBranch", CREATED),
    ("kEither", CREATED),
    ("kElseJson", CREATED),
    ("kElseIf", CREATED),
    ("kElseSet", CREATED),
    ("kTxEither", CREATED),
    ("kFirst", MAYBE_NEW),
    ("kElse", MAYBE_NEW),
    ("kLoaded", LOADED),
    ("kText", "write of a value of another type than its column"),
    ("kResource", "new KegResource"),
    ("pMake", "a time column without a date cast"),
    ("pKey", "forceCreate()"),
    ("uMake", "a model with observers or model events"),
    ("vMake", "a global scope"),
    ("vKey", "a global scope"),
];

/// The casts neither target models exactly: each case of the column answers 501.
const OTHER_CASTS: &[&str] = &["shelf", "rack", "tray", "chest", "sill"];

/// What is wrong with the handlers in a target's `report` of yard-app.
pub fn check(target: &str, report: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    let mut unit = |case: &str, want: Option<&str>| {
        let id = format!("handler:App\\Http\\Controllers\\YardController@{case}");
        let Some(u) = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id.as_str())
        else {
            bad.push(format!("{target} {case}: no unit"));
            return;
        };
        let gaps = u["gaps"].as_array().map_or(&[][..], Vec::as_slice);
        let right = match want {
            None => u["status"] == "generated" && gaps.is_empty(),
            Some(words) => {
                u["status"] != "generated"
                    && gaps.iter().any(|g| {
                        ["construct", "evidence"]
                            .iter()
                            .any(|k| g[*k].as_str().is_some_and(|t| t.contains(words)))
                    })
            }
        };
        if !right {
            bad.push(format!("{target} {case}: {} {gaps:?}", u["status"]));
        }
    };
    for case in EXACT {
        unit(case, None);
    }
    for case in RUST_ONLY {
        unit(case, (target == "go").then_some("laravel-go:"));
    }
    for (case, words) in GAPS {
        unit(case, Some(words));
    }
    for cast in OTHER_CASTS {
        for case in ["Show", "Read", "Make", "Save", "Update"] {
            unit(&format!("{cast}{case}"), Some(LEFT_OUT));
        }
    }
    bad
}
