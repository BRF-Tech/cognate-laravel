//! `tenant_context` on the Rust side: the app's own queries in a PHP tenant's PostgreSQL schema or
//! MySQL database.
//!
//! laravel-rust 0.1.4 has no hook that runs on each checkout of a pooled connection, so a
//! request can't change `search_path` on a shared pool. It can choose a connection per request:
//! `DatabaseManager::add_connection` registers one at run time ("in boot hooks, in `booted`
//! callbacks, and during requests"), `ConnectionConfig::initialize` adds SQL that runs on every
//! new physical connection, and `db::using_connection(name, future)` makes a connection the
//! default for one future (a task-local override). [`context_connection`] puts the three
//! together: one small pool per tenant, whose connections start with `SET search_path`, or with
//! `USE` on MySQL. When that statement fails, the connection isn't opened.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use laravel::container::Inject;
use laravel::db::{AssertSqlSafe, DatabaseManager};

use crate::bridge::PhpContext;

/// How many tenants that nothing runs in keep their MySQL connections. The server has one limit
/// for all of them (`max_connections`, 151 by default), and PHP closes a tenant's connection with
/// its request.
const OPEN_TENANTS: usize = 4;

/// How long an unused connection to a tenant's MySQL database stays open.
const TENANT_IDLE: Duration = Duration::from_secs(10);

static TENANTS: Mutex<Tenants> = Mutex::new(Tenants {
    users: BTreeMap::new(),
    unused: Vec::new(),
});

/// The MySQL tenants' connections by name.
struct Tenants {
    /// How many futures run on each ([`using_context_connection`]).
    users: BTreeMap<String, usize>,
    /// At most [`OPEN_TENANTS`] that nothing runs on, the last used last.
    unused: Vec<String>,
}

impl Tenants {
    fn lock() -> MutexGuard<'static, Self> {
        TENANTS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the connection is one of these, which a future now runs on.
    fn enter(&mut self, name: &str) -> bool {
        let Some(users) = self.users.get_mut(name) else {
            return false;
        };
        *users += 1;
        self.unused.retain(|other| other != name);
        true
    }

    /// A future on the connection ended. Answers a connection to close: never one in use, since a
    /// query that waits for a closed pool fails.
    fn leave(&mut self, name: &str) -> Option<String> {
        let users = self.users.get_mut(name)?;
        *users -= 1;
        if *users == 0 {
            self.unused.push(name.to_owned());
        }
        (self.unused.len() > OPEN_TENANTS).then(|| self.unused.remove(0))
    }
}

/// A future's use of a tenant's connection, until it ends or is dropped.
struct Use {
    manager: Inject<DatabaseManager>,
    name: String,
}

impl Drop for Use {
    fn drop(&mut self) {
        // Under the lock: a future can't start on the connection before it is closed.
        let mut tenants = Tenants::lock();
        if let Some(name) = tenants.leave(&self.name) {
            self.manager.disconnect(&name);
        }
    }
}

/// Runs `future` with the connection of [`context_connection`] as the default one
/// (`laravel::db::using_connection`). A MySQL tenant's stays open while a future runs on it;
/// afterwards only the last few tenants keep theirs.
///
/// # Panics
///
/// Panics outside an application context, as `laravel::db::using_connection` does.
pub async fn using_context_connection<F: Future>(connection: String, future: F) -> F::Output {
    let _use = Tenants::lock().enter(&connection).then(|| Use {
        manager: laravel::db::manager(),
        name: connection.clone(),
    });
    laravel::db::using_connection(connection, future).await
}

