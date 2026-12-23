//! What PHP answers differently from 8.3 to 8.6 (`templates/laravel-rust/php_version.rs`), against
//! what PHP 8.3.37, 8.4.28, 8.5.14 and 8.6.1 answered (`php/tests/fixtures/php-versions.json`): an
//! app of one version gets that version's answer, and an app of all four gets the answer they share
//! or the 501, never one version's.

#[allow(dead_code)]
#[path = "../templates/laravel-rust/php_round.rs"]
mod php_round;
#[path = "../templates/laravel-rust/php_rt.rs"]
mod php_rt;
#[path = "../templates/laravel-rust/php_version.rs"]
mod php_version;

use php_rt::{Array, Key, PhpObject, Result, Str, Value};

/// An object of `class`, an enum's when it has a `case`.
#[derive(Debug, Clone)]
struct Object {
    class: &'static str,
    case: Option<&'static str>,
}

impl PhpObject for Object {
    fn class_name(&self) -> &'static str {
        self.class
    }
    fn public_props(&self) -> Array {
        Array::new()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn clone_value(&self) -> Value {
        Value::object(self.clone())
    }
    fn enum_case(&self) -> Option<&'static str> {
        self.case
    }
}

fn object(class: &'static str, case: Option<&'static str>) -> Value {
    Value::object(Object { class, case })
}

/// A value as the fixture writes it.
fn read(text: &str) -> Value {
    match text {
        "null" => return Value::Null,
        "true" => return Value::Bool(true),
        "false" => return Value::Bool(false),
        "a[]" => return Value::empty_array(),
        "a[i:0=>i:1]" => return php_rt::list(vec![Value::Int(1)]),
        "o:Plain" => return object("Plain", None),
        "o:Closure" => return object("Closure", None),
        "e:Suit::Hearts" => return object("Suit", Some("Hearts")),
        "e:Grade::Top" => return object("Grade", Some("Top")),
        "f:NAN" => return Value::Float(f64::NAN),
        _ => {}
    }
    let (kind, rest) = text.split_once(':').unwrap_or_else(|| panic!("{text}"));
    match kind {
        "s" => Value::from(rest),
        "x" => Value::Str(Str::from(
            (0..rest.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&rest[i..i + 2], 16).unwrap())
                .collect::<Vec<u8>>(),
        )),
        "i" => Value::Int(rest.parse().unwrap()),
        "f" => Value::Float(f64::from_bits(u64::from_str_radix(rest, 16).unwrap())),
        _ => panic!("{text}"),
    }
}

/// A value as the fixture writes it.
fn show(v: &Value) -> String {
    match v {
        Value::Null => "null".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => format!("i:{i}"),
        Value::Float(f) if f.is_nan() => "f:NAN".to_owned(),
        Value::Float(f) => format!("f:{:016x}", f.to_bits()),
        Value::Str(s) => match std::str::from_utf8(s.as_bytes()) {
            Ok(text) if !text.bytes().any(|c| c < b' ' || c == 0x7f) => format!("s:{text}"),
            _ => {
                let hex: String = s.as_bytes().iter().map(|c| format!("{c:02x}")).collect();
                format!("x:{hex}")
            }
        },
        Value::Array(a) => {
            let items: Vec<String> = a
                .iter()
                .map(|(k, v)| format!("{}=>{}", show(&k.to_value()), show(v)))
                .collect();
            format!("a[{}]", items.join(", "))
        }
        Value::Object(o) => format!("o:{}", o.class_name()),
    }
}

fn text(v: &Value) -> Str {
    match v {
        Value::Str(s) => s.clone(),
        other => panic!("{other:?} isn't a text"),
    }
}

fn int(v: &Value) -> i64 {
    match v {
        Value::Int(i) => *i,
        other => panic!("{other:?} isn't an int"),
    }
}

