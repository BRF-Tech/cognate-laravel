//! `tenant_context` on the Rust side: the app's own queries in a PHP tenant's PostgreSQL schema.
//!
//! laravel-rust 0.1.4 has no hook that runs on each checkout of a pooled connection, so a
//! request can't change `search_path` on a shared pool. It can choose a connection per request:
//! `DatabaseManager::add_connection` registers one at run time ("in boot hooks, in `booted`
//! callbacks, and during requests"), `ConnectionConfig::initialize` adds SQL that runs on every
//! new physical connection, and `db::using_connection(name, future)` makes a connection the
//! default for one future (a task-local override). [`context_connection`] puts the three
//! together: one small pool per tenant schema, whose connections start with `SET search_path`.

use laravel::db::sqlx::AssertSqlSafe;

use crate::bridge::PhpContext;

/// The name of a database connection whose queries run in `context`'s PostgreSQL schema, then
/// the schemas of `base`'s own `search_path` default (`public`). The connection is `base`'s
/// configuration plus `SET search_path TO "<schema>", public` on every new physical
/// connection, registered as `<base>@<schema>` the first time it is asked for.
///
/// ```no_run
/// # async fn example(bridge: &dyn cognate::PhpBridge) -> laravel::Result<()> {
/// let Some(tenant) = bridge.resolve_context("tenant", "domain", "acme.example.com").await? else {
///     return Err(laravel::abort(404));
/// };
/// let connection = cognate::context_connection(&tenant, "pgsql")?;
/// let invoices = laravel::db::using_connection(connection, async {
///     laravel::db::query!("SELECT count(*) FROM invoices").scalar::<i64>().await
/// })
/// .await?;
/// # Ok(()) }
/// ```
///
/// Each schema gets its own pool, with `base`'s `max_connections`: lower it for an app with
/// many tenants (each pool only opens connections when it is used, and closes idle ones after
/// `idle_timeout`).
///
/// # Errors
///
/// Fails when PHP gave no schema for the context (`data.schema`: the stancl/tenancy adapter
/// gives one with the PostgreSQL schema manager), when it isn't a plain lowercase identifier,
/// or when `base` isn't a configured connection.
pub fn context_connection(context: &PhpContext, base: &str) -> laravel::Result<String> {
    let schema = context.schema().ok_or_else(|| {
        laravel::Error::from(crate::BridgeError::Config(format!(
            "the `{}` context `{}` has no PostgreSQL schema (data.schema)",
            context.name, context.id
        )))
    })?;
    let name = format!("{base}@{schema}");
    let manager = laravel::db::manager();
    if !manager.connection_names().contains(&name) {
        let config = manager
            .configuration(base)?
            .initialize(AssertSqlSafe(search_path(schema)));
        manager.add_connection(name.clone(), config);
    }

    Ok(name)
}

/// `SET search_path` for a schema that [`PhpContext::schema`] already checked.
fn search_path(schema: &str) -> String {
    format!("SET search_path TO \"{schema}\", public")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_path_quotes_the_schema() {
        assert_eq!(
            search_path("tenant_acme"),
            "SET search_path TO \"tenant_acme\", public"
        );
    }
}
