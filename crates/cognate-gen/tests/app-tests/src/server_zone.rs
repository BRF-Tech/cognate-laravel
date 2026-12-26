//! PHP's PostgreSQL session keeps the zone of the server, the database or the role when
//! config/database.php names none, and the generated app's is in UTC. The app asks for that zone and
//! stops where it is another one: it is the golden tenant-app, on a database of the test's own.

use laravel::db;
use tenant_app::bridge::run_in;

use crate::driver_values::postgres_url;
use crate::tenant_jobs::{admin, run, tenant_app};

const DATABASE: &str = "cognate_server_zone_rust";

async fn zone() -> laravel::Result<String> {
    let zone = db::default_connection()?
        .query("SELECT current_setting('TimeZone')")
        .scalar::<String>()
        .await?;
    Ok(zone.unwrap())
}

#[laravel::test(app = admin)]
async fn another_zone_of_the_server_stops_the_app_on_postgres() -> laravel::Result<()> {
    let Some(given) = postgres_url() else {
        eprintln!("not checked: COGNATE_SKIP_PG_TESTS leaves PostgreSQL out");
        return Ok(());
    };
    let url = regex::Regex::new(r"^(postgres(?:ql)?://[^/?]*/)[A-Za-z0-9_-]+")
        .unwrap()
        .replace(&given, format!("${{1}}{DATABASE}"))
        .into_owned();
    let drop = format!("DROP DATABASE IF EXISTS {DATABASE} WITH (FORCE)");
    run(&drop).await?;
    run(&format!("CREATE DATABASE {DATABASE}")).await?;
    let database = format!("ALTER DATABASE {DATABASE}");
    let role = format!("ALTER ROLE CURRENT_USER IN DATABASE {DATABASE}");
    for (of, name, stops) in [
        (&database, "Europe/Istanbul", true),
        (&database, "UTC", false),
        (&database, "GMT", false),
        (&role, "Asia/Tokyo", true),
        (&role, "Etc/UTC", false),
    ] {
        run(&format!("{of} SET timezone TO '{name}'")).await?;
        let app = tenant_app(&url, "sync", "pgsql");
        let booted = app.boot().await;
        if stops {
            let error = booted.err().map(|e| format!("{e:#}")).unwrap_or_default();
            assert!(
                error.contains(name) && error.contains("'timezone' => 'UTC'"),
                "{of}, {name}: {error:?}"
            );
            continue;
        }
        booted?;
        assert_eq!(app.scope(zone).await?, "UTC", "{of}, {name}");
        assert_eq!(
            app.scope(async || run_in("crew1", zone()).await).await?,
            "UTC",
            "a tenant's, {of}, {name}"
        );
    }

    // A tenant's connection asks too, also when the zone changes while the app runs.
    let app = tenant_app(&url, "sync", "pgsql");
    app.boot().await?;
    run(&format!("{role} SET timezone TO 'Europe/Istanbul'")).await?;
    let error = app
        .scope(async || run_in("crew2", zone()).await)
        .await
        .err()
        .map(|e| format!("{e:#}"))
        .unwrap_or_default();
    assert!(error.contains("Europe/Istanbul"), "a tenant's: {error:?}");
    run(&drop).await
}

/// A server that doesn't answer stops nothing: the queries say so, as PHP's do.
#[laravel::test(app = admin)]
async fn a_server_that_is_away_does_not_stop_the_start() -> laravel::Result<()> {
    let app = tenant_app(
        "postgresql://nobody@127.0.0.1:1/none?sslmode=disable",
        "sync",
        "pgsql",
    );
    app.boot().await?;
    assert!(app.scope(zone).await.is_err());
    Ok(())
}
