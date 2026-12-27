//! A queued job in the tenant it was sent in: `tests/fixtures/tenant-jobs.json` is what Laravel and
//! stancl/tenancy leave in two tenants' notes and in the central ones (tenant-jobs.php writes it),
//! over the rows of tenant-jobs-rows.json. It is the golden tenant-app, with a stand-in for the PHP
//! side, on a PostgreSQL database of the test's own.

use std::sync::Arc;

use cognate::{BridgeError, BridgeFuture, CallOptions, PhpBridge, PhpContext};
use laravel::db::{self, AssertSqlSafe};
use laravel::http::Method;
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use serde_json::{Value, json};

use crate::driver_values::{driver_app, postgres_url};

const DATABASE: &str = "cognate_tenant_jobs_rust";

/// The app's default queue. The generated code reads it from the process, as PHP does.
const QUEUE: &str = "QUEUE_CONNECTION";

/// The jobs' connection. PHP needs it, so that a tenant's jobs go to the central table.
const ON: &str = "DB_QUEUE_CONNECTION";

/// The Redis connection of the jobs.
const REDIS: &str = "REDIS_QUEUE_CONNECTION";

/// Whether this process checks the jobs sent before the commit.
const WITHIN: &str = "COGNATE_TEST_BEFORE_COMMIT";

/// A Redis server the redis cases may use.
fn redis_port() -> Option<String> {
    std::env::var("COGNATE_TEST_REDIS_PORT").ok()
}

/// Knows the two tenants, and those of tenant_connections.rs.
struct Php;

impl PhpBridge for Php {
    fn call_with<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Value,
        _: CallOptions,
    ) -> BridgeFuture<'a, Value> {
        Box::pin(async { Err(BridgeError::Unsupported("call_with")) })
    }

    fn resolve_context<'a>(
        &'a self,
        name: &'a str,
        by: &'a str,
        value: &'a str,
    ) -> BridgeFuture<'a, Option<PhpContext>> {
        let known = by == "id" && (matches!(value, "north" | "south") || value.starts_with("crew"));
        let context = known.then(|| PhpContext {
            name: name.to_owned(),
            id: value.to_owned(),
            data: json!({"connection": "pgsql", "schema": format!("tenant_{value}")})
                .as_object()
                .unwrap()
                .clone(),
        });
        Box::pin(async { Ok(context) })
    }
}

pub(crate) fn admin() -> laravel::Application {
    driver_app(postgres_url().as_deref().unwrap_or("sqlite::memory:"))
}

pub(crate) fn tenant_app(url: &str, queue: &str, on: &str) -> laravel::Application {
    // laravel-rust sends every job of the testing environment to the default connection. One sent before
    // the commit goes to the connection that writes in the transaction or to its own, as in production.
    let environment = match std::env::var(WITHIN) {
        Ok(_) => "production",
        Err(_) => "testing",
    };
    tenant_app::configure()
        .for_testing(concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/tenant-app"))
        .with_envs([
            ("APP_ENV", environment),
            ("APP_DEBUG", "false"),
            ("DB_CONNECTION", "pgsql"),
            ("DATABASE_URL", url),
            ("DB_WRITE_URL", ""),
            ("DB_READ_HOSTS", ""),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
            ("COGNATE_BRIDGE_URL", "http://127.0.0.1:9"),
            ("REDIS_URL", ""),
            ("REDIS_HOST", "127.0.0.1"),
            ("REDIS_PORT", redis_port().as_deref().unwrap_or("1")),
            ("QUEUE_CONNECTION", queue),
            ("DB_QUEUE_CONNECTION", on),
            (REDIS, std::env::var(REDIS).as_deref().unwrap_or("default")),
        ])
        .with_services(|app| {
            app.singleton_as(|_| async { Ok(Arc::new(Php) as Arc<dyn PhpBridge>) });
        })
        .create()
}

/// The jobs tables a statement for PHP's names in the generated app.
fn own_tables(sql: &str) -> String {
    regex::Regex::new(r"\b(failed_)?jobs\b")
        .unwrap()
        .replace_all(sql, "cognate_${1}jobs")
        .into_owned()
}

pub(crate) async fn run(sql: &str) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(own_tables(sql)))
        .unprepared()
        .await?;
    Ok(())
}

