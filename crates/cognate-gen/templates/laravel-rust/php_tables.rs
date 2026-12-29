
//! PHP's tables, on a database both apps use. `migrate` leaves them as they are: the base migration
//! creates the tables of [`TABLES`] where none of them is there, and nothing where all are.
//! `migrate:fresh` is laravel-rust's, and drops every table of the database whoever made it, so this app
//! refuses to start for it where the database isn't its own.

use std::sync::PoisonError;

use laravel::db::{Driver, Transaction};

/// How the program is started, for the messages that name a command of it.
pub fn program() -> String {
    std::env::args()
        .next()
        .and_then(|path| {
            let name = std::path::Path::new(&path).file_name()?;
            Some(name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "this app".to_owned())
}

/// The command this process runs, as laravel-rust reads its arguments: the options every command takes may
/// come first (`-q cache:clear`), and without a command it serves.
pub fn command() -> String {
    command_of(std::env::args().skip(1))
}

pub(crate) fn command_of(args: impl IntoIterator<Item = String>) -> String {
    let global = |arg: &str| match arg.strip_prefix("--") {
        Some(long) => matches!(long, "no-interaction" | "quiet" | "verbose"),
        None => arg
            .strip_prefix('-')
            .is_some_and(|flags| !flags.is_empty() && flags.chars().all(|flag| "nqv".contains(flag))),
    };
    match args.into_iter().find(|arg| !global(arg)) {
        Some(arg) if matches!(arg.as_str(), "-h" | "--help" | "-V" | "--version") => "help".to_owned(),
        Some(arg) if !arg.starts_with('-') => arg,
        _ => "serve".to_owned(),
    }
}

/// Whether the base schema is there already, so that its migration has nothing to do. A part of it is
/// neither PHP's database nor a new one: nothing is created then.
pub async fn there(tx: &mut Transaction<'_>) -> laravel::Result<bool> {
    let (mut found, mut missing) = (Vec::new(), Vec::new());
    for table in TABLES {
        if tx.schema().has_table(*table).await? {
            found.push(*table);
        } else {
            missing.push(*table);
        }
    }
    if found.is_empty() {
        return Ok(false);
    }
    if missing.is_empty() {
        eprintln!(
            "The base schema's tables ({}) are already there: none of them was changed, and the migration counts as run.",
            found.len()
        );
        return Ok(true);
    }
    Err(laravel::Error::msg(format!(
        "the database has a part of the base schema's tables, so nothing was created. There: {}. Missing: {}. If it is the PHP app's database, run PHP's own migrations first (`php artisan migrate`); if PHP no longer has these tables, generate this app again",
        found.join(", "),
        missing.join(", ")
    )))
}

/// Stops `migrate:fresh` on a database that has something this app didn't make: a row of `migrations`
/// for a migration it doesn't have, or the base schema's tables without the base migration.
pub async fn keep() -> laravel::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|arg| arg == "migrate:fresh") {
        return Ok(());
    }
    let Some(connection) = named_connection(&args)? else {
        return Ok(());
    };
    let unread = |e: laravel::Error| {
        laravel::Error::msg(format!(
            "migrate:fresh drops every table of the database, and this app can't tell whether PHP's are among them (`migrate` makes a database that isn't there yet): {e}"
        ))
    };
    let mut ran: Vec<String> = Vec::new();
    if connection
        .schema()
        .has_table("migrations")
        .await
        .map_err(unread)?
    {
        let rows = connection
            .query("SELECT migration FROM migrations ORDER BY id")
            .use_write_connection()
            .select()
            .await
            .map_err(unread)?;
        for row in rows.iter() {
            ran.push(row.try_get("migration").map_err(unread)?);
        }
    }
    let mut why = Vec::new();
    let others: Vec<&String> = ran.iter().filter(|name| !own(name)).collect();
    if let Some(first) = others.first() {
        why.push(format!(
            "`migrations` has {} this app doesn't have, such as `{first}`",
            others.len()
        ));
    }
    if !ran.iter().any(|name| name == BASE) {
        for table in TABLES {
            if connection
                .schema()
                .has_table(*table)
                .await
                .map_err(unread)?
            {
                why.push(format!(
                    "the table `{table}` is there, and this app didn't make it"
                ));
                break;
            }
        }
    }
    if why.is_empty() {
        return Ok(());
    }
    Err(laravel::Error::msg(format!(
        "migrate:fresh would drop every table of this database, PHP's too, so it doesn't run: {}. `{} migrate --force` adds only the tables this app lacks",
        why.join("; "),
        program()
    )))
}

