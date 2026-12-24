//! The writer of a JSON answer's floats (`templates/laravel-rust/php_json_float.rs`, the end
//! of the generated `src/php.rs`): PHP's number text against the table PHP wrote
//! (php/tests/fixtures/float-answers.json `values`, each row's `json` answer), a NAN or INF found
//! where PHP's json_encode throws, and every other byte as serde_json's own writer
//! (laravel-rust's `Json`) writes it.

#[allow(dead_code)]
#[path = "../templates/laravel-rust/php_round.rs"]
mod php_round;
#[path = "../templates/laravel-rust/php_rt.rs"]
mod php_rt;
#[path = "../templates/laravel-rust/php_version.rs"]
mod php_version;

#[allow(dead_code)]
mod json_float {
    use super::php_rt::float_repr;
    include!("../templates/laravel-rust/php_json_float.rs");
}

use std::collections::BTreeMap;

use json_float::{PhpJsonText, json_is_finite};

/// `v` as a JSON answer writes it.
fn answer<T: serde::Serialize>(v: &T) -> String {
    let mut out = Vec::new();
    let mut writer = serde_json::Serializer::with_formatter(&mut out, PhpJsonText);
    v.serialize(&mut writer).unwrap();
    String::from_utf8(out).unwrap()
}

/// `{"v": f}`, as `response()->json(['v' => $f])` answers it.
fn v(f: f64) -> BTreeMap<&'static str, f64> {
    BTreeMap::from([("v", f)])
}

fn table() -> Vec<serde_json::Value> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../php/tests/fixtures/float-answers.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    table["values"].as_array().unwrap().clone()
}

fn exported_float(text: &str) -> f64 {
    match text {
        "NAN" => f64::NAN,
        "INF" => f64::INFINITY,
        "-INF" => f64::NEG_INFINITY,
        _ => text.parse().unwrap_or_else(|e| panic!("{text}: {e}")),
    }
}

/// Every row of the table: a finite double answers PHP's bytes; NAN, INF and -INF are found
/// (PHP's json answer throws for exactly those rows).
#[test]
fn every_float_answers_as_php_wrote_it() {
    let rows = table();
    assert_eq!(rows.len(), 47);
    let mut thrown = 0;
    for row in &rows {
        let exact = row["exact"].as_str().unwrap();
        let f = exported_float(exact);
        let json = &row["cells"]["json"];
        if json["thrown"].is_object() {
            thrown += 1;
            assert!(!f.is_finite(), "{exact}: PHP threw for a finite double");
            assert!(!json_is_finite(&v(f)), "{exact}: not found");
        } else {
            assert!(json_is_finite(&v(f)), "{exact}");
            assert_eq!(answer(&v(f)), json["body"].as_str().unwrap(), "{exact}");
        }
    }
    assert_eq!(thrown, 3);
}

/// The values the writer changes, each with its row in the table (1-based position in `values`)
/// and PHP's answer there; serde_json writes `12.0`, `-0.0`, `1e-5`, `1e16` and `1e17`.
#[test]
fn the_named_rows_answer_as_php() {
    let rows = table();
    for (row, exact, f, php) in [
        (5, "12.0", 12.0, r#"{"v":12}"#),
        (7, "-0.0", -0.0, r#"{"v":-0}"#),
        (10, "1.0E-5", 0.00001, r#"{"v":1.0e-5}"#),
        (
            14,
            "10000000000000000.0",
            1e16,
            r#"{"v":10000000000000000}"#,
        ),
        (15, "1.0E+17", 1e17, r#"{"v":1.0e+17}"#),
    ] {
        let at = &rows[row - 1];
        assert_eq!(at["exact"], exact, "row {row}");
        assert_eq!(at["cells"]["json"]["body"], php, "row {row}");
        assert_eq!(answer(&v(f)), php, "row {row}");
    }
    for row in [26, 27, 28] {
        assert!(
            rows[row - 1]["cells"]["json"]["thrown"].is_object(),
            "row {row}"
        );
    }
}

/// A NAN or INF anywhere in a value is found: in an array, an object, an optional, a nested
/// field and an `f32`; a value without one passes.
#[test]
fn a_nan_or_inf_anywhere_is_found() {
    #[derive(serde::Serialize)]
    struct Row {
        id: i64,
        name: String,
        depth: Option<f64>,
        marks: Vec<Option<f64>>,
        real: f32,
    }
    let row = |depth: Option<f64>, mark: f64, real: f32| Row {
        id: 1,
        name: "a/b".to_owned(),
        depth,
        marks: vec![None, Some(mark)],
        real,
    };
    assert!(json_is_finite(&row(Some(1.5), 2.5, 0.5)));
    assert!(json_is_finite(&row(None, 2.5, 0.5)));
    assert!(!json_is_finite(&row(Some(f64::NAN), 2.5, 0.5)));
    assert!(!json_is_finite(&row(None, f64::NEG_INFINITY, 0.5)));
    assert!(!json_is_finite(&row(None, 2.5, f32::INFINITY)));
    assert!(!json_is_finite(&[BTreeMap::from([("v", f64::NAN)])]));
    assert!(json_is_finite(
        &serde_json::json!({ "v": [1, "x", null, true] })
    ));
}

/// Without a float, the bytes are serde_json's own writer's (`serde_json::to_vec`, laravel-rust's
/// `Json`), a slash and text that isn't ASCII aside: a control character, nested arrays, integers.
#[test]
fn every_other_byte_is_serde_jsons() {
    let value = serde_json::json!({
        "path": "a\\b",
        "ctl": "tab\there\u{1}\u{1f}\n\"q\"",
        "nested": [[1, -2, [3]], [], {}, [{ "k": null }]],
        "int": 9_007_199_254_740_993_i64,
        "neg": i64::MIN,
        "flag": false
    });
    assert_eq!(
        answer(&value).into_bytes(),
        serde_json::to_vec(&value).unwrap()
    );
}

/// `json_encode` without flags writes `/` as `\/` and a character outside ASCII as `\uXXXX`
/// (UTF-16), in keys too, and leaves DEL, `<`, `>`, `&` and `'` alone.
#[test]
fn text_is_written_as_json_encode_writes_it() {
    let value =
        serde_json::json!({ "q/r": "\u{131}\u{1f600}/\"\\\n\u{1f}\u{7f}<b>&'", "\u{e9}": [""] });
    let mut out = Vec::new();
    let mut writer = serde_json::Serializer::with_formatter(&mut out, PhpJsonText);
    serde::Serialize::serialize(&value, &mut writer).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "{\"q\\/r\":\"\\u0131\\ud83d\\ude00\\/\\\"\\\\\\n\\u001f\u{7f}<b>&'\",\"\\u00e9\":[\"\"]}"
    );
}
