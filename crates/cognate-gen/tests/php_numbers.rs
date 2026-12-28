//! Replay the numeric subset of tools/vectors/php-values.php against the handler templates.
#![allow(dead_code)]
extern crate self as laravel;

#[path = "../templates/laravel-rust/php_numbers.rs"]
mod php_numbers;
#[path = "../templates/laravel-rust/php_round.rs"]
mod php_round;
#[path = "../templates/laravel-rust/php_rt.rs"]
mod php_rt;
#[path = "../templates/laravel-rust/php_version.rs"]
mod php_version;

use php_numbers::*;
use serde_json::{Value, json};

// Only the generated application's exception boundary is replaced in this test.
type Result<T> = std::result::Result<T, php_rt::Throwable>;
mod errors {
    pub struct Exception;
    impl Exception {
        pub fn app(
            classes: &'static [&'static str],
            message: impl Into<String>,
            _: Vec<(&'static str, serde_json::Value)>,
        ) -> crate::php_rt::Throwable {
            crate::php_rt::Throwable::new(classes[0], message)
        }
    }
}
mod php {
    pub use crate::php_rt::{float_export, float_repr};
    pub fn float_text(f: f64) -> crate::Result<String> {
        crate::php_rt::float_to_str(f).map(|s| s.to_string_lossy())
    }
    pub fn not_translated(message: impl Into<String>) -> crate::php_rt::Throwable {
        crate::php_version::Stop::Unsettled(message.into()).into()
    }
}

fn number(v: &Value) -> Option<Num> {
    let text = v[1].as_str()?;
    match v[0].as_str()? {
        "int" => Some(Num::Int(text.parse().unwrap())),
        "float" => Some(Num::Float(f64::from_bits(
            u64::from_str_radix(text, 16).unwrap(),
        ))),
        _ => None,
    }
}

fn string(s: String) -> Value {
    json!([
        "str",
        php_rt::base64_encode(&php_rt::Str::from(s)).to_string_lossy()
    ])
}

fn tagged(n: Num) -> Value {
    match n {
        Num::Int(i) => json!(["int", i.to_string()]),
        Num::Float(f) => json!(["float", format!("{:016x}", f.to_bits())]),
    }
}

fn run(op: &str, a: Num, b: Option<Num>, version: u32) -> Result<Value> {
    let x = match a {
        Num::Int(i) => php_rt::Value::Int(i),
        Num::Float(f) => php_rt::Value::Float(f),
    };
    Ok(match op {
        "add" => tagged(num_add(a, b.unwrap())),
        "sub" => tagged(num_sub(a, b.unwrap())),
        "mul" => tagged(num_mul(a, b.unwrap())),
        "neg" => tagged(num_neg(a)),
        "to_str" => string(num_text(a)?),
        "json_encode" => {
            let Num::Int(flags) = b.unwrap() else {
                unreachable!()
            };
            num_json(a, flags)?.map_or_else(|| json!(["bool", false]), string)
        }
        "identical" => json!(["bool", num_same(a, b.unwrap())]),
        "lt" | "le" | "eq" | "spaceship" => {
            let order = num_cmp(a, b.unwrap());
            match op {
                "lt" => json!(["bool", order == Some(-1)]),
                "le" => json!(["bool", matches!(order, Some(-1 | 0))]),
                "eq" => json!(["bool", order == Some(0)]),
                _ => tagged(Num::Int(order.unwrap_or(1))),
            }
        }
        "to_int" => tagged(Num::Int(num_int(a)?)),
        "key" => match php_rt::Key::from_value(&x)? {
            php_rt::Key::Int(i) => tagged(Num::Int(i)),
            _ => panic!("numeric key became a string"),
        },
        "round" => {
            let Num::Int(p) = b.unwrap() else {
                unreachable!()
            };
            let f = php_rt::to_float(&x);
            tagged(Num::Float(if version == 83 {
                php_round::round_83(f, p)
            } else {
                php_round::round_84(f, p)
            }))
        }
        _ => unreachable!(),
    })
}

