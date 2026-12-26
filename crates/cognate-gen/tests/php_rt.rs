//! The PHP-semantics runtime that generated services run on (`templates/laravel-rust/php_rt.rs`):
//! its rules against values PHP 8.4 printed, and, when `php` is installed, against PHP itself on a
//! few thousand generated floats and integers (string conversion, `json_encode`, `round`,
//! `sprintf`, `number_format`, `intdiv`/`%`/shifts, `mt_rand`).

#[allow(dead_code)]
#[path = "../templates/laravel-rust/php_round.rs"]
mod php_round;
#[path = "../templates/laravel-rust/php_rt.rs"]
mod php_rt;
#[path = "../templates/laravel-rust/php_version.rs"]
mod php_version;

use std::io::Write;
use std::process::{Command, Stdio};

use php_rt::{Str, Value};

fn s(text: &str) -> Str {
    Str::from(text)
}

fn json(v: &Value, flags: i64) -> String {
    match php_rt::json_encode(v, flags).unwrap() {
        Value::Str(s) => s.to_string_lossy(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn floats_print_as_php_prints_them() {
    let cases: &[(f64, &str)] = &[
        (0.1 + 0.2, "0.3"),
        (1.0 / 3.0, "0.33333333333333"),
        (1e14, "1.0E+14"),
        (1e15, "1.0E+15"),
        (123_456_789_012_345.0, "1.2345678901234E+14"),
        (-0.0, "-0"),
        (1.5e-7, "1.5E-7"),
        (100.0, "100"),
        (9.223_372_036_854_776e18, "9.2233720368548E+18"),
        (0.00001, "1.0E-5"),
        (0.0001, "0.0001"),
        (f64::INFINITY, "INF"),
    ];
    for (f, want) in cases {
        assert_eq!(php_rt::float_to_string(*f), *want, "{f:e}");
    }
    let list = php_rt::list(
        [
            0.1 + 0.2,
            1.0 / 3.0,
            1e15,
            1e17,
            1e16,
            123_456_789_012_345_678.0,
            0.00001,
            0.0001,
            5e-324,
            f64::MAX,
        ]
        .into_iter()
        .map(Value::Float)
        .collect(),
    );
    assert_eq!(
        json(&list, php_rt::JSON_PRESERVE_ZERO_FRACTION),
        "[0.30000000000000004,0.3333333333333333,1000000000000000.0,1.0e+17,10000000000000000.0,1.2345678901234568e+17,1.0e-5,0.0001,5.0e-324,1.7976931348623157e+308]"
    );
}

/// PHP's `<`, `<=`, `>`, `>=` and `==` of every pair of php/tests/fixtures/view-comparisons.json.
#[test]
fn comparisons_are_php_8s() {
    let table: serde_json::Value = serde_json::from_str(include_str!(
        "../../../php/tests/fixtures/view-comparisons.json"
    ))
    .unwrap();
    let values: Vec<Value> = table["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            let text = v[1].as_str().unwrap();
            match v[0].as_str().unwrap() {
                "null" => Value::Null,
                "bool" => Value::Bool(text == "true"),
                "int" => Value::Int(text.parse().unwrap()),
                "float" => Value::Float(text.parse().unwrap()),
                _ => Value::from(text),
            }
        })
        .collect();
    for (a, row) in values.iter().zip(table["rows"].as_array().unwrap()) {
        for (b, digit) in values.iter().zip(row.as_str().unwrap().chars()) {
            let answers = [
                php_rt::lt(a, b),
                php_rt::le(a, b),
                php_rt::gt(a, b),
                php_rt::ge(a, b),
            ];
            let made: u32 = (0..4).map(|i| u32::from(answers[i]) << i).sum();
            let php = digit.to_digit(16).unwrap();
            assert_eq!(made, php, "{a:?} beside {b:?}");
            assert_eq!(php_rt::loose_eq(a, b), php & 10 == 10, "{a:?} == {b:?}");
        }
    }
}

#[test]
fn round_follows_the_apps_php_range() {
    use php_round::{Rounding, round_83, round_84};
    // (value, places, PHP 8.3, PHP 8.4): where the two differ, to the sign of a zero, an app that
    // admits both stops the request.
    let differ: &[(f64, i64, f64, f64)] = &[
        (1_857.024_999_999_999_9, 2, 1857.03, 1857.02),
        (57.499_999_999_999_99, 0, 58.0, 57.0),
        (0.499_999_999_999_999_94, 0, 1.0, 0.0),
        (-5e-324, -10, 0.0, -0.0),
    ];
    for (v, p, old, now) in differ {
        assert_eq!(round_83(*v, *p).to_bits(), old.to_bits(), "8.3 {v} {p}");
        assert_eq!(round_84(*v, *p).to_bits(), now.to_bits(), "8.4 {v} {p}");
        let stopped = php_rt::round(*v, *p).unwrap_err();
        assert_eq!(stopped.class, "Cognate\\NotTranslated", "{v} {p}");
    }
    let old = php_rt::number_format_on(Rounding::Php83, 57.499_999_999_999_99, 0, &s("."), &s(","));
    let now = php_rt::number_format_on(Rounding::Php84, 57.499_999_999_999_99, 0, &s("."), &s(","));
    assert_eq!(
        (old.to_string(), now.to_string()),
        ("58".into(), "57".into())
    );
    assert!(php_rt::number_format(57.499_999_999_999_99, 0, &s("."), &s(",")).is_err());
    assert!(php_rt::number_format_long(5, 1 << 31, &s("."), &s(",")).is_err());
    // An int is itself with places; a float of the same value isn't always, from 8.4.
    let int = php_rt::round_value(&Value::Int(897_296_494_307_695), 1).unwrap();
    assert!(matches!(int, Value::Float(f) if f == 897_296_494_307_695.0));
    assert_ne!(round_84(897_296_494_307_695.0, 1), 897_296_494_307_695.0);
}

/// A double as round-answers.txt writes it: its 16 hexadecimal digits, or `=` for the value.
fn round_cell(text: &str, itself: f64) -> f64 {
    if text == "=" {
        return itself;
    }
    f64::from_bits(u64::from_str_radix(text, 16).unwrap_or_else(|e| panic!("{text}: {e}")))
}

/// Each value PHP was asked to round, with its cells (php/tests/fixtures/`name`).
fn round_rows(name: &str) -> Vec<(Value, Vec<String>)> {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../php/tests/fixtures");
    std::fs::read_to_string(dir.join(name))
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| {
            let mut cells = l.split(' ');
            let value = cells.next().unwrap();
            let value = match value.strip_prefix("int:") {
                Some(n) => Value::Int(n.parse().unwrap()),
                None => Value::Float(round_cell(value, 0.0)),
            };
            (value, cells.map(str::to_owned).collect())
        })
        .collect()
}

/// `round()` of every value PHP 8.3 and PHP 8.4 to 8.6 were asked, by both rules, and by an app
/// that admits both.
#[test]
fn round_answers_as_php() {
    let same = |a: f64, b: f64| a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan();
    let (mut rows, mut differ) = (0, 0);
    for (value, cells) in round_rows("round-answers.txt") {
        let float = php_rt::to_float(&value);
        for cell in cells {
            let parts: Vec<&str> = cell.split(':').collect();
            let places: i64 = parts[0].parse().unwrap();
            let old = round_cell(parts[1], float);
            let now = round_cell(parts[parts.len() - 1], float);
            rows += 1;
            let is_int = matches!(value, Value::Int(_)) && places >= 0;
            if !is_int {
                let got = (
                    php_round::round_83(float, places),
                    php_round::round_84(float, places),
                );
                assert!(same(got.0, old), "8.3 {float:e} {cell}: {}", got.0);
                assert!(same(got.1, now), "8.4 {float:e} {cell}: {}", got.1);
            }
            match php_rt::round_value(&value, places) {
                Ok(Value::Float(got)) => {
                    assert!(parts.len() == 2 && same(got, now), "{float:e} {cell}")
                }
                Ok(other) => panic!("{float:e} {cell}: {other:?}"),
                Err(_) => {
                    assert!(
                        parts.len() == 3 || float.is_nan(),
                        "{float:e} {cell} stopped"
                    );
                    differ += 1;
                }
            }
        }
    }
    assert_eq!((rows, differ), (48_788, 12_888));
}

/// `number_format($value, $places, '.', ',')` of the values PHP 8.3 and PHP 8.4 to 8.6 were asked:
/// `places:text`, and `places:8.3's text:8.4's text` where they differ.
#[test]
fn number_format_answers_as_php() {
    use php_round::Rounding;
    let (dot, comma) = (s("."), s(","));
    let (mut rows, mut differ) = (0, 0);
    for (value, cells) in round_rows("number-format-answers.txt") {
        for cell in cells {
            let parts: Vec<&str> = cell.split(':').collect();
            let places: i64 = parts[0].parse().unwrap();
            let (old, now) = (parts[1], parts[parts.len() - 1]);
            rows += 1;
            if let Value::Float(f) = value {
                for (php, want) in [(Rounding::Php83, old), (Rounding::Php84, now)] {
                    let got = php_rt::number_format_on(php, f, places, &dot, &comma);
                    assert_eq!(got.to_string(), want, "{php:?} {f:e} {cell}");
                }
            }
            match php_rt::number_format_value(&value, places, &dot, &comma) {
                Ok(got) => assert_eq!((got.to_string().as_str(), old), (now, now), "{cell}"),
                Err(_) => {
                    assert_eq!(parts.len(), 3, "{value:?} {cell} stopped");
                    differ += 1;
                }
            }
        }
    }
    assert!(
        rows > 10_000 && differ > 1_000,
        "{rows} rows, {differ} differ"
    );
}

#[test]
fn round_is_php_8_4s() {
    let cases: &[(f64, i64, f64)] = &[
        (0.285, 2, 0.29),
        (1.005, 2, 1.01),
        (-2.5, 0, -3.0),
        (0.499_999_999_999_999_94, 0, 0.0),
        (5.055, 2, 5.06),
        (1.955, 2, 1.96),
        (1_234_567.891, -3, 1_235_000.0),
        (2.675, 2, 2.68),
        (3.0, 0, 3.0),
    ];
    for (v, p, want) in cases {
        assert_eq!(php_round::round_84(*v, *p), *want, "round({v}, {p})");
    }
    assert_eq!(
        php_rt::number_format(1_234_567.891, 0, &s("."), &s(","))
            .unwrap()
            .to_string(),
        "1,234,568"
    );
    assert_eq!(
        php_rt::number_format(1_234_567.891, 2, &s("."), &s(","))
            .unwrap()
            .to_string(),
        "1,234,567.89"
    );
    assert_eq!(
        php_rt::number_format(-0.4, 0, &s("."), &s(","))
            .unwrap()
            .to_string(),
        "0"
    );
    assert_eq!(
        php_rt::number_format(0.5, 0, &s("."), &s(","))
            .unwrap()
            .to_string(),
        "1"
    );
    assert_eq!(
        php_rt::number_format(-1234.567, 2, &s(","), &s("."))
            .unwrap()
            .to_string(),
        "-1.234,57"
    );
    // From 23 places on PHP reads the rounded number back from text, which drops a zero's sign.
    for places in [-23, -100] {
        assert_eq!(
            php_rt::round(-1.5, places).unwrap().to_bits(),
            0,
            "round(-1.5, {places})"
        );
    }
    assert_eq!(
        php_rt::round(-1.5, -22).unwrap().to_bits(),
        (-0.0_f64).to_bits()
    );
    // A negative count of decimals rounds to tens, hundreds, ... (PHP 8.4).
    assert_eq!(
        php_rt::number_format(-1234.5, -2, &s("."), &s(","))
            .unwrap()
            .to_string(),
        "-1,200"
    );
    assert_eq!(
        php_rt::number_format(f64::NEG_INFINITY, 0, &s("."), &s(","))
            .unwrap()
            .to_string(),
        "inf"
    );
}

#[test]
fn sprintf_is_phps() {
    let args = [
        Value::Float(1.005),
        Value::Float(0.25),
        Value::Float(0.000_122_070_312_5),
        Value::Float(2.5),
        Value::Float(0.35),
        Value::Float(12.3456),
        Value::Float(0.000_123_456),
        Value::Float(3.08159),
        Value::from("ab"),
        Value::from("cd"),
        Value::Int(5),
        Value::Int(-42),
        Value::Int(255),
        Value::Int(255),
        Value::Int(5),
        Value::Int(8),
        Value::Int(-1),
        Value::Int(65),
        Value::Float(0.1 + 0.2),
        Value::Float(-3.04159),
    ];
    let out = php_rt::sprintf(
        &s("%.2f|%.1f|%.12f|%.0f|%.1f|%e|%.3e|%5.1f|%-6s|%'*8s|%+d|%05d|%x|%X|%b|%o|%u|%c|%s|%10.4f"),
        &args,
    )
    .unwrap();
    assert_eq!(
        out.to_string(),
        "1.00|0.2|0.000122070312|2|0.3|1.234560e+1|1.235e-4|  3.1|ab    |******cd|+5|-0042|ff|FF|101|10|18446744073709551615|A|0.3|   -3.0416"
    );
}

#[test]
fn integers_follow_php() {
    use php_rt::*;
    assert!(matches!(div(&Value::Int(7), &Value::Int(2)).unwrap(), Value::Float(f) if f == 3.5));
    assert!(matches!(
        div(&Value::Int(7), &Value::Int(7)).unwrap(),
        Value::Int(1)
    ));
    assert!(matches!(
        add(&Value::Int(i64::MAX), &Value::Int(1)).unwrap(),
        Value::Float(_)
    ));
    assert!(int_add(i64::MAX, 1).is_err());
    assert_eq!(int_mod(-7, 3).unwrap(), -1);
    assert_eq!(int_mod(i64::MIN, -1).unwrap(), 0);
    assert_eq!(intdiv(-7, 2).unwrap(), -3);
    assert_eq!(intdiv(1, 0).unwrap_err().class, "DivisionByZeroError");
    assert_eq!(shr(-8, 1).unwrap(), -4);
    assert_eq!(shl(1, 64).unwrap(), 0);
    assert_eq!(shr(-1, 70).unwrap(), -1);
    assert_eq!(shl(1, -1).unwrap_err().class, "ArithmeticError");
    assert_eq!(to_int(&Value::from("12abc")).unwrap(), 12);
    assert_eq!(to_int(&Value::from(" 12")).unwrap(), 12);
    assert_eq!(to_int(&Value::from("1e3")).unwrap(), 1000);
    assert_eq!(float_to_int(-1.9).unwrap(), -1);
    assert!(loose_eq(&Value::from("10"), &Value::from("1e1")));
    assert!(!loose_eq(&Value::Int(0), &Value::from("a")));
    assert!(loose_eq(&Value::Null, &Value::Bool(false)));
    assert_eq!(compare(&Value::from("abc"), &Value::from("abd")), -1);
    assert!(matches!(
        hexdec(&s("ffffffff")).unwrap(),
        Value::Int(4_294_967_295)
    ));
    assert!(matches!(hexdec(&s("zz10")).unwrap(), Value::Int(16)));
}

/// PHP 8.4's `(int)` of a string (`zval_get_long`): a number that doesn't fit an int saturates
/// to the nearest end, written as an integer or as a float (`zend_dval_to_lval_cap`); an infinite
/// one is 0. `int_casts_match_php` checks the table against PHP itself.
const INT_CASTS: &[(&str, i64)] = &[
    ("9223372036854775807", i64::MAX),
    ("9223372036854775808", i64::MAX),
    ("-9223372036854775808", i64::MIN),
    ("-9223372036854775809", i64::MIN),
    ("99999999999999999999abc", i64::MAX),
    ("1e19", i64::MAX),
    ("-1e19", i64::MIN),
    ("1e30", i64::MAX),
    ("-1e30", i64::MIN),
    ("-1e19abc", i64::MIN),
    ("9.2233720368547758e18", i64::MAX),
    ("-9.2233720368547758e18", i64::MIN),
    ("1e1000", 0),
    ("-1e1000", 0),
    (" 42 ", 42),
    ("\t\n 42", 42),
    ("-0.5", 0),
    ("4.9", 4),
    ("-4.9e1", -49),
    ("12.", 12),
    ("-12.", -12),
    (".5", 0),
    ("1e3", 1000),
    ("1.5e3", 1500),
    (" 1e5abc", 100_000),
    ("12abc", 12),
    ("0x1A", 0),
    ("1_000", 1),
    ("1e", 1),
    ("abc", 0),
    ("", 0),
    ("+7", 7),
    ("-", 0),
    (".", 0),
    ("0000000000000000000001", 1),
];

/// An `int` parameter without `strict_types`, given a string (`zend_parse_arg_long_weak`): a
/// numeric string whose number fits an int; anything else is PHP's `TypeError` (`None`), an
/// integer or a float that doesn't fit included. (A string with a fraction converts too, with a
/// deprecation: those are in `FRACTION_INT_PARAMS`.)
const INT_PARAMS: &[(&str, Option<i64>)] = &[
    ("12", Some(12)),
    (" 12 ", Some(12)),
    ("\t\n 42", Some(42)),
    ("+7", Some(7)),
    ("12.", Some(12)),
    ("-12.", Some(-12)),
    ("1e3", Some(1000)),
    ("1.5e3", Some(1500)),
    ("-4.9e1", Some(-49)),
    ("0000000000000000000001", Some(1)),
    ("9223372036854775807", Some(i64::MAX)),
    ("9223372036854775808", None),
    ("-9223372036854775808", Some(i64::MIN)),
    // Read as a float, which rounds to -2^63 and so fits.
    ("-9223372036854775809", Some(i64::MIN)),
    ("1e19", None),
    ("-1e19", None),
    ("1e30", None),
    ("-1e30", None),
    ("9.2233720368547758e18", None),
    ("-9.2233720368547758e18", Some(i64::MIN)),
    ("1e1000", None),
    ("-1e1000", None),
    ("12abc", None),
    (" 1e5abc", None),
    ("99999999999999999999abc", None),
    ("0x1A", None),
    ("1_000", None),
    ("1e", None),
    ("abc", None),
    ("", None),
    ("-", None),
    (".", None),
];

/// A string with a fraction into an `int` parameter without `strict_types`: truncated toward
/// zero where the float fits an int, with PHP's deprecation (which Laravel only logs).
/// [`php_rt::parse_arg_int_weak`] follows these (a handler's `int` route parameter);
/// `coerce_int` doesn't take them.
const FRACTION_INT_PARAMS: &[(&str, Option<i64>)] = &[
    ("1.5", Some(1)),
    ("-1.5", Some(-1)),
    (".5", Some(0)),
    ("-0.5", Some(0)),
    (" 2.75 ", Some(2)),
    ("1.5e0", Some(1)),
    ("2.5e-1", Some(0)),
    ("-9223372036854775808.5", Some(i64::MIN)),
    ("9223372036854775807.5", None),
    ("1.5abc", None),
];

#[test]
fn int_casts_and_int_parameters_follow_php() {
    for &(text, want) in INT_CASTS {
        assert_eq!(
            php_rt::to_int(&Value::from(text)).unwrap(),
            want,
            "(int) {text:?}"
        );
    }
    for &(text, want) in INT_PARAMS.iter().chain(FRACTION_INT_PARAMS) {
        assert_eq!(
            php_rt::parse_arg_int_weak(text.as_bytes()),
            want,
            "int argument {text:?}"
        );
    }
    let param = |v: Value| php_rt::coerce_int(v).map_err(|e| e.class);
    for &(text, want) in INT_PARAMS {
        match want {
            Some(n) => assert_eq!(param(Value::from(text)), Ok(n), "int parameter {text:?}"),
            None => assert_eq!(
                param(Value::from(text)),
                Err("TypeError".to_owned()),
                "int parameter {text:?}"
            ),
        }
    }
    // A float into an int parameter: it has to fit an int too.
    for (f, want) in [
        (3.0, Some(3)),
        (1e30, None),
        (-1e30, None),
        (9.223_372_036_854_776e18, None),
        (-9.223_372_036_854_776e18, Some(i64::MIN)),
        (f64::INFINITY, None),
        (f64::NAN, None),
    ] {
        let got = param(Value::Float(f));
        match want {
            Some(n) => assert_eq!(got, Ok(n), "int parameter {f:e}"),
            None => assert_eq!(got, Err("TypeError".to_owned()), "int parameter {f:e}"),
        }
    }
}

#[test]
fn int_casts_match_php() {
    if !Command::new("php")
        .arg("-v")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        eprintln!("php isn't installed: skipped");
        return;
    }
    let cases = serde_json::json!({
        "casts": INT_CASTS.iter().map(|(text, _)| *text).collect::<Vec<_>>(),
        "params": INT_PARAMS.iter().chain(FRACTION_INT_PARAMS).map(|(text, _)| *text).collect::<Vec<_>>(),
    });
    // No strict_types: the parameter converts in PHP's weak mode.
    let script = r#"<?php
$cases = json_decode(file_get_contents($argv[1]), true);
$param = static fn (int $x): int => $x;
foreach ($cases['casts'] as $text) {
    echo (int) $text, "\n";
}
foreach ($cases['params'] as $text) {
    try {
        echo $param($text), "\n";
    } catch (\TypeError) {
        echo "TypeError\n";
    }
}
"#;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ints.php");
    let data = dir.path().join("ints.json");
    std::fs::write(&path, script).unwrap();
    std::fs::write(&data, cases.to_string()).unwrap();
    let out = Command::new("php")
        .arg("-d")
        .arg("display_errors=stderr")
        .arg(&path)
        .arg(&data)
        .output()
        .expect("php");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let php = String::from_utf8_lossy(&out.stdout);
    let want: Vec<String> = INT_CASTS
        .iter()
        .map(|(_, n)| n.to_string())
        .chain(
            INT_PARAMS
                .iter()
                .chain(FRACTION_INT_PARAMS)
                .map(|(_, n)| n.map_or_else(|| "TypeError".to_owned(), |n| n.to_string())),
        )
        .collect();
    let got: Vec<&str> = php.lines().collect();
    assert_eq!(got.len(), want.len());
    let texts = INT_CASTS.iter().map(|(t, _)| format!("(int) {t:?}")).chain(
        INT_PARAMS
            .iter()
            .chain(FRACTION_INT_PARAMS)
            .map(|(t, _)| format!("int parameter {t:?}")),
    );
    for ((text, got), want) in texts.zip(got).zip(&want) {
        assert_eq!(got, want, "{text}: PHP and the table differ");
    }
}

