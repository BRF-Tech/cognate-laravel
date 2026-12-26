//! `$request->validate()`: `tests/fixtures/rules.json` is Laravel's own answers to every rule with
//! values of every JSON type (rules.php writes it), and `nested.json` its answers to keys with dots
//! and `*`. The generated validator gives each of them, or answers 501 for a reason listed here.

use std::collections::BTreeMap;

use app::http::rules::{Rule, Rules, check, input};
use serde_json::{Map, Value};

fn app() -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "orders"),
        ("DATABASE_URL", "sqlite::memory:"),
        ("DB_WRITE_URL", ""),
        ("DB_READ_HOSTS", ""),
    ])
}

/// PHP's `===` on what the answers hold: `7` and `7.0` differ.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            // PHP writes 7.0 as `7`, and so does the app's JSON.
            a.as_f64() == b.as_f64()
                && (a.as_i64() == b.as_i64() || a.is_f64() || b.is_f64())
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|((j, a), (k, b))| j == k && same(a, b))
        }
        _ => a == b,
    }
}

fn texts(value: &Value) -> &'static [(&'static str, &'static str)] {
    let pairs: Vec<(&str, &str)> = value
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (leak(k), leak(v.as_str().unwrap())))
        .collect();
    pairs.leak()
}

fn leak(text: &str) -> &'static str {
    text.to_owned().leak()
}

#[laravel::test(app = app)]
async fn every_rule_answers_as_php_or_says_why_not(app: laravel::Application) {
    let _ = &app;
    let mut failed = 0;
    // The rows rules.php has.
    for sql in [
        "CREATE TABLE barges (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL)",
        "INSERT INTO barges (id, name) VALUES (1, 'rope'), (7, 'tin')",
    ] {
        laravel::db::default_connection()
            .unwrap()
            .query(laravel::db::AssertSqlSafe(sql.to_owned()))
            .unprepared()
            .await
            .unwrap();
    }
    for (name, text) in [
        ("rules.json", include_str!("../../fixtures/rules.json")),
        ("nested.json", include_str!("../../fixtures/nested.json")),
    ] {
        let wrong = answers_as_php(text).await;
        for line in wrong.iter().take(1000) {
            println!("WRONG {name} {line}");
        }
        failed += wrong.len();
    }
    assert!(failed == 0, "{failed} answers that aren't PHP's");
}

/// What `check` answers otherwise than the table of PHP's answers, a 501 aside.
async fn answers_as_php(text: &str) -> Vec<String> {
    let table: Value = serde_json::from_str(text).unwrap();
    let bodies: Vec<Map<String, Value>> = table["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| match serde_json::from_str(b.as_str().unwrap()).unwrap() {
            Value::Object(o) => input(o),
            // A list, or `(array) 7`.
            Value::Array(a) => input((0..).zip(a).map(|(i, v): (usize, _)| (i.to_string(), v)).collect()),
            one => input(Map::from_iter([("0".to_owned(), one)])),
        })
        .collect();
    let answers = table["answers"].as_array().unwrap();
    let mut left: BTreeMap<String, usize> = BTreeMap::new();
    let mut wrong = Vec::new();
    let mut exact = 0;
    for set in table["sets"].as_array().unwrap() {
        let mut fields: Vec<(&str, &[Rule])> = Vec::new();
        // PHP writes no rules as `[]`.
        let keyed: Vec<(String, &Value)> = match &set["rules"] {
            Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), v)).collect(),
            Value::Array(a) => (0..).zip(a).map(|(i, v): (usize, _)| (i.to_string(), v)).collect(),
            _ => Vec::new(),
        };
        for (key, rules) in &keyed {
            let list: Vec<Rule> = match rules {
                Value::String(s) => s.split('|').map(|r| Rule::Text(leak(r))).collect(),
                rules => rules
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| Rule::Text(leak(r.as_str().unwrap())))
                    .collect(),
            };
            fields.push((leak(key), list.leak()));
        }
        let rules = Rules {
            fields: &fields,
            messages: texts(&set["messages"]),
            attributes: texts(&set["attributes"]),
            unread: None,
            lines: None,
        };
        for case in set["cases"].as_array().unwrap() {
            let at = |i: usize| case[i].as_u64().map(|n| n as usize);
            let data = &bodies[at(0).unwrap()];
            let php = &answers[at(1).unwrap()];
            let ours = match check(&rules, data, &Vec::new(), &[]).await {
                Err(error) => {
                    if error.status().as_u16() != 501 {
                        wrong.push(format!("{} {}: {error}", set["rules"], Value::from(data.clone())));
                        continue;
                    }
                    *left.entry(error.to_string()).or_default() += 1;
                    continue;
                }
                Ok(Ok(data)) if data.is_empty() => (200, Value::Array(Vec::new())),
                Ok(Ok(data)) => (200, Value::Object(data)),
                Ok(Err(invalid)) => (422, serde_json::to_value(invalid.errors()).unwrap()),
            };
            let is = |php: &Value| {
                let body: Value = serde_json::from_str(php[1].as_str().unwrap()).unwrap_or_default();
                let status = php[0].as_u64().unwrap();
                status == ours.0 && same(&ours.1, if status == 422 { &body["errors"] } else { &body })
            };
            // Where Laravel 12 and 13 differ, neither answer is right for both.
            if is(php) && at(2).is_none() {
                exact += 1;
            } else {
                wrong.push(format!("{} {}: PHP {php}, here {ours:?}", set["rules"], Value::from(data.clone())));
            }
        }
    }
    println!("{exact} as PHP, {} left, {} wrong", left.values().sum::<usize>(), wrong.len());
    for (why, count) in &left {
        println!("LEFT {count} {why}");
    }
    wrong
}

