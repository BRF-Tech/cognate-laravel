
//! PHP's tables, on a database both apps use. `migrate` leaves them as they are: the base migration
//! creates the tables of [`TABLES`] where none of them is there, and nothing where all are.
//! `migrate:fresh` is laravel-rust's, and drops every table of the database whoever made it, so this app
//! refuses to start for it where the database isn't its own.

use laravel::db::Transaction;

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
    let named = args.iter().enumerate().find_map(|(at, arg)| {
        arg.strip_prefix("--database=")
            .or_else(|| (arg == "--database").then(|| args.get(at + 1).map(String::as_str))?)
    });
    let connection = match named {
        // laravel-rust itself refuses a name it doesn't know.
        Some(name) => match laravel::db::connection(name) {
            Ok(connection) => connection,
            Err(_) => return Ok(()),
        },
        None => laravel::db::default_connection()?,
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