/// The name of a database connection whose queries run in `context`'s PostgreSQL schema, then
/// the schemas of `base`'s own `search_path` default (`public`). The connection is `base`'s
/// configuration plus `SET search_path TO "<schema>", public` on every new physical
/// connection, registered as `<base>@<schema>` the first time it is asked for. For a tenant with a
/// MySQL database of its own it is `<base>@<database>`, whose connections run `USE` instead; the
/// database's name must need no escaping ([`PhpContext::database`]).
///
/// ```no_run
/// # async fn example(bridge: &dyn cognate::PhpBridge) -> laravel::Result<()> {
/// let Some(tenant) = bridge.resolve_context("tenant", "domain", "acme.example.com").await? else {
///     return Err(laravel::abort(404));
/// };
/// let connection = cognate::context_connection(&tenant, "pgsql")?;
/// let invoices = cognate::using_context_connection(connection, async {
///     laravel::db::query!("SELECT count(*) FROM invoices").scalar::<i64>().await
/// })
/// .await?;
/// # Ok(()) }
/// ```
///
/// Each schema gets its own pool, with `base`'s `max_connections`: lower it for an app with
/// many tenants (each pool only opens connections when it is used, and closes idle ones after
/// `idle_timeout`). On MySQL only the last four tenants that [`using_context_connection`] is
/// done with keep unused connections, for ten seconds at most: the server's `max_connections`
/// counts every tenant's.
///
/// # Errors
///
/// Fails when PHP gave neither a schema for the context (`data.schema`: the stancl/tenancy adapter
/// gives one with the PostgreSQL schema manager) nor a MySQL database (`data.driver` and
/// `data.database`), when the name isn't a plain one, when the tenant has a server or a login of
/// its own (`data.own_connection`; on MySQL also when PHP doesn't say), or when `base` isn't a
/// configured connection.
pub fn context_connection(context: &PhpContext, base: &str) -> laravel::Result<String> {
    let (place, start) = place(context).map_err(|why| {
        laravel::Error::from(crate::BridgeError::Config(format!(
            "the `{}` context `{}` {why}",
            context.name, context.id
        )))
    })?;
    let name = format!("{base}@{place}");
    let limited = is_mysql(context);
    let manager = laravel::db::manager();
    if !manager.connection_names().contains(&name) {
        let mut config = manager
            .configuration(base)?
            .initialize(AssertSqlSafe(start));
        if limited
            && config
                .idle_timeout
                .is_none_or(|t| Duration::from(t) > TENANT_IDLE)
        {
            config.idle_timeout = Some(TENANT_IDLE.into());
        }
        manager.add_connection(name.clone(), config);
    }
    if limited {
        Tenants::lock().users.entry(name.clone()).or_default();
    }

    Ok(name)
}

fn is_mysql(context: &PhpContext) -> bool {
    context.get::<String>("driver").as_deref() == Some("mysql")
}

/// Where the context's data is, and the SQL that takes a new connection there.
fn place(context: &PhpContext) -> Result<(&str, String), &'static str> {
    if context.get::<bool>("own_connection") == Some(true) {
        return Err("has a server or a login of its own (data.own_connection)");
    }
    if is_mysql(context) {
        // An older PHP package doesn't say, and the tenant's data may be on another server.
        if context.get::<bool>("own_connection") != Some(false) {
            return Err(
                "doesn't say whether it has a server or a login of its own (data.own_connection): update brf-tech/cognate-laravel",
            );
        }
        let database = context
            .database()
            .ok_or("has no MySQL database (data.database)")?;
        return Ok((database, format!("USE `{database}`")));
    }
    let schema = context
        .schema()
        .ok_or("has no PostgreSQL schema (data.schema)")?;

    Ok((schema, search_path(schema)))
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

    #[test]
    fn a_tenant_in_use_keeps_its_connections() {
        let names = ["a", "b", "c", "d", "e", "f"];
        let mut tenants = Tenants {
            users: names.map(|name| (name.to_owned(), 0)).into(),
            unused: Vec::new(),
        };
        assert!(!tenants.enter("central"));
        for name in names {
            assert!(tenants.enter(name));
        }
        assert!(tenants.enter("a"));
        for name in ["a", "b", "c", "d", "e"] {
            assert_eq!(tenants.leave(name), None);
        }
        // Only `a` still has a future on it: `b` ended first.
        assert_eq!(tenants.leave("f").as_deref(), Some("b"));
        assert!(tenants.enter("c"));
        assert_eq!(tenants.leave("a"), None);
        assert_eq!(tenants.leave("c").as_deref(), Some("d"));
        assert_eq!(tenants.unused, ["e", "f", "a", "c"]);
    }

    #[test]
    fn a_tenant_has_a_schema_or_a_mysql_database() {
        let at = |data: serde_json::Value| {
            let context = PhpContext {
                name: "tenant".to_owned(),
                id: "acme".to_owned(),
                data: data.as_object().unwrap().clone(),
            };
            place(&context).map(|(place, start)| (place.to_owned(), start))
        };
        let mysql = serde_json::json!({"driver": "mysql", "database": "tenant-acme", "own_connection": false});
        assert_eq!(
            at(mysql.clone()).unwrap(),
            ("tenant-acme".to_owned(), "USE `tenant-acme`".to_owned())
        );
        let schema = serde_json::json!({"driver": "pgsql", "schema": "acme"});
        assert_eq!(at(schema).unwrap().0, "acme");
        // Neither takes the other's place, and nothing falls back to the central database.
        for data in [
            serde_json::json!({"driver": "mysql", "schema": "acme", "own_connection": false}),
            serde_json::json!({"driver": "pgsql", "database": "acme"}),
            serde_json::json!({"driver": "mysql", "database": "a`b", "own_connection": false}),
            serde_json::json!({"driver": "sqlite", "database": "acme"}),
            serde_json::json!({"driver": "mysql", "database": "acme", "own_connection": true}),
            serde_json::json!({"driver": "mysql", "database": "acme"}),
            serde_json::json!({}),
        ] {
            assert!(at(data.clone()).is_err(), "{data}");
        }
    }
}
