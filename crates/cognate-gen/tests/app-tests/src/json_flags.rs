//! `json_encode()`'s flags, `Js::from()` and `@json`: `tests/fixtures/json-flags.json` is PHP's own
//! answers (`json-flags.php` writes it). The Go target's test is
//! crates/cognate-go-gen/tests/app-tests/json_flags_test.go.

use app::{php, php_rt};
use serde_json::Value;

const THROW: i64 = php_rt::JSON_THROW_ON_ERROR;

fn encoded(value: &php_rt::Value, flags: i64) -> String {
    match php_rt::json_encode(value, flags) {
        Ok(php_rt::Value::Str(s)) => String::from_utf8(s.as_bytes().to_vec()).unwrap(),
        other => format!("{other:?}"),
    }
}

#[test]
fn json_flags_write_what_php_writes() {
    let table: Value =
        serde_json::from_str(include_str!("../../fixtures/json-flags.json")).unwrap();
    let flags: Vec<i64> = serde_json::from_value(table["flags"].clone()).unwrap();
    let cases = table["cases"].as_array().unwrap();
    assert_eq!((flags.len(), cases.len()), (20, 19));
    let mut wrong = Vec::new();
    for case in cases {
        let text = case["value"].as_str().unwrap();
        let value: Value = serde_json::from_str(text).unwrap();
        let service = php_rt::json_decode_assoc(&php_rt::Str::from(text));
        let mut same = |what: String, got: String, want: &Value| {
            if want != &Value::from(got.clone()) {
                wrong.push(format!("{what} of {text}:\n  {got}\n  PHP: {want}"));
            }
        };
        for (f, want) in flags.iter().zip(case["encoded"].as_array().unwrap()) {
            same(format!("a view's, {f}"), php::php_json_encode_flags(&value, *f), want);
            same(format!("a service's, {f}"), encoded(&service, *f | THROW), want);
        }
        same("@json".to_owned(), php::php_json_encode_flags(&value, php::JSON_BLADE), &case["blade"]);
        same("Js::from()".to_owned(), php::js_from(&value, Some(13)).unwrap(), &case["js"]);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Laravel 12 escapes the text `Js::from()` writes; without the app's version only text that both
/// write alike is answered.
#[test]
fn js_from_writes_what_each_laravel_writes() {
    let old: Value = serde_json::from_str(include_str!("../../fixtures/json-js-12.json")).unwrap();
    let new: Value = serde_json::from_str(include_str!("../../fixtures/json-flags.json")).unwrap();
    let (old, new) = (old["cases"].as_array().unwrap(), new["cases"].as_array().unwrap());
    assert_eq!((old.len(), new.len()), (19, 19));
    let mut differ = 0;
    for (old, new) in old.iter().zip(new) {
        assert_eq!(old["value"], new["value"]);
        let value: Value = serde_json::from_str(old["value"].as_str().unwrap()).unwrap();
        assert_eq!(old["js"], php::js_from(&value, Some(12)).unwrap());
        let unknown = php::js_from(&value, None);
        if old["js"] == new["js"] {
            assert_eq!(old["js"], unknown.unwrap());
        } else {
            differ += 1;
            assert!(unknown.is_none(), "{value}");
        }
    }
    assert_eq!(differ, 3);
}

/// Flags the encoder doesn't follow (`JSON_NUMERIC_CHECK`, `JSON_PARTIAL_OUTPUT_ON_ERROR`,
/// `JSON_INVALID_UTF8_IGNORE`, `JSON_INVALID_UTF8_SUBSTITUTE`): the app's 501, which no `catch`
/// takes.
#[test]
fn other_json_flags_are_named() {
    for f in [32, 512, 1_048_576, 2_097_152, 32 | THROW] {
        let error = php_rt::json_encode(&php_rt::Value::from("1"), f).unwrap_err();
        assert_eq!(error.message, format!("json_encode() with the flags {} isn't translated", f & !THROW));
    }
}
