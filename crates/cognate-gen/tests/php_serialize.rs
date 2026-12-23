//! The generated app's cache codec (`templates/laravel-rust/php_serialize.rs`, copied into
//! `src/php_cache.rs`) against PHP's own `serialize()`: `tests/fixtures/php-serialize-cases.json`
//! holds what PHP wrote for each value (`php-serialize-cases.php`). Each value serializes to
//! exactly PHP's bytes and reads back from them unchanged. When `php` is installed, the cases are
//! made again with it and must be the committed ones.

use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

#[allow(dead_code)]
#[path = "../templates/laravel-rust/php_round.rs"]
mod php_round;
#[path = "../templates/laravel-rust/php_rt.rs"]
mod php_rt;
#[path = "../templates/laravel-rust/php_version.rs"]
mod php_version;

/// The codec as the generated app has it, with the float printer it uses there.
#[allow(dead_code)]
mod codec {
    use super::php_rt::float_export;

    include!("../templates/laravel-rust/php_serialize.rs");
}

use codec::{PhpKey, PhpValue};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn b64(v: &Value) -> Vec<u8> {
    codec::base64_decode(v.as_str().expect("base64 text")).expect("base64")
}

fn key(tree: &Value) -> PhpKey {
    match tree[0].as_str() {
        Some("int") => PhpKey::Int(tree[1].as_str().unwrap().parse().unwrap()),
        Some("str") => PhpKey::Str(b64(&tree[1])),
        other => panic!("key {other:?}"),
    }
}

fn value(tree: &Value) -> PhpValue {
    match tree[0].as_str() {
        Some("null") => PhpValue::Null,
        Some("bool") => PhpValue::Bool(tree[1].as_bool().unwrap()),
        Some("int") => PhpValue::Int(tree[1].as_str().unwrap().parse().unwrap()),
        Some("float") => {
            let hex = tree[1].as_str().unwrap();
            let bits = u64::from_str_radix(hex, 16).unwrap();
            PhpValue::Float(f64::from_bits(bits))
        }
        Some("str") => PhpValue::Str(b64(&tree[1])),
        Some("array") => PhpValue::Array(
            tree[1]
                .as_array()
                .unwrap()
                .iter()
                .map(|kv| (key(&kv[0]), value(&kv[1])))
                .collect(),
        ),
        other => panic!("value {other:?}"),
    }
}

/// Equal as PHP values: floats by their bits, any NaN equal to any NaN.
fn same(a: &PhpValue, b: &PhpValue) -> bool {
    match (a, b) {
        (PhpValue::Float(x), PhpValue::Float(y)) => {
            (x.is_nan() && y.is_nan()) || x.to_bits() == y.to_bits()
        }
        (PhpValue::Array(x), PhpValue::Array(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|((ka, va), (kb, vb))| ka == kb && same(va, vb))
        }
        _ => a == b,
    }
}

fn cases(text: &str) -> Vec<Value> {
    let doc: Value = serde_json::from_str(text).expect("php-serialize-cases.json");
    assert_eq!(doc["format"], "cognate.php-serialize-cases/1");
    doc["cases"].as_array().expect("cases").clone()
}

#[test]
fn plain_values_serialize_as_php_serializes_them() {
    let text = std::fs::read_to_string(fixture("php-serialize-cases.json")).unwrap();
    let cases = cases(&text);
    assert!(cases.len() >= 50, "{} cases", cases.len());
    for case in &cases {
        let v = value(&case["tree"]);
        let php = b64(&case["serialized"]);
        let ours = codec::php_serialize(&v);
        assert_eq!(
            String::from_utf8_lossy(&ours),
            String::from_utf8_lossy(&php),
            "serialize({v:?})"
        );
        assert_eq!(ours, php, "serialize({v:?}) bytes");
        let back = codec::php_unserialize(&php)
            .unwrap_or_else(|e| panic!("unserialize {}: {e}", String::from_utf8_lossy(&php)));
        assert!(same(&back, &v), "unserialize: {back:?} != {v:?}");
    }
}

#[test]
fn what_serialize_never_writes_fails_closed() {
    for bad in [
        &b"O:8:\"stdClass\":0:{}"[..],
        b"E:7:\"Suit:Up\";",
        b"C:3:\"Foo\":0:{}",
        b"a:1:{i:0;R:1;}",
        b"r:1;",
        b"i:1;garbage",
        b"s:5:\"abc\";",
        b"a:2:{i:0;N;}",
        b"a:2:{i:0;N;i:0;N;}",
        b"i:99999999999999999999;",
        b"b:2;",
        b"d:abc;",
        b"",
        b"N",
    ] {
        assert!(
            codec::php_unserialize(bad).is_err(),
            "{}",
            String::from_utf8_lossy(bad)
        );
    }
}

#[test]
fn numeric_text_keys_become_integer_keys_as_in_php() {
    assert_eq!(PhpKey::of_text(b"10"), PhpKey::Int(10));
    assert_eq!(PhpKey::of_text(b"-5"), PhpKey::Int(-5));
    assert_eq!(PhpKey::of_text(b"0"), PhpKey::Int(0));
    for text in [
        &b"01"[..],
        b"-0",
        b"+1",
        b" 1",
        b"1.0",
        b"",
        b"9223372036854775808",
    ] {
        assert_eq!(PhpKey::of_text(text), PhpKey::Str(text.to_vec()));
    }
    assert_eq!(
        PhpKey::of_text(b"-9223372036854775808"),
        PhpKey::Int(i64::MIN)
    );
}

#[test]
fn base64_round_trips() {
    for bytes in [
        &b""[..],
        b"a",
        b"ab",
        b"abc",
        b"s:4:\"a\0bc\";",
        &[0, 255, 254, 1][..],
    ] {
        let text = codec::base64_encode(bytes);
        assert_eq!(codec::base64_decode(&text).as_deref(), Some(bytes));
    }
    assert_eq!(codec::base64_encode(b"s:1:\"\0\";"), "czoxOiIAIjs=");
    for bad in ["abc", "a=bc", "ab=c", "====", "ab$c"] {
        assert_eq!(codec::base64_decode(bad), None, "{bad}");
    }
}

/// With `php` installed, PHP writes the cases again: they must be the committed ones.
#[test]
fn the_committed_cases_are_what_php_writes() {
    let Ok(out) = Command::new("php")
        .arg(fixture("php-serialize-cases.php"))
        .output()
    else {
        eprintln!("php isn't installed: the committed cases are checked alone");
        return;
    };
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let now = cases(&String::from_utf8(out.stdout).unwrap());
    let committed = cases(&std::fs::read_to_string(fixture("php-serialize-cases.json")).unwrap());
    assert_eq!(now, committed);
}
