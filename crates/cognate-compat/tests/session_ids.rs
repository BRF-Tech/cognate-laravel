//! PHP's recorded cookie behavior and the generated server's session protection.
//! A stored, unexpired file is the only reason to reuse an incoming session ID.

use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime};

use cognate_compat::app;
use cognate_compat::fixtures::{Keys, SESSION_COOKIE, cookie_pair, fixtures_dir, read_json};
use laravel::Application;
use laravel::testing::prelude::*;
use serde_json::Value;

/// A Laravel Rust app with the `file` session driver over `directory` (its lifetime: 120 minutes).
fn application(directory: &Path) -> Application {
    let mut env = app::env(&Keys::load().aes256, "aes-256-cbc");
    env.push(("SESSION_DRIVER".into(), "file".into()));
    app::application(env, Some(directory.to_path_buf()))
}

/// The session the app gives a request with this cookie: its ID and data.
async fn session(app: &Application, set_cookie: &str) -> (String, Value) {
    let (name, value) = cookie_pair(set_cookie);
    assert_eq!(name, SESSION_COOKIE);
    let response = app
        .get("/session")
        .header("cookie", format!("{name}={value}"))
        .await;
    assert_eq!(response.status(), 200);
    let json = response.json();
    assert!(json["attributes"].is_object());
    (
        json["id"].as_str().unwrap().to_owned(),
        json["attributes"].clone(),
    )
}

fn session_cases() -> Vec<Value> {
    let fixture: Value = read_json(&fixtures_dir("php").join("session-ids.json")).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    let names: Vec<_> = cases.iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["unknown", "expired", "malformed"]);
    cases.clone()
}

#[test]
fn php_keeps_well_formed_ids_even_without_a_live_session() {
    for case in session_cases() {
        let name = case["name"].as_str().unwrap();
        assert_eq!(case["kept"].as_bool(), Some(name != "malformed"), "{name}");
        assert!(case.get("theme").is_some_and(Value::is_null), "{name}");
    }
}

#[tokio::test]
async fn only_a_live_session_keeps_its_id_and_data() {
    for case in session_cases() {
        let name = case["name"].as_str().unwrap();
        let id = case["id"].as_str().unwrap();
        let cookie = case["set_cookie"].as_str().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let app = application(directory.path());
        if name == "expired" {
            // First prove that the same cookie opens a live session with its data.
            let written = app.get("/session/write").await.json();
            let file = directory.path().join(id);
            fs::rename(
                directory.path().join(written["id"].as_str().unwrap()),
                &file,
            )
            .unwrap();
            let (active, attributes) = session(&app, cookie).await;
            assert!(active == id, "a live session changed its ID");
            assert_eq!(attributes["theme"], "dark");

            File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(SystemTime::now() - Duration::from_secs(3 * 3600))
                .unwrap();
        }

        let (seen, attributes) = session(&app, cookie).await;
        assert!(seen != id, "{name}: reused an ID without a live session");
        assert!(
            seen.len() == 40 && seen.bytes().all(|b| b.is_ascii_alphanumeric()),
            "{name}: invalid replacement ID"
        );
        for key in ["theme", "cart", "_auth.web"] {
            assert!(attributes.get(key).is_none(), "{name}: retained {key}");
        }
    }
}