#[test]
fn mt_rand_is_phps() {
    php_rt::mt_srand(42, php_rt::MT_RAND_MT19937);
    assert_eq!(php_rt::mt_rand(), 804_318_771);
    assert_eq!(php_rt::mt_rand(), 1_710_563_033);
    assert_eq!(php_rt::mt_rand_range(1, 6).unwrap(), 5);
    assert_eq!(
        php_rt::mt_rand_range(0, i64::MAX).unwrap(),
        4_279_532_807_823_660_302
    );
    assert_eq!(php_rt::mt_rand_range(-5, 5).unwrap(), 5);
    php_rt::mt_srand(42, php_rt::MT_RAND_PHP);
    assert_eq!(php_rt::mt_rand(), 1_354_439_493);
    assert_eq!(php_rt::mt_rand_range(1, 100).unwrap(), 80);
}

#[test]
fn hashes_and_encodings() {
    assert_eq!(
        php_rt::hash(&s("sha256"), &s("abc"), false)
            .unwrap()
            .to_string(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        php_rt::hash_hmac(
            &s("sha256"),
            &s("what do ya want for nothing?"),
            &s("Jefe"),
            false
        )
        .unwrap()
        .to_string(),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
    let long_key = Str::from(vec![0xaa_u8; 131]);
    assert_eq!(
        php_rt::hash_hmac(
            &s("sha256"),
            &s("Test Using Larger Than Block-Size Key - Hash Key First"),
            &long_key,
            false
        )
        .unwrap()
        .to_string(),
        "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
    );
    assert_eq!(
        php_rt::base64_encode(&Str::new(b"\xff\xfe\x00abc")).to_string(),
        "//4AYWJj"
    );
    assert!(
        matches!(php_rt::base64_decode(&s("-_8="), false), Value::Str(x) if x.is_empty() || x.len() == 1)
    );
    let v = php_rt::list(vec![
        Value::from("a/b"),
        Value::from("é"),
        Value::from("\u{1F600}"),
        Value::from("\u{1}"),
        Value::from("\"\\"),
        Value::Float(1.0),
        Value::empty_array(),
        php_rt::array_lit(vec![(Some(Value::from("x")), Value::Int(1))]).unwrap(),
        php_rt::array_lit(vec![(Some(Value::Int(1)), Value::Int(1))]).unwrap(),
        Value::Float(-0.0),
    ]);
    // Without JSON_UNESCAPED_UNICODE PHP escapes every non-ASCII character, as UTF-16.
    assert_eq!(
        json(&v, 0),
        r#"["a\/b","\u00e9","\ud83d\ude00","\u0001","\"\\",1,[],{"x":1},{"1":1},-0]"#
    );
    assert_eq!(
        json(&v, php_rt::JSON_UNESCAPED_UNICODE),
        r#"["a\/b","é","😀","\u0001","\"\\",1,[],{"x":1},{"1":1},-0]"#
    );
    let decoded = php_rt::json_decode_assoc(&s(
        r#"{"a":1,"b":[1,2.0,"x"],"c":12345678901234567890,"d":null,"0":true}"#,
    ));
    assert_eq!(
        json(&decoded, php_rt::JSON_PRESERVE_ZERO_FRACTION),
        r#"{"a":1,"b":[1,2.0,"x"],"c":1.2345678901234567e+19,"d":null,"0":true}"#
    );
}

/// A deterministic spread of floats: integers, halves, tiny and huge values, and noise.
fn sample_floats() -> Vec<f64> {
    let mut out = Vec::new();
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for i in 0..6000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let unit = (x >> 11) as f64 / (1u64 << 53) as f64;
        let v = match i % 8 {
            0 => (unit * 2000.0).round() / 200.0,
            1 => unit * 10f64.powi((i % 40) - 20),
            2 => -(unit * 1e6).round() / 1000.0 - 0.0005,
            3 => (x >> 40) as f64 / 4_294_967_296.0,
            4 => (unit - 0.5) * 1e18,
            // Exact quarters near 2^50: the shortest form ties between two last digits.
            5 => (x >> 13) as f64 + [0.25, 0.75, 0.5, 0.125][(x & 3) as usize],
            // 15-digit integers: `precision=14` drops one digit, a 5 is a tie.
            6 => (100_000_000_000_000 + (x >> 12) % 900_000_000_000_000) as f64,
            _ => f64::from_bits(x & 0x7fef_ffff_ffff_ffff),
        };
        out.push(v);
    }
    out
}

#[test]
fn matches_php_on_generated_values() {
    if !Command::new("php")
        .arg("-v")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        eprintln!("php isn't installed: skipped");
        return;
    }
    let version = Command::new("php")
        .args(["-r", "echo PHP_VERSION_ID;"])
        .output()
        .expect("php");
    let rule = match String::from_utf8_lossy(&version.stdout).parse::<u32>() {
        Ok(id) if id >= 80_400 => php_round::Rounding::Php84,
        Ok(id) if id >= 80_300 => php_round::Rounding::Php83,
        other => {
            eprintln!("PHP {other:?} isn't one the runtime follows: skipped");
            return;
        }
    };
    let floats = sample_floats();
    let mut rust = String::new();
    for f in &floats {
        let r = |p: i64| php_rt::float_to_string(rule.round(*f, p));
        rust.push_str(&format!(
            "{}|{}|{}|{}|{}|{}|{}|{}\n",
            php_rt::float_to_string(*f),
            json(&Value::Float(*f), php_rt::JSON_PRESERVE_ZERO_FRACTION),
            r(0),
            r(2),
            r(-2),
            php_rt::sprintf(&s("%.6f|%.3e"), &[Value::Float(*f), Value::Float(*f)]).unwrap(),
            php_rt::number_format_on(rule, *f, 2, &s("."), &s(",")),
            php_rt::number_format_on(rule, *f, -2, &s(","), &s(" "))
        ));
    }
    php_rt::mt_srand(20_261_202, php_rt::MT_RAND_MT19937);
    for i in 0..500_i64 {
        let max = [1, 6, 255, 1000, 4_294_967_295, 4_294_967_296, i64::MAX][(i % 7) as usize];
        rust.push_str(&format!(
            "{}\n",
            php_rt::mt_rand_range(-(i % 3), max).unwrap()
        ));
    }
    let numbers: Vec<String> = floats.iter().map(|f| format!("{f:e}")).collect();
    let script = format!(
        r#"<?php
$floats = [{}];
foreach ($floats as $f) {{
    $f = (float) $f;
    echo (string) $f, '|', json_encode($f, JSON_PRESERVE_ZERO_FRACTION), '|', (string) round($f), '|', (string) round($f, 2), '|', (string) round($f, -2), '|', sprintf('%.6f|%.3e', $f, $f), '|', number_format($f, 2), '|', number_format($f, -2, ',', ' '), "\n";
}}
mt_srand(20261202);
$maxes = [1, 6, 255, 1000, 4294967295, 4294967296, PHP_INT_MAX];
for ($i = 0; $i < 500; $i++) {{
    echo mt_rand(-($i % 3), $maxes[$i % 7]), "\n";
}}
"#,
        numbers.join(",")
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.php");
    std::fs::File::create(&path)
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    let out = Command::new("php").arg(&path).output().expect("php");
    assert!(out.status.success());
    let php = String::from_utf8_lossy(&out.stdout);
    for (i, (r, p)) in rust.lines().zip(php.lines()).enumerate() {
        assert_eq!(
            r,
            p,
            "line {i}: {}",
            floats.get(i).map_or(String::new(), |f| format!("{f:e}"))
        );
    }
    assert_eq!(rust.lines().count(), php.lines().count());
}

/// A float as `var_export` writes it in the float tables (`exact`): `NAN`, `INF`, `-INF`, or a
/// number Rust parses (`1.0E+25`, `-0.0`).
fn exported_float(text: &str) -> f64 {
    match text {
        "NAN" => f64::NAN,
        "INF" => f64::INFINITY,
        "-INF" => f64::NEG_INFINITY,
        _ => text.parse().unwrap_or_else(|e| panic!("{text}: {e}")),
    }
}

/// The two float writers against the shared tables PHP wrote: the number in every JSON answer is
/// `float_repr` (json_encode, serialize_precision -1), every text answer is `float_to_string`
/// (precision 14), and so is the text Laravel binds for a float write
/// (php/tests/fixtures/float-answers.json `values`, php/tests/fixtures/float-writes.json `bound`).
#[test]
fn float_writers_match_the_float_tables() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../php/tests/fixtures");
    let table = |name: &str| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(dir.join(name)).unwrap()).unwrap()
    };
    let answers = table("float-answers.json");
    let rows = answers["values"].as_array().unwrap();
    for row in rows {
        let exact = row["exact"].as_str().unwrap();
        let f = exported_float(exact);
        let cells = &row["cells"];
        let body = |shape: &str| -> &str {
            cells[shape]["body"]
                .as_str()
                .unwrap_or_else(|| panic!("{exact} {shape}: no body"))
        };
        let text = php_rt::float_to_string(f);
        for shape in ["plain", "string", "blade_echo"] {
            assert_eq!(text, body(shape), "{exact} {shape}");
        }
        for shape in ["interpolated", "concat"] {
            assert_eq!(format!("v={text}"), body(shape), "{exact} {shape}");
        }
        if f.is_finite() {
            let repr = php_rt::float_repr(f);
            assert_eq!(format!("{{\"v\":{repr}}}"), body("json"), "{exact} json");
            assert_eq!(
                format!("{{\"v\":{repr}}}"),
                body("encoded"),
                "{exact} encoded"
            );
            assert_eq!(repr, body("blade_json"), "{exact} blade_json");
        } else {
            assert!(
                cells["json"]["thrown"].is_object(),
                "{exact}: PHP's json answer throws"
            );
            assert_eq!("", body("encoded"), "{exact} encoded");
            assert_eq!("", body("blade_json"), "{exact} blade_json");
        }
    }
    assert_eq!(rows.len(), 47);
    let writes = table("float-writes.json");
    let rows = writes["values"].as_array().unwrap();
    for row in rows {
        let exact = row["exact"].as_str().unwrap();
        assert_eq!(
            php_rt::float_to_string(exported_float(exact)),
            row["bound"].as_str().unwrap(),
            "{} {exact}: the text Laravel binds",
            row["driver"]
        );
    }
    assert_eq!(rows.len(), 94);
}

/// A `..` in a list that names no range is PHP's warning, which Laravel throws.
#[test]
fn a_bad_range_of_trims_list_is_phps_warning() {
    for (list, why) in [
        ("..a", ", no character to the left of '..'"),
        ("...", ", no character to the left of '..'"),
        ("a..", ", no character to the right of '..'"),
        ("b..a", ", '..'-range needs to be incrementing"),
        ("a..b..c", ""),
    ] {
        let e = php_rt::ltrim(&s("abc"), Some(&s(list))).unwrap_err();
        assert_eq!(
            (e.class.as_str(), e.message.as_str()),
            (
                "ErrorException",
                format!("ltrim(): Invalid '..'-range{why}").as_str()
            ),
            "{list}"
        );
    }
    let ends = php_rt::trim(&s("cab.b"), Some(&s("a..c.")));
    assert_eq!(ends.unwrap(), s(""));
}
