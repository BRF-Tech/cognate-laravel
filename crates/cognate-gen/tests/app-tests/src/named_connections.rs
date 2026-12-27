//! Models of another connection than the current one: `tests/fixtures/named-connections.json` holds
//! Laravel's own answers to the fixture's `LogbookController`, and the rows each request leaves in
//! both databases (named-connections.php writes them), over the rows of named-connections-rows.json.

use laravel::config::database::ConnectionConfig;
use laravel::config::{Config, Env};
use laravel::db::{self, AssertSqlSafe};
use laravel::foundation::ServiceProvider;
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

struct Reporting;

impl ServiceProvider for Reporting {
    fn config(&self, config: &mut Config, _: &Env) {
        config
            .database
            .add_connection("reporting", ConnectionConfig::new("sqlite::memory:"));
    }
}

fn app() -> laravel::Application {
    app::configure()
        .for_testing(concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/routes-app"))
        .with_envs([
            ("APP_DEBUG", "false"),
            ("QUEUE_CONNECTION", "sync"),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
            ("DB_CONNECTION", "app"),
            ("DATABASE_URL", "sqlite::memory:"),
            ("DB_WRITE_URL", ""),
            ("DB_READ_HOSTS", ""),
        ])
        .with_providers(|providers| {
            providers.add(Reporting);
        })
        .create()
}

const PLACES: [&str; 2] = ["app", "reporting"];

async fn run(place: &str, sql: &Value) -> laravel::Result<()> {
    db::connection(place)?
        .query(AssertSqlSafe(sql.as_str().unwrap().to_owned()))
        .unprepared()
        .await?;
    Ok(())
}

/// The actions whose models PHP writes, or reads again, on the connection they came from after the
/// query: the generated model has none, so each answers 501 before it writes.
const REFUSED: [&str; 10] = [
    "reopen", "make", "deepen", "change", "lower", "drop", "reread", "each", "write", "add",
];

#[laravel::test(app = app)]
async fn a_model_stays_on_its_connection(app: laravel::Application) -> laravel::Result<()> {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/named-connections.json")).unwrap();
    assert_eq!(cases.len(), 77);
    let setup: Value =
        serde_json::from_str(include_str!("../../fixtures/named-connections-rows.json")).unwrap();
    let rows = async || -> laravel::Result<Value> {
        let mut all = serde_json::Map::new();
        for place in PLACES {
            let text = db::connection(place)?
                .query(AssertSqlSafe(setup["rows"].as_str().unwrap().to_owned()))
                .scalar::<String>()
                .await?;
            all.insert(place.to_owned(), text.unwrap_or_default().into());
        }
        Ok(all.into())
    };
    for place in PLACES {
        run(place, &setup["create"]).await?;
    }
    let mut wrong = Vec::new();
    for case in &cases {
        for place in PLACES {
            for sql in setup["reset"][place].as_array().unwrap() {
                run(place, sql).await?;
            }
        }
        let before = rows().await?;
        let path = case["path"].as_str().unwrap();
        let response = app
            .request(case["method"].as_str().unwrap().parse().unwrap(), path)
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .body(case["sent"].as_str().unwrap().to_owned())
            .await;
        let (status, body) = (response.status().as_u16(), response.text());
        let after = rows().await?;
        let refused = REFUSED.contains(&path.rsplit('/').next().unwrap());
        // Without the row there is nothing to refuse: the find before it answers as PHP does.
        let right = if refused && case["status"] == 200 {
            status == 501 && after == before
        } else {
            u64::from(status) == case["status"].as_u64().unwrap()
                && after == case["rows"]
                && body == case["body"].as_str().unwrap()
        };
        if !right {
            wrong.push(format!("{status} {body}, rows {after}\n  PHP: {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