/// What this process holds while it migrates. It goes when the process ends, however that happens.
enum Lock {
    Server { _held: Transaction<'static> },
    File { _held: std::fs::File },
}

static LOCK: std::sync::Mutex<Option<Lock>> = std::sync::Mutex::new(None);

/// Makes a `migrate` wait for another one on the same database: laravel-rust takes no lock, and two at once
/// run a migration twice. On PostgreSQL and MySQL it is the lock the `migrate` of the other target's app
/// holds, so the two wait for each other too. SQLite has none that outlives a transaction: there it is a file
/// beside the database, and the other app looks at `migrations` again in each migration's transaction.
pub async fn alone() -> laravel::Result<()> {
    if !matches!(command().as_str(), "migrate" | "migrate:fresh") {
        return Ok(());
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(connection) = named_connection(&args)? else {
        return Ok(());
    };
    let sql = match connection.driver() {
        Driver::Sqlite => {
            // A database that can't be opened is `migrate`'s to report.
            let Ok(path) = connection
                .query("SELECT file FROM pragma_database_list WHERE name = 'main'")
                .use_write_connection()
                .scalar::<String>()
                .await
            else {
                return Ok(());
            };
            // One in memory has no path.
            let Some(path) = path.filter(|path| !path.is_empty()) else {
                return Ok(());
            };
            let path = format!("{path}.cognate-migrate");
            let file = tokio::task::spawn_blocking(move || {
                let file = std::fs::OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .write(true)
                    .open(&path)?;
                file.lock()?;
                Ok::<_, std::io::Error>(file)
            })
            .await
            .map_err(|e| laravel::Error::msg(e.to_string()))?
            .map_err(|e| laravel::Error::msg(format!("the lock of `migrate` beside the database: {e}")))?;
            hold(Lock::File { _held: file });
            // laravel-rust looks for the table and then makes it, and the other app may do so in between.
            if args.iter().any(|arg| arg == "--force") {
                connection
                    .query("CREATE TABLE IF NOT EXISTS migrations (id integer primary key autoincrement not null, migration varchar not null, batch integer not null)")
                    .statement()
                    .await?;
            }
            return Ok(());
        }
        // The lock's own column has no value.
        Driver::Postgres => {
            "SELECT 1::bigint FROM set_config('idle_in_transaction_session_timeout', '0', true), pg_advisory_xact_lock(30506441374066028)"
        }
        _ => {
            "SELECT CAST(get_lock(left(concat('laravel_migrations:', database()), 64), 86400) AS SIGNED)"
        }
    };
    if connection.configuration().max_connections < 2 {
        eprintln!(
            "cognate: with DB_MAX_CONNECTIONS=1 there is no connection for the lock of `migrate`: run one at a time."
        );
        return Ok(());
    }
    // A database that isn't there yet is `migrate`'s to make.
    let Ok(mut held) = connection.begin().await else {
        return Ok(());
    };
    if held.query(sql).scalar::<i64>().await? != Some(1) {
        return Err(laravel::Error::msg(
            "another `migrate` held the lock for a day",
        ));
    }
    hold(Lock::Server { _held: held });
    Ok(())
}

fn hold(lock: Lock) {
    *LOCK.lock().unwrap_or_else(PoisonError::into_inner) = Some(lock);
}

/// The connection a `migrate` is for. laravel-rust itself refuses a name it doesn't know.
fn named_connection(args: &[String]) -> laravel::Result<Option<laravel::db::Connection>> {
    let named = args.iter().enumerate().find_map(|(at, arg)| {
        arg.strip_prefix("--database=")
            .or_else(|| (arg == "--database").then(|| args.get(at + 1).map(String::as_str))?)
    });
    match named {
        Some(name) => Ok(laravel::db::connection(name).ok()),
        None => laravel::db::default_connection().map(Some),
    }
}

/// The base migration's name.
const BASE: &str = "0001_01_01_000000_cognate_base_schema";

/// Whether a row of `migrations` is this app's: a generated migration, or one added beside them.
fn own(name: &str) -> bool {
    name == BASE
        || name == "0001_01_01_000001_cognate_queue_tables"
        || name == "0001_01_01_000002_cognate_cache_tables"
        || name == "0001_01_01_000003_cognate_sessions_table"
        || laravel::config()
            .app
            .base_path
            .join("database/migrations")
            .join(format!("{name}.rs"))
            .is_file()
}
