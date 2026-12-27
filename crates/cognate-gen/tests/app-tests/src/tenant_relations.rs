//! Relations between models of the central connection, with a tenant open and closed:
//! `tests/fixtures/tenant-relations.json` is what Laravel and stancl/tenancy answer the fixture's
//! `KeyOwnerController` (tenant-relations.php writes it). The tenant's schema has tables of the same
//! names with other rows. It is the golden tenant-app on a PostgreSQL database of the test's own.

use laravel::http::Method;
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

use crate::driver_values::postgres_url;
use crate::tenant_jobs::{admin, run, tenant_app};

const DATABASE: &str = "cognate_tenant_relations_rust";

/// The variable config/tenancy.php names the central connection with. The generated code reads it
/// from the process, as PHP does.
const CENTRAL: &str = "DB_CONNECTION";

#[laravel::test(app = admin)]
async fn central_models_are_related_on_the_central_connection_on_postgres() -> laravel::Result<()> {
    let Some(given) = postgres_url() else {
        eprintln!("not checked: COGNATE_SKIP_PG_TESTS leaves PostgreSQL out");
        return Ok(());
    };
    if std::env::var(CENTRAL).as_deref() != Ok("pgsql") {
        let out = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "--nocapture",
                "tenant_relations::central_models_are_related_on_the_central_connection_on_postgres",
            ])
            .env(CENTRAL, "pgsql")
            .output()?;
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && text.contains("1 passed"),
            "{text}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        return Ok(());
    }
    let url = regex::Regex::new(r"^(postgres(?:ql)?://[^/?]*/)[A-Za-z0-9_-]+")
        .unwrap()
        .replace(&given, format!("${{1}}{DATABASE}"))
        .into_owned();
    let jobs: Value =
        serde_json::from_str(include_str!("../../fixtures/tenant-jobs-rows.json")).unwrap();
    let own: Value =
        serde_json::from_str(include_str!("../../fixtures/tenant-relations-rows.json")).unwrap();
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/tenant-relations.json")).unwrap();
    assert_eq!(cases.len(), 30);

    let drop = format!("DROP DATABASE IF EXISTS {DATABASE} WITH (FORCE)");
    run(&drop).await?;
    run(&format!("CREATE DATABASE {DATABASE}")).await?;
    let app = tenant_app(&url, "sync", "pgsql");
    app.scope(async || {
        for setup in [&jobs, &own] {
            for sql in setup["create"].as_array().unwrap() {
                run(sql.as_str().unwrap()).await?;
            }
        }
        Ok::<_, laravel::Error>(())
    })
    .await?;
    let mut wrong = Vec::new();
    for case in &cases {
        let mut request = app
            .request(Method::GET, case["path"].as_str().unwrap())
            .header("host", "localhost")
            .header("accept", "application/json");
        if let Some(tenant) = case["tenant"].as_str() {
            request = request.header("x-access-key", tenant.to_owned());
        }
        let answer = request.await;
        let (status, body) = (answer.status().as_u16(), answer.text());
        // The fixture's own exception handler writes the body of a 404, which PHP's app here hasn't.
        if case["status"] != status || status == 200 && case["body"] != body.as_str() {
            wrong.push(format!("{status} {body}\n  PHP: {case}"));
        }
    }
    drop_app(app, &drop).await?;
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

async fn drop_app(app: laravel::Application, sql: &str) -> laravel::Result<()> {
    drop(app);
    run(sql).await
}
