//! Redirects with what they leave in the session: `tests/fixtures/redirect-flash.json` is Laravel's
//! own answers to the fixture's controller (redirect-flash.php writes it).

use laravel::testing::MakesHttpRequests;
use serde_json::{Map, Value};

fn app() -> laravel::Application {
    crate::routes_app(&[])
}

/// laravel-rust's own redirect after a failed `validate()` keeps the body's input only, in the
/// default bag, so these answer 501 on this target.
const REFUSED: [&str; 2] = [
    "/flash/store?name=Al&email=no&password=secret&password_confirmation=x&current_password=y&page=2",
    "/flash/store?_error_bag=login",
];

/// A JSON list as the object of its indexes: both are one PHP array.
fn php_array(v: &Value) -> Value {
    match v {
        Value::Array(items) => Value::Object(
            items
                .iter()
                .enumerate()
                .map(|(i, item)| (i.to_string(), php_array(item)))
                .collect(),
        ),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(k, item)| (k.clone(), php_array(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The same keys, each with the same value in the same order.
fn same(kept: &Map<String, Value>, want: &Value) -> bool {
    let text = |v: &Value| php_array(v).to_string();
    let want = want.as_object().unwrap();
    kept.len() == want.len()
        && kept
            .iter()
            .all(|(k, v)| want.get(k).is_some_and(|w| text(v) == text(w)))
}

#[laravel::test(app = app)]
async fn redirects_and_their_flash_answer_as_php(app: laravel::Application) {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/redirect-flash.json")).unwrap();
    assert_eq!(cases.len(), 51);

    let mut wrong = Vec::new();
    for case in &cases {
        let get = |path: &str| {
            app.request(laravel::http::Method::GET, path)
                .header("host", "localhost")
                .header("accept", "text/html")
        };
        let mut cookies = Vec::new();
        if let Some(before) = case["before"].as_str() {
            let page = get(before).await;
            assert_eq!(page.status().as_u16(), 200, "{case}");
            for value in page.headers().get_all("set-cookie") {
                let text = value.to_str().unwrap();
                cookies.push(text.split(';').next().unwrap().to_owned());
            }
        }
        let mut request = get(case["path"].as_str().unwrap());
        if !cookies.is_empty() {
            request = request.header("cookie", cookies.join("; "));
        }
        if let Some(referer) = case["referer"].as_str() {
            request = request.header("referer", referer);
        }
        if let Some(sent) = case["sent"].as_str() {
            request = request
                .header("content-type", "application/json")
                .body(sent.to_owned());
        }
        let response = request.await;
        let location = response
            .headers()
            .get("location")
            .map(|v| v.to_str().unwrap().to_owned());
        let mut kept = Map::new();
        for key in [
            "_old_input",
            "count",
            "errors",
            "list",
            "note",
            "status",
            "success",
        ] {
            if let Some(value) = response.session(key) {
                kept.insert(key.to_owned(), value.clone());
            }
        }
        let status = response.status().as_u16();
        // laravel-rust doesn't leave out a key written with the dots of a `dontFlash()` path.
        let dotted = case["sent"]
            .as_str()
            .is_some_and(|sent| sent.contains("card.cvc"));
        if dotted || REFUSED.contains(&case["path"].as_str().unwrap()) {
            assert_eq!(status, 501, "{case}");
            continue;
        }
        // `->with('note', null)` leaves the key; PHP's reader sees null either way.
        let want = &case["session"];
        if u64::from(status) != case["status"].as_u64().unwrap()
            || location.as_deref() != case["location"].as_str()
            || !same(&kept, want)
        {
            wrong.push(format!(
                "{} {} after {}, referer {}\n  got  {status} {location:?} {}\n  want {} {} {want}",
                case["path"],
                case["sent"],
                case["before"],
                case["referer"],
                Value::Object(kept),
                case["status"],
                case["location"],
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