/// `tests/fixtures/input-trim.json` is what `Str::trim()` takes off of all of Unicode, and what
/// `TrimStrings` and `ConvertEmptyStringsToNull` leave of an input (input-trim.php writes it).
#[test]
fn input_is_trimmed_as_php_trims_it() {
    let table: Value = serde_json::from_str(include_str!("../../fixtures/input-trim.json")).unwrap();
    let mut trims: Vec<[u32; 2]> = Vec::new();
    for c in '\0'..=char::MAX {
        if app::php::trimmed("name", &format!("{c}a{c}")) == "a" {
            match trims.last_mut() {
                Some([_, last]) if *last + 1 == c as u32 => *last += 1,
                _ => trims.push([c as u32; 2]),
            }
        }
    }
    assert_eq!(serde_json::json!(trims), table["trims"]);
    for case in table["cases"].as_array().unwrap() {
        let own = case["except"].as_array().unwrap().iter().map(|k| k.as_str().unwrap());
        let except: Vec<&str> = ["current_password", "password", "password_confirmation"]
            .into_iter()
            .chain(own)
            .collect();
        let left: Map<String, Value> = case["input"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), app::php::cleaned_but(&except, k, v.clone())))
            .collect();
        assert_eq!(Value::Object(left), case["output"], "{case}");
    }
}

/// `current_password`: the hash is PHP's (`password_hash()`), the message Laravel's own.
#[tokio::test]
async fn a_current_password_is_the_users() {
    const HASH: &str = "$2y$04$sYPRp0L75v7aI0Hay8/04./sYjhpyZKFAaT3gJ.nKqoep0PsXlnJe";
    let rules = |at| [Rule::Text("required"), Rule::Ignoring { rule: "current_password", column: "", at }];
    for (hash, sent, want) in [
        (HASH, "correct horse", Some(true)),
        (HASH, "Correct horse", Some(false)),
        // Nobody is logged in.
        ("", "correct horse", Some(false)),
        ("$2a$04$sYPRp0L75v7aI0Hay8/04./sYjhpyZKFAaT3gJ.nKqoep0PsXlnJe", "correct horse", None),
    ] {
        let list = rules(0);
        let rules = Rules {
            fields: &[("password", &list)],
            messages: &[],
            attributes: &[],
            unread: None,
            lines: None,
        };
        let data = Map::from_iter([("password".to_owned(), Value::from(sent))]);
        let got = check(&rules, &data, &Vec::new(), &[hash.to_owned()]).await;
        match want {
            None => assert_eq!(got.err().unwrap().status().as_u16(), 501),
            Some(true) => assert!(got.unwrap().is_ok(), "{hash} {sent}"),
            Some(false) => assert_eq!(
                serde_json::to_value(got.unwrap().unwrap_err().errors()).unwrap(),
                serde_json::json!({"password": ["The password is incorrect."]}),
                "{hash} {sent}"
            ),
        }
    }
}