async fn run_all(all: &Value) -> laravel::Result<()> {
    for sql in all.as_array().unwrap() {
        run(sql.as_str().unwrap()).await?;
    }
    Ok(())
}

async fn reset(setup: &Value) -> laravel::Result<()> {
    if std::env::var(QUEUE).as_deref() == Ok("redis") {
        redis("DEL").await?;
    }
    run_all(&setup["reset"]).await
}

async fn seen(setup: &Value) -> laravel::Result<Value> {
    let mut rows = serde_json::Map::new();
    for name in ["notes", "jobs", "failed"] {
        if name == "jobs" && std::env::var(QUEUE).as_deref() == Ok("redis") {
            let waiting = redis("LLEN").await?;
            rows.insert(name.to_owned(), json!(waiting.to_string()));
            continue;
        }
        let text = db::default_connection()?
            .query(AssertSqlSafe(own_tables(setup[name].as_str().unwrap())))
            .scalar::<String>()
            .await?;
        rows.insert(name.to_owned(), json!(text.unwrap()));
    }
    Ok(Value::Object(rows))
}

/// A command about the app's jobs waiting in Redis.
async fn redis(command: &str) -> laravel::Result<i64> {
    let redis = laravel::redis::connection("cognate_queue_default")?;
    let answer: i64 = redis
        .command(command)
        .arg("queues:{cognate_tenant_jobs-database_5b7653aca91a:notes}")
        .await?;
    Ok(answer)
}

/// PHP takes the queue names `''` and `'0'` for none (redis-names.json).
async fn check_queue_names(app: &laravel::Application, setup: &Value) -> laravel::Result<()> {
    let names: Value =
        serde_json::from_str(include_str!("../../fixtures/redis-names.json")).unwrap();
    app.scope(async || {
        let mut sent = 0;
        for want in names["queues"].as_array().unwrap() {
            if want["driver"] != "redis" || want["on"] != "default" {
                continue;
            }
            reset(setup).await?;
            let job = tenant_app::jobs::MarkNoteSeen {
                note_id: 1,
                tenant_id: None,
            };
            let queue = want["queue"].as_str();
            tenant_app::queueing::dispatch(job, None, None, queue, "test").await?;
            assert_eq!(redis("LLEN").await?, 1, "{want}");
            sent += 1;
        }
        assert_eq!(sent, 3);
        reset(setup).await
    })
    .await
}

