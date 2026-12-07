//! The redirect routes' runtime (`templates/laravel-rust-0.1/redirect.rs`): PHP's
//! `RedirectController` and Symfony's `RedirectResponse`, against what Laravel 13.45 answered.
//!
//! `tests/fixtures/redirect-cases.json` holds each case (`Route::redirect($source, $destination,
//! $status)`, the request, the route parameters Laravel bound) with the `Location` PHP sent, or
//! `null` where PHP answered 500 (`UrlGenerationException`, `InvalidArgumentException`, Symfony's
//! `LogicException`). With `COGNATE_REDIRECT_PHP=<file>`, the test also reads the JSON lines a PHP
//! run of the same cases printed (status, `Location`, `Content-Type`, `Cache-Control`, body) and
//! compares every field.

#[path = "../templates/laravel-rust-0.1/redirect.rs"]
mod redirect;

use redirect::{redirect_location, redirect_page, redirect_status_ok};
use serde_json::Value;

fn cases() -> Vec<Value> {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/redirect-cases.json"),
    )
    .unwrap();
    serde_json::from_str::<Value>(&text)
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

fn params(case: &Value) -> Vec<(String, String)> {
    case["params"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
        .collect()
}

/// What the Rust handler answers: the `Location` and status, or `None` for a 500.
fn answer(case: &Value) -> Option<(String, u16)> {
    let status = case["status"].as_u64().unwrap() as u16;
    let destination = case["destination"].as_str().unwrap();
    match redirect_location(destination, &params(case)) {
        Ok(url) if !url.is_empty() && redirect_status_ok(status) => Some((url, status)),
        _ => None,
    }
}

#[test]
fn locations_are_the_ones_php_sent() {
    for case in cases() {
        let expected = case["location"].as_str().map(str::to_owned);
        assert_eq!(answer(&case).map(|(url, _)| url), expected, "case {case}");
    }
}

#[test]
fn the_page_is_symfonys() {
    assert_eq!(
        redirect_page("/notes/7"),
        "<!DOCTYPE html>\n<html>\n    <head>\n        <meta charset=\"UTF-8\" />\n        <meta http-equiv=\"refresh\" content=\"0;url='/notes/7'\" />\n\n        <title>Redirecting to /notes/7</title>\n    </head>\n    <body>\n        Redirecting to <a href=\"/notes/7\">/notes/7</a>.\n    </body>\n</html>"
    );
    assert!(redirect_page("/a&b%3C").contains("Redirecting to /a&amp;b%3C</title>"));
    assert!(redirect_page("x'y\"").contains("x&#039;y&quot;"));
}

/// Every field of a PHP run of the same cases (`COGNATE_REDIRECT_PHP`, written by the measurement
/// script on a synthetic Laravel app).
#[test]
fn every_field_matches_a_php_run() {
    let Ok(file) = std::env::var("COGNATE_REDIRECT_PHP") else {
        return;
    };
    let text = std::fs::read_to_string(&file).unwrap();
    let php: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let cases = cases();
    assert_eq!(php.len(), cases.len(), "one PHP answer per case");
    let mut checked = 0;
    for (case, answered) in cases.iter().zip(&php) {
        assert_eq!(case["case"], answered["case"]);
        let status = answered["status"].as_u64().unwrap() as u16;
        match answer(case) {
            None => assert_eq!(status, 500, "case {case}: PHP answered {answered}"),
            Some((url, expected_status)) => {
                assert_eq!(status, expected_status, "case {case}: {answered}");
                assert_eq!(
                    answered["location"].as_str(),
                    Some(url.as_str()),
                    "case {case}"
                );
                assert_eq!(
                    answered["content_type"].as_str(),
                    Some("text/html; charset=utf-8"),
                    "case {case}"
                );
                let cache = if status == 301 {
                    None
                } else {
                    Some("no-cache, private")
                };
                assert_eq!(answered["cache_control"].as_str(), cache, "case {case}");
                assert_eq!(
                    answered["body"].as_str(),
                    Some(redirect_page(&url).as_str()),
                    "case {case}"
                );
            }
        }
        checked += 1;
    }
    eprintln!("{checked} cases matched a PHP run");
}
