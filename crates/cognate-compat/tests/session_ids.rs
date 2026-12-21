//! The session ID a request's cookie names, when no live session has it (never seen, expired, not
//! an ID at all): which of them the request's session keeps, beside what Laravel PHP does with the
//! same cookies (`compat/fixtures/php/session-ids.json`, written by the PHP harness).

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
    (
        json["id"].as_str().unwrap().to_owned(),
        json["attributes"].clone(),
    )
}

#[tokio::test]
async fn an_id_no_live_session_has_is_kept_where_php_keeps_it() {
    let fixture: Value = read_json(&fixtures_dir("php").join("session-ids.json")).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    let names: Vec<_> = cases.iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["unknown", "expired", "malformed"]);

    for case in cases {
        let name = case["name"].as_str().unwrap();
        let id = case["id"].as_str().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let app = application(directory.path());
        if name == "expired" {
            // The app's own session file under that ID, idle for three hours.
            let written = app.get("/session/write").await.json();
            let file = directory.path().join(id);
            fs::rename(
                directory.path().join(written["id"].as_str().unwrap()),
                &file,
            )
            .unwrap();
            File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(SystemTime::now() - Duration::from_secs(3 * 3600))
                .unwrap();
        }

        let (seen, attributes) = session(&app, case["set_cookie"].as_str().unwrap()).await;

        assert_eq!(
            seen == id,
            case["kept"].as_bool().unwrap(),
            "{name}: {seen}"
        );
        assert_eq!(attributes["theme"], case["theme"], "{name}");
        assert!(
            seen.len() == 40 && seen.bytes().all(|b| b.is_ascii_alphanumeric()),
            "{name}: {seen}"
        );
    }
}
