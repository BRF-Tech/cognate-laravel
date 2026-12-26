//! The connections of the tenants that nothing runs in, on PostgreSQL: the server has one limit for
//! every tenant's, and PHP closes a tenant's connection with its request. A tenant's search path may
//! name a schema that isn't there, so the test writes nothing.

use std::time::Duration;

use laravel::db::{self, AssertSqlSafe};
use tenant_app::bridge::run_in;

use crate::driver_values::postgres_url;
use crate::tenant_jobs::{admin, tenant_app};

/// Set in the test's own process: the tenants a process keeps count of are every test's in it.
const ALONE: &str = "COGNATE_TEST_TENANT_CONNECTIONS";

async fn backend() -> laravel::Result<i32> {
    let id = db::default_connection()?
        .query("SELECT pg_backend_pid()")
        .scalar::<i32>()
        .await?;
    Ok(id.unwrap())
}

/// Those of `backends` the server still has.
async fn open(backends: &[i32]) -> laravel::Result<Vec<i32>> {
    let list: Vec<String> = backends.iter().map(i32::to_string).collect();
    let sql = format!(
        "SELECT coalesce(string_agg(pid::text, ' '), '') FROM pg_stat_activity WHERE pid IN ({})",
        list.join(", ")
    );
    let found = db::default_connection()?
        .query(AssertSqlSafe(sql))
        .scalar::<String>()
        .await?
        .unwrap();
    let found: Vec<&str> = found.split(' ').collect();
    let mut open = backends.to_vec();
    open.retain(|id| found.contains(&id.to_string().as_str()));
    Ok(open)
}

#[laravel::test(app = admin)]
async fn only_recent_tenants_keep_connections_on_postgres() -> laravel::Result<()> {
    let Some(url) = postgres_url() else {
        eprintln!("not checked: COGNATE_SKIP_PG_TESTS leaves PostgreSQL out");
        return Ok(());
    };
    if std::env::var(ALONE).is_err() {
        let out = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "--nocapture",
                "tenant_connections::only_recent_tenants_keep_connections_on_postgres",
            ])
            .env(ALONE, "1")
            .output()?;
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && text.contains("1 passed"),
            "{text}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        return Ok(());
    }

    let app = tenant_app(&url, "sync", "pgsql");
    app.scope(async || {
        let first = run_in("crew0", async {
            let own = backend().await?;
            let mut others = Vec::new();
            for n in 1..=5 {
                others.push(run_in(&format!("crew{n}"), backend()).await?);
            }
            // The server drops a closed connection a moment later, and long before the ten seconds
            // an unused one stays open.
            let mut left = open(&others).await?;
            for _ in 0..50 {
                if left.len() < others.len() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
                left = open(&others).await?;
            }
            assert_eq!(left, others[1..], "of {others:?}, the last four keep theirs");
            assert_eq!(backend().await?, own, "a tenant in use keeps its connection");
            Ok(others[0])
        })
        .await?;
        // The one whose connection was closed opens another.
        assert_ne!(run_in("crew1", backend()).await?, first);
        Ok(())
    })
    .await
}