#[test]
fn json_numbers() {
    let source: Value = serde_json::from_str(include_str!("fixtures/php-values.json")).unwrap();
    let mut checked = 0;
    for c in source["cases"].as_array().unwrap() {
        if c["op"] != "json_decode" || c["args"][0][0] != "str" {
            continue;
        }
        let text = php_rt::Str::from(c["args"][0][1].as_str().unwrap());
        let php_rt::Value::Str(bytes) = php_rt::base64_decode(&text, true) else {
            panic!()
        };
        let s = bytes.to_string_lossy();
        for result in c["results"].as_array().unwrap() {
            if number(&result["value"]).is_some() {
                assert_eq!(tagged(num_from_json(&s).unwrap()), result["value"], "{s}");
                checked += 1;
            } else {
                assert_eq!(
                    num_from_json(&s).unwrap_err().class,
                    r"Cognate\NotTranslated",
                    "{s}"
                );
            }
        }
    }
    assert_eq!(checked, 12);
    assert_eq!(num_from_json("-0").unwrap(), Num::Int(0));
    assert_eq!(num_from_json("1e999").unwrap(), Num::Float(f64::INFINITY));
    for invalid in ["-", "01", "1.", "1e+", "Infinity", "+.5", "0x10"] {
        assert!(num_from_json(invalid).is_err());
    }
}

#[test]
fn a_mixed_range_stops_only_on_a_disagreement() {
    php_version::on(&[83, 84, 85], || {
        assert_eq!(num_int(Num::Float(-1.5)).unwrap(), -1);
        assert_eq!(
            num_int(Num::Float(1e19)).unwrap_err().class,
            r"Cognate\NotTranslated"
        );
        assert_eq!(
            num_text(Num::Float(f64::NAN)).unwrap_err().class,
            r"Cognate\NotTranslated"
        );
        assert_eq!(num_text(Num::Float(f64::INFINITY)).unwrap(), "INF");
    });
}

#[test]
fn php_values() {
    let source: Value = serde_json::from_str(include_str!("fixtures/php-values.json")).unwrap();
    for (version, label) in [(83, "8.3"), (84, "8.4"), (85, "8.5")] {
        let mut counts = std::collections::BTreeMap::new();
        let mut mismatches = 0;
        for c in source["cases"].as_array().unwrap() {
            let op = c["op"].as_str().unwrap();
            if !matches!(
                op,
                "add"
                    | "sub"
                    | "mul"
                    | "neg"
                    | "to_int"
                    | "key"
                    | "round"
                    | "to_str"
                    | "lt"
                    | "le"
                    | "eq"
                    | "spaceship"
                    | "identical"
                    | "json_encode"
            ) {
                continue;
            }
            let args = c["args"].as_array().unwrap();
            let Some(a) = number(&args[0]) else { continue };
            let b = args.get(1).and_then(number);
            if args.len() > 1 && b.is_none() {
                continue;
            }
            let expected = c["results"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["php"].as_array().unwrap().contains(&json!(label)))
                .unwrap();
            let versions: &'static [u32] = match version {
                83 => &[83],
                84 => &[84],
                _ => &[85],
            };
            let got = php_version::on(versions, || run(op, a, b, version));
            // Laravel throws warnings. Deprecations leave the array key unchanged.
            let diagnostic = expected["raised"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e[0] == "warning");
            let ok = match (&got, diagnostic) {
                (Err(e), Some(w)) => e.class == "ErrorException" && w[1] == e.message,
                (Err(e), None) => expected["throws"] == json!([e.class, e.message]),
                (Ok(value), None) => value == &expected["value"],
                _ => false,
            };
            *counts.entry(op).or_insert(0) += 1;
            if !ok {
                if mismatches < 8 {
                    eprintln!("{label} {op} {}: {got:?}, expected {expected}", c["args"]);
                }
                mismatches += 1;
            }
        }
        println!("{label} {counts:?} differences={mismatches}");
        for op in [
            "add",
            "sub",
            "mul",
            "eq",
            "identical",
            "le",
            "lt",
            "spaceship",
        ] {
            assert_eq!(counts[op], 625, "{op}");
        }
        for op in ["key", "neg", "to_int", "to_str"] {
            assert_eq!(counts[op], 42, "{op}");
        }
        assert_eq!(counts["round"], 210);
        assert_eq!(counts["json_encode"], 168);
        assert_eq!(mismatches, 0);
    }
}