/// Jobs PHP keeps under two keys have two names here, also where the prefix and the queue meet, and a
/// blank `REDIS_PREFIX` isn't the app's name (redis-names.json).
#[test]
fn redis_names_are_apart_where_phps_are() {
    use tenant_app::queue_redis::{address, namespace, php_namespace};
    let php: Value = serde_json::from_str(include_str!("../../fixtures/redis-names.json")).unwrap();
    let keys = php["keys"].as_array().unwrap();
    assert!(keys.len() >= 8);
    let mut names = std::collections::BTreeMap::new();
    for case in keys {
        let prefix = case["prefix"].as_str().unwrap();
        let name = namespace(prefix, prefix) + case["queue"].as_str().unwrap();
        if let Some(other) = names.insert(name.clone(), &case["key"]) {
            assert_eq!(other, &case["key"], "{name}");
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for case in php["environment"].as_array().unwrap() {
        // What the generated app reads: blank and `null` are no text.
        let set = case["set"].as_str().map(|v| v.replace("null", ""));
        let name = php_namespace(|var| match var {
            "REDIS_PREFIX" => set.clone(),
            "APP_NAME" => Some("My Shop".to_owned()),
            _ => None,
        });
        let want = match &set {
            None => "cognate_My_Shop-database_".to_owned(),
            Some(_) => {
                let prefix = case["value"].as_str().unwrap_or_default();
                namespace(prefix, prefix)
            }
        };
        assert!(name.starts_with(&want), "{case}: {name}, want {want}");
        seen.insert(name);
    }
    assert_eq!(seen.len(), 3, "{seen:?}");
    // PHP takes no default for the other variables either.
    let blank = php["blank"].as_array().unwrap();
    assert_eq!(blank.len(), 32);
    for case in blank {
        assert_eq!(case["value"].as_str().unwrap_or_default(), "", "{case}");
    }
    // A blank setting that PHP's client doesn't connect with is refused.
    let names = [
        "url", "scheme", "host", "port", "username", "password", "database",
    ];
    let settings = php["settings"].as_array().unwrap();
    assert_eq!(settings.len(), 14);
    for case in settings {
        for error in ["error_12", "error_13"] {
            assert_eq!(case[error].is_string(), case["key"].is_null(), "{case}");
        }
        if case["name"] == "scheme" {
            // Its variable is read before (the Go target's test has it).
            continue;
        }
        let given = ["", "", "127.0.0.1", "6379", "", "", "0"];
        let of = std::array::from_fn(|i| {
            if case["name"] == names[i] {
                String::new()
            } else {
                given[i].to_owned()
            }
        });
        assert_eq!(address(of).is_err(), case["key"].is_null(), "{case}");
    }
    for case in php["connections"].as_array().unwrap() {
        assert_eq!(case["key"], "0 queues:default", "{case}");
    }
}

/// One worker until the queue is empty.
async fn work(app: &laravel::Application) {
    let queue = std::env::var(QUEUE).unwrap();
    app.command(&format!("queue:work {queue} --stop-when-empty --sleep=0"))
        .await
        .assert_successful();
}

/// The statuses of the requests.
async fn send_all(app: &laravel::Application, setup: &Value) -> Value {
    let mut statuses = Vec::new();
    for send in setup["requests"].as_array().unwrap() {
        let mut request = app
            .request(Method::POST, send["path"].as_str().unwrap())
            .header("host", "localhost")
            .header("accept", "application/json");
        if let Some(tenant) = send["tenant"].as_str() {
            request = request.header("x-access-key", tenant.to_owned());
        }
        statuses.push(request.await.status().as_u16());
    }
    json!(statuses)
}

async fn check(app: &laravel::Application, setup: &Value, want: &Value) -> laravel::Result<()> {
    app.scope(async || reset(setup).await).await?;
    assert_eq!(
        send_all(app, setup).await,
        want["statuses"],
        "{}",
        want["queue"]
    );
    let sent = app.scope(async || seen(setup).await).await?;
    assert_eq!(sent, want["sent"], "{} after the requests", want["queue"]);
    if want["queue"] != "sync" {
        work(app).await;
    }
    let done = app.scope(async || seen(setup).await).await?;
    assert_eq!(done, want["done"], "{} after the worker", want["queue"]);
    Ok(())
}

/// The app starts with a Redis connection PHP hasn't got; sending is the error.
async fn check_undefined(
    app: &laravel::Application,
    setup: &Value,
    want: &Value,
) -> laravel::Result<()> {
    app.scope(async || run_all(&setup["reset"]).await).await?;
    assert_eq!(send_all(app, setup).await, want["statuses"]);
    let done = app
        .scope(async || {
            db::default_connection()?
                .query(AssertSqlSafe(setup["notes"].as_str().unwrap().to_owned()))
                .scalar::<String>()
                .await
        })
        .await?;
    assert_eq!(json!(done), want["done"]["notes"]);
    Ok(())
}

/// The route's middleware keeps the access key's last use, so the 501 of a queue without its table
/// comes before it.
async fn check_unsendable(app: &laravel::Application, setup: &Value) -> laravel::Result<()> {
    app.scope(async || reset(setup).await).await?;
    for (sql, status, used) in [
        ("ALTER TABLE public.jobs RENAME TO jobs_away", 501, "0"),
        (
            "ALTER TABLE public.jobs_away RENAME TO cognate_jobs",
            204,
            "1",
        ),
    ] {
        app.scope(async || run(sql).await).await?;
        let answer = app
            .request(Method::POST, "/api/v1/notes/1/seen")
            .header("host", "localhost")
            .header("accept", "application/json")
            .header("x-access-key", "south")
            .await;
        let keys = app
            .scope(async || {
                db::default_connection()?
                    .query(AssertSqlSafe(
                        "SELECT count(last_used_at)::text FROM tenant_south.access_keys".to_owned(),
                    ))
                    .scalar::<String>()
                    .await
            })
            .await?;
        assert_eq!(
            (answer.status().as_u16(), keys.as_deref()),
            (status, Some(used)),
            "{sql}"
        );
    }
    Ok(())
}

/// The value of a query on the central connection is read where PHP reads it: with one note in the
/// tenant and two in the central database, `counted` is the central note 1 in PHP. A read this app
/// would make in the central database too is a 501.
async fn check_inside(app: &laravel::Application, setup: &Value) -> laravel::Result<()> {
    app.scope(async || {
        reset(setup).await?;
        run("DELETE FROM tenant_south.notes WHERE id = 2").await?;
        run("UPDATE public.notes SET title = 'central ' || id").await
    })
    .await?;
    let mut answers = Vec::new();
    for path in ["note-counts", "note-counts/apart", "notes/1/following"] {
        let answer = app
            .request(Method::GET, &format!("/api/v1/{path}"))
            .header("host", "localhost")
            .header("accept", "application/json")
            .header("x-access-key", "south")
            .await;
        let body: Value = serde_json::from_str(&answer.text()).unwrap_or_default();
        answers.push((answer.status().as_u16(), body["title"].clone()));
    }
    let want = [
        (501, Value::Null),
        (501, Value::Null),
        (200, json!("central 2")),
    ];
    assert_eq!(answers, want);
    Ok(())
}

/// The job sent in a tenant by an app without stancl's queue bootstrapper: it names no tenant.
async fn check_without(
    app: &laravel::Application,
    setup: &Value,
    want: &Value,
) -> laravel::Result<()> {
    let sent = app
        .scope(async || {
            reset(setup).await?;
            tenant_app::bridge::run_in("south", async {
                let job = tenant_app::jobs::MarkNoteSeen {
                    note_id: 1,
                    tenant_id: None,
                };
                tenant_app::queueing::dispatch(job, None, None, None, "here").await
            })
            .await?;
            seen(setup).await
        })
        .await?;
    if want["queue"] != "sync" {
        work(app).await;
    }
    let done = app.scope(async || seen(setup).await).await?;
    assert_eq!(
        json!([sent, done]),
        json!([want["sent"], want["done"]]),
        "{want}"
    );
    Ok(())
}

/// A `sync` job that waits for the commit of a transaction in its tenant, or of a central one around the
/// tenant, which has ended by then.
async fn check_after(
    app: &laravel::Application,
    setup: &Value,
    want: &Value,
) -> laravel::Result<()> {
    let send = async || {
        let job = tenant_app::jobs::MarkNoteSeen {
            note_id: 1,
            tenant_id: (want["bootstrapper"] == true)
                .then(tenant_app::bridge::current_tenant)
                .flatten(),
        };
        tenant_app::queueing::dispatch(job, Some(true), None, None, "here").await
    };
    let around = want["transaction"] == "around";
    let rollback = want["end"] == "rollback";
    app.scope(async || {
        reset(setup).await?;
        let mut inside = Value::Null;
        let transaction = tenant_app::queueing::transaction(async |_tx| -> laravel::Result<()> {
            if around {
                tenant_app::bridge::run_in("south", send()).await?;
            } else {
                send().await?;
            }
            inside = tenant_app::bridge::central(seen(setup)).await?;
            if rollback {
                return Err(laravel::abort_with(418, "rollback"));
            }
            Ok(())
        });
        let ended = if around {
            transaction.await
        } else {
            tenant_app::bridge::run_in("south", transaction).await
        };
        let done = seen(setup).await?;
        match ended {
            Err(error) if rollback => assert_eq!(error.status().as_u16(), 418, "{want}"),
            ended => ended?,
        }
        assert_eq!(
            json!([inside, done]),
            json!([want["inside"], want["done"]]),
            "{want}"
        );
        Ok(())
    })
    .await
}

/// The job sent in a tenant while a transaction of the central database is open.
async fn check_central(
    app: &laravel::Application,
    setup: &Value,
    want: &Value,
) -> laravel::Result<()> {
    let rollback = want["end"] == "rollback";
    let (inside, sent) = app
        .scope(async || {
            reset(setup).await?;
            let mut inside = Value::Null;
            let ended = tenant_app::queueing::transaction(async |_tx| -> laravel::Result<()> {
                tenant_app::bridge::run_in("south", async {
                    let job = tenant_app::jobs::MarkNoteSeen {
                        note_id: 1,
                        tenant_id: tenant_app::bridge::current_tenant(),
                    };
                    tenant_app::queueing::dispatch(job, None, None, None, "here").await
                })
                .await?;
                inside = seen(setup).await?;
                if rollback {
                    return Err(laravel::abort_with(418, "rollback"));
                }
                Ok(())
            })
            .await;
            assert_eq!(ended.is_err(), rollback, "{want}");
            Ok::<_, laravel::Error>((inside, seen(setup).await?))
        })
        .await?;
    if want["queue"] != "sync" {
        work(app).await;
    }
    let done = app.scope(async || seen(setup).await).await?;
    assert_eq!(
        json!([inside, sent, done]),
        json!([want["inside"], want["sent"], want["done"]]),
        "{} {}",
        want["queue"],
        want["end"]
    );
    Ok(())
}

/// The job sent before the commit of a transaction of the tenant, of the central database, or of the
/// central one around the tenant.
async fn check_before(
    app: &laravel::Application,
    setup: &Value,
    want: &Value,
) -> laravel::Result<()> {
    async fn send() -> laravel::Result<()> {
        let job = tenant_app::jobs::MarkNoteSeen {
            note_id: 1,
            tenant_id: tenant_app::bridge::current_tenant(),
        };
        tenant_app::queueing::dispatch(job, Some(false), None, None, "here").await
    }
    let body = async || match want["transaction"].as_str() {
        Some("around") => tenant_app::bridge::run_in("south", send()).await,
        _ => send().await,
    };
    let ended = async || {
        let end = want["end"].as_str().unwrap();
        let ended = tenant_app::queueing::transaction(async |_tx| -> laravel::Result<()> {
            if end != "savepoint" {
                body().await?;
            }
            if end == "rollback" {
                return Err(laravel::abort_with(418, "rollback"));
            }
            if end == "savepoint" {
                let undone =
                    tenant_app::queueing::transaction(async |_tx| -> laravel::Result<()> {
                        body().await?;
                        Err(laravel::abort_with(418, "rollback"))
                    })
                    .await;
                assert_eq!(undone.unwrap_err().status().as_u16(), 418, "{want}");
            }
            Ok(())
        })
        .await;
        match ended {
            Err(error) if end == "rollback" => assert_eq!(error.status().as_u16(), 418, "{want}"),
            ended => ended?,
        }
        Ok::<_, laravel::Error>(())
    };
    let sent = app
        .scope(async || {
            reset(setup).await?;
            if want["transaction"] == "tenant" {
                tenant_app::bridge::run_in("south", ended()).await?;
            } else {
                ended().await?;
            }
            seen(setup).await
        })
        .await?;
    work(app).await;
    let done = app.scope(async || seen(setup).await).await?;
    assert_eq!(
        json!([sent, done]),
        json!([want["sent"], want["done"]]),
        "{want}"
    );
    Ok(())
}

#[laravel::test(app = admin)]
async fn queued_jobs_run_in_their_tenant_on_postgres() -> laravel::Result<()> {
    let Some(given) = postgres_url() else {
        eprintln!("not checked: COGNATE_SKIP_PG_TESTS leaves PostgreSQL out");
        return Ok(());
    };
    let url = regex::Regex::new(r"^(postgres(?:ql)?://[^/?]*/)[A-Za-z0-9_-]+")
        .unwrap()
        .replace(&given, format!("${{1}}{DATABASE}"))
        .into_owned();
    // Each queue in a process of its own, with its variables.
    let Ok(queue) = std::env::var(QUEUE) else {
        for (queue, on, before, redis) in [
            ("sync", "pgsql", false, "default"),
            ("database", "pgsql", false, "default"),
            ("redis", "pgsql", false, "default"),
            ("redis", "pgsql", false, "nowhere"),
            ("database", "pgsql", true, "default"),
            ("database", "", true, "default"),
            ("redis", "pgsql", true, "default"),
        ] {
            if queue == "redis" && redis == "default" && redis_port().is_none() {
                eprintln!("not checked on redis: no COGNATE_TEST_REDIS_PORT");
                continue;
            }
            let mut test = std::process::Command::new(std::env::current_exe()?);
            if before {
                test.env(WITHIN, "1");
            }
            let out = test
                .args([
                    "--exact",
                    "--nocapture",
                    "tenant_jobs::queued_jobs_run_in_their_tenant_on_postgres",
                ])
                .env(QUEUE, queue)
                .env(ON, on)
                .env(REDIS, redis)
                // The name config/tenancy.php gives the central connection.
                .env("DB_CONNECTION", "pgsql")
                .env("COGNATE_QUEUE_PREFIX", "")
                .env("APP_NAME", "tenant jobs")
                .output()?;
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && text.contains("1 passed"),
                "{queue} on {on:?}, Redis {redis}, before the commit {before}: {text}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        return Ok(());
    };
    let setup: Value =
        serde_json::from_str(include_str!("../../fixtures/tenant-jobs-rows.json")).unwrap();
    let cases: Value =
        serde_json::from_str(include_str!("../../fixtures/tenant-jobs.json")).unwrap();
    let (requests, central) = (&cases["requests"], &cases["central_transaction"]);
    let of = |cases: &Value| -> Vec<Value> {
        let all = cases.as_array().unwrap().iter();
        all.filter(|case| case["queue"] == queue.as_str())
            .cloned()
            .collect()
    };
    let (requests, central) = (of(requests), of(central));
    assert_eq!((requests.len(), central.len()), (1, 2), "{queue}");
    let on = std::env::var(ON).unwrap();
    let mut before = of(&cases["before_commit"]);
    before.retain(|case| case["on"].as_str().unwrap_or_default() == on);
    let within = std::env::var(WITHIN).is_ok();
    assert_eq!(before.len(), if queue == "sync" { 0 } else { 9 }, "{queue}");
    if queue == "database" && on == "pgsql" {
        // Before Laravel 13.30 a tenant's jobs without a connection of their own are on the central
        // one, which the generator then names (tests/generate.rs).
        let old: Value =
            serde_json::from_str(include_str!("../../fixtures/tenant-jobs-12.json")).unwrap();
        let mut old = of(&old["before_commit"]);
        old.retain(|case| case["on"].is_null());
        assert_eq!(old.len(), 9);
        before.append(&mut old);
    }

    let drop = format!("DROP DATABASE IF EXISTS {DATABASE} WITH (FORCE)");
    run(&drop).await?;
    run(&format!("CREATE DATABASE {DATABASE}")).await?;
    let app = tenant_app(&url, &queue, &on);
    app.scope(async || {
        run_all(&setup["create"]).await?;
        db::transaction(async |tx| tenant_app::queue_tables::create(tx).await).await
    })
    .await?;
    if std::env::var(REDIS).as_deref() == Ok("nowhere") {
        check_undefined(&app, &setup, &cases["undefined_redis"]).await?;
        return run(&drop).await;
    }
    if within {
        for want in &before {
            check_before(&app, &setup, want).await?;
        }
        return run(&drop).await;
    }
    if queue == "database" {
        check_unsendable(&app, &setup).await?;
    }
    for want in &requests {
        check(&app, &setup, want).await?;
    }
    if queue == "redis" {
        check_queue_names(&app, &setup).await?;
    }
    let without = of(&cases["without_bootstrapper"]);
    assert_eq!(without.len(), 1, "{queue}");
    check_without(&app, &setup, &without[0]).await?;
    for want in &central {
        check_central(&app, &setup, want).await?;
    }
    if queue == "sync" {
        check_inside(&app, &setup).await?;
        let after = cases["sync_after_commit"].as_array().unwrap();
        assert_eq!(after.len(), 8);
        for want in after {
            check_after(&app, &setup, want).await?;
        }
    }
    run(&drop).await
}
