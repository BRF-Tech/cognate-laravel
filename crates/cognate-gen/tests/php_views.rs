//! What the generated views take from PHP, against PHP's own answers: a view's `<`, `<=`, `>` and
//! `>=` (`templates/laravel-rust/view_compare.rs`, php/tests/fixtures/view-comparisons.json).

#[allow(dead_code)]
#[path = "../templates/laravel-rust/php_round.rs"]
mod php_round;
#[path = "../templates/laravel-rust/php_rt.rs"]
mod php_rt;
#[path = "../templates/laravel-rust/php_version.rs"]
mod php_version;
#[path = "../templates/laravel-rust/view_compare.rs"]
mod view_compare;

/// The generated app's `src/php.rs` has these from the same source.
mod php {
    pub use crate::php_rt::{Numeric, float_to_string, numeric_prefix};
}

use view_compare::{Scalar, compares};

fn table(name: &str) -> serde_json::Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../php/tests/fixtures")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn a_view_compares_every_pair_as_php() {
    let table = table("view-comparisons.json");
    let values: Vec<Scalar> = table["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            let text = v[1].as_str().unwrap();
            match v[0].as_str().unwrap() {
                "null" => Scalar::Null,
                "bool" => Scalar::Bool(text == "true"),
                "int" => Scalar::Int(text.parse().unwrap()),
                "float" => Scalar::Float(text.parse().unwrap()),
                _ => Scalar::Text(text),
            }
        })
        .collect();
    let rows = table["rows"].as_array().unwrap();
    assert!(values.len() > 60 && rows.len() == values.len());
    let mut wrong = Vec::new();
    for (a, row) in values.iter().zip(rows) {
        let row = row.as_str().unwrap();
        assert_eq!(row.len(), values.len());
        for (b, php) in values.iter().zip(row.chars()) {
            let php = php.to_digit(16).unwrap();
            for (op, bit) in [("<", 1), ("<=", 2), (">", 4), (">=", 8)] {
                if compares(op, *a, *b) != (php & bit != 0) {
                    wrong.push(format!("{a:?} {op} {b:?} is {} in PHP", php & bit != 0));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}