/// What the runtime answers.
fn call(op: &str, args: &[Value]) -> Result<Value> {
    let a = &args[0];
    let list = args.get(1).filter(|_| op.ends_with("trim")).map(text);
    Ok(match op {
        "match" => return Err(php_rt::unhandled_match(a)),
        "never" => return Err(php_rt::never_returned(&text(a).to_string())),
        "sprintf" => Value::Str(php_rt::sprintf(&text(a), &args[1..])?),
        "int" => Value::Int(php_rt::to_int(a)?),
        "string" => Value::Str(php_rt::to_str(a)?),
        "bool" => Value::Bool(php_rt::to_bool(a)?),
        "array" => php_rt::to_array(a)?,
        "key" => {
            let mut out = Array::new();
            out.insert(Key::from_value(a)?, Value::Int(1));
            Value::from(out)
        }
        "trim" => Value::Str(php_rt::trim(&text(a), list.as_ref())?),
        "rtrim" => Value::Str(php_rt::rtrim(&text(a), list.as_ref())?),
        "ltrim" => Value::Str(php_rt::ltrim(&text(a), list.as_ref())?),
        "explode" => php_rt::explode(&text(a), &text(&args[1]), None)?,
        "str_pad" => {
            let kind = args.get(3).map_or(1, int);
            Value::Str(php_rt::str_pad(
                &text(a),
                int(&args[1]),
                &text(&args[2]),
                kind,
            )?)
        }
        "array_rand" => php_rt::array_rand(a)?,
        "password_get_info" => {
            let cost = php_version::bcrypt_cost(text(a).as_bytes())?;
            let mut out = Array::new();
            let mut options = Array::new();
            if let Some(cost) = cost {
                options.insert(Key::Str(Str::from("cost")), Value::Int(cost));
            }
            for (key, value) in [
                ("algo", cost.map_or(Value::Null, |_| Value::from("2y"))),
                (
                    "algoName",
                    Value::from(cost.map_or("unknown", |_| "bcrypt")),
                ),
                ("options", Value::from(options)),
            ] {
                out.insert(Key::Str(Str::from(key)), value);
            }
            Value::from(out)
        }
        // Not in the runtime: what the cost it reads gives.
        "password_needs_rehash" => {
            Value::Bool(php_version::bcrypt_cost(text(a).as_bytes())? != Some(int(&args[1])))
        }
        "hexdec" => php_rt::hexdec(&text(a))?,
        "mod" => php_rt::modulo(a, &args[1])?,
        "<=>" => Value::Int(i64::from(php_rt::compare(a, &args[1]))),
        "==" => Value::Bool(php_rt::loose_eq(a, &args[1])),
        other => panic!("{other} isn't run"),
    })
}

fn answer(op: &str, args: &[Value]) -> String {
    match call(op, args) {
        Ok(v) => show(&v),
        Err(e) => format!("!{}: {}", e.class, e.message),
    }
}

#[test]
fn every_version_gets_its_own_answer() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../php/tests/fixtures/php-versions.json");
    let fixture: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    const EACH: [&[u32]; 4] = [&[83], &[84], &[85], &[86]];
    let (mut rows, mut stopped, mut wrong) = (0, 0, Vec::new());
    for case in fixture["cases"].as_array().unwrap() {
        let op = case["op"].as_str().unwrap();
        let args: Vec<Value> = case["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| read(a.as_str().unwrap()))
            .collect();
        let want: Vec<&str> = match &case["answers"] {
            serde_json::Value::String(all) => vec![all; 4],
            each => each
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap())
                .collect(),
        };
        rows += 1;
        for (php, want) in EACH.into_iter().zip(&want) {
            let got = php_version::on(php, || answer(op, &args));
            if got != *want {
                wrong.push(format!("{php:?} {case}: {got}, PHP {want}"));
            }
        }
        let all = answer(op, &args);
        if want.iter().all(|w| w == &want[0]) {
            if all != want[0] {
                wrong.push(format!("all {case}: {all}"));
            }
        } else {
            stopped += 1;
            if !all.starts_with("!Cognate\\NotTranslated: ") || !all.ends_with(php_version::WHY) {
                wrong.push(format!("all {case}: {all}, want the 501"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {rows}:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert_eq!((rows, stopped), (ROWS, DIFFER));
}

/// The fixture's cases, and those the versions answer differently.
const ROWS: usize = 1_064;
const DIFFER: usize = 206;
