//! What laravel-rust's database drivers read and write, one value at a time, through models with
//! the types the generator gives a column: a baseline of today's version, which a run on another
//! one is compared with. `tests/fixtures/driver-values.json` has the columns and the values,
//! `driver-values.rust.json` the answers; `COGNATE_BLESS=1` writes them. SQLite always runs;
//! PostgreSQL runs on the database `COGNATE_TEST_PG_URL` names, which the test may write a table to.

use std::collections::BTreeMap;
use std::sync::Mutex;

use app::clock::{DbTime, db_time};
use laravel::db::{self, AssertSqlSafe};
use laravel::model::model;
use laravel::numeric::Decimal;
use laravel::time::Timestamp;
use laravel::time::civil::{Date, Time};
use serde_json::Value as Json;

const ANSWERS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../fixtures/driver-values.rust.json"
);

/// Held while the answers are read or written: the two tests run at the same time.
static FILE: Mutex<()> = Mutex::new(());

/// A column's value as the answers show it, and from the text the cases give.
trait Shown: Sized {
    fn parse(text: &str) -> Self;
    fn show(&self) -> String;
}

macro_rules! shown {
    ($($ty:ty),*) => {$(
        impl Shown for $ty {
            fn parse(text: &str) -> Self {
                text.parse().unwrap()
            }
            fn show(&self) -> String {
                format!("{self:?}")
            }
        }
    )*};
}
shown!(f64, f32, i64, i32, bool);

impl Shown for Decimal {
    fn parse(text: &str) -> Self {
        text.parse().unwrap()
    }
    fn show(&self) -> String {
        self.to_string()
    }
}

impl Shown for Date {
    fn parse(text: &str) -> Self {
        text.parse().unwrap()
    }
    fn show(&self) -> String {
        self.to_string()
    }
}

impl Shown for Time {
    fn parse(text: &str) -> Self {
        text.parse().unwrap()
    }
    fn show(&self) -> String {
        self.to_string()
    }
}

impl Shown for DbTime {
    fn parse(text: &str) -> Self {
        db_time(text.parse::<Timestamp>().unwrap())
    }
    fn show(&self) -> String {
        self.at().to_string()
    }
}

/// A model of `driver_values` with one driver's types, and both ways through it.
macro_rules! values {
    ($model:ident, $read:ident, $write:ident { $($column:ident: $ty:ident),* $(,)? }) => {
        #[model(table = "driver_values")]
        pub struct $model {
            pub id: i64,
            $(pub $column: Option<$ty>,)*
        }

        async fn $read(column: &str) -> laravel::Result<String> {
            let row = $model::find(1).await?.expect("the row");
            match column {
                $(stringify!($column) => Ok(row.$column.map_or("NULL".to_owned(), |v| v.show())),)*
                _ => panic!("no column {column}"),
            }
        }

        async fn $write(column: &str, value: Option<&str>) -> laravel::Result<()> {
            match column {
                $(stringify!($column) => {
                    $model::create().$column(value.map(<$ty as Shown>::parse)).await?;
                })*
                _ => panic!("no column {column}"),
            }
            Ok(())
        }
    };
}

// The baseline keeps a boolean cast for SQLite d_bool. An uncast tinyint(1)
// is an integer, covered alongside the cast below.
values!(
    SqliteValues,
    read_sqlite,
    write_sqlite {
        d_float: f64,
        d_real: f64,
        d_numeric: Decimal,
        d_decimal: Decimal,
        d_integer: i64,
        d_bool: bool,
        d_date: Date,
        d_time: Time,
        d_datetime: DbTime,
    }
);
values!(
    PgValues,
    read_pgsql,
    write_pgsql {
        d_float: f64,
        d_real: f32,
        d_numeric: Decimal,
        d_decimal: Decimal,
        d_integer: i32,
        d_bool: bool,
        d_date: Date,
        d_time: Time,
        d_datetime: DbTime,
    }
);

/// column => stored or written value => answer.
type Table = BTreeMap<String, BTreeMap<String, String>>;

async fn run(sql: String) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(sql))
        .unprepared()
        .await?;
    Ok(())
}

/// The value table records decode failures as "error". Check the generated
/// exception separately, while the model still has the driver's original cause.
async fn postgres_numeric_specials() -> laravel::Result<()> {
    for (id, value) in [(1_i64, "NaN"), (2, "Infinity"), (3, "-Infinity")] {
        run(format!(
            "INSERT INTO driver_values (id, d_numeric) VALUES ({id}, '{value}')"
        ))
        .await?;
        let Err(error) = PgValues::find(id).await else {
            panic!("expected a numeric decode failure for {value}");
        };
        let caught = app::errors::Exception::caught(&error, &[]);
        assert_eq!(caught.classes, app::errors::NOT_TRANSLATED, "{value}");
        assert_eq!(caught.status, Some(501), "{value}");
        assert_eq!(caught.message, "PHP reads numeric NaN/Infinity as text");
    }
    Ok(())
}

async fn answers(driver: &str, cases: &Json) -> laravel::Result<BTreeMap<&'static str, Table>> {
    let sqlite = driver == "sqlite";
    let columns: Vec<String> = cases["columns"][driver]
        .as_object()
        .unwrap()
        .iter()
        .map(|(column, ty)| format!("{column} {}", ty.as_str().unwrap()))
        .collect();
    let id = if sqlite {
        "integer PRIMARY KEY AUTOINCREMENT"
    } else {
        "bigserial PRIMARY KEY"
    };
    // Write to the table and drop it only if this test created it.
    let created = run(format!(
        "CREATE TABLE driver_values (id {id}, {})",
        columns.join(", ")
    ))
    .await;
    if sqlite {
        created?;
    } else {
        assert!(
            created.is_ok(),
            "Cannot create driver_values. Existing tables are left untouched. Set \
             COGNATE_TEST_PG_URL to a writable test database without driver_values."
        );
    }

    if driver == "pgsql" {
        postgres_numeric_specials().await?;
    }

    let mut read = Table::new();
    for (column, stored) in cases["stored"][driver].as_object().unwrap() {
        for literal in stored.as_array().unwrap() {
            let literal = literal.as_str().unwrap();
            run("DELETE FROM driver_values".to_owned()).await?;
            run(format!(
                "INSERT INTO driver_values (id, {column}) VALUES (1, {literal})"
            ))
            .await?;
            let answer = if sqlite {
                read_sqlite(column).await
            } else {
                read_pgsql(column).await
            };
            read.entry(column.clone()).or_default().insert(
                literal.to_owned(),
                answer.unwrap_or_else(|_| "error".to_owned()),
            );
        }
    }

    let mut written = Table::new();
    for (column, values) in cases["written"].as_object().unwrap() {
        // SQLite keeps a type with each value: quote() is the value with all its digits.
        let text = if sqlite {
            format!("typeof({column}) || ' ' || quote({column})")
        } else {
            format!("coalesce({column}::text, 'NULL')")
        };
        for value in values.as_array().unwrap() {
            run("DELETE FROM driver_values".to_owned()).await?;
            let answer = if sqlite {
                write_sqlite(column, value.as_str()).await
            } else {
                write_pgsql(column, value.as_str()).await
            };
            // A write reads the row back, so it may fail with the row stored.
            let stored = db::default_connection()?
                .query(AssertSqlSafe(format!("SELECT {text} FROM driver_values")))
                .scalar::<String>()
                .await?;
            let answer = match (answer, stored) {
                (Ok(()), Some(stored)) => stored,
                (Ok(()), None) => panic!("{column} {value}: no row"),
                (Err(_), Some(stored)) => format!("error, stored {stored}"),
                (Err(_), None) => "error".to_owned(),
            };
            written
                .entry(column.clone())
                .or_default()
                .insert(value.as_str().unwrap_or("NULL").to_owned(), answer);
        }
    }
    run("DROP TABLE driver_values".to_owned()).await?;

    Ok(BTreeMap::from([("read", read), ("written", written)]))
}

/// Compares one driver's answers with the file, or writes them into it.
async fn check(driver: &str) -> laravel::Result<()> {
    let cases: Json =
        serde_json::from_str(include_str!("../../fixtures/driver-values.json")).unwrap();
    let got = serde_json::to_value(answers(driver, &cases).await?).unwrap();
    let _held = FILE.lock().unwrap();
    let mut file: Json = std::fs::read_to_string(ANSWERS)
        .map_or(Json::Null, |text| serde_json::from_str(&text).unwrap());
    if std::env::var_os("COGNATE_BLESS").is_some() {
        file[driver] = got;
        let text = serde_json::to_string_pretty(&file).unwrap() + "\n";
        std::fs::write(ANSWERS, text).unwrap();
        return Ok(());
    }
    let mut moved = Vec::new();
    for (way, columns) in got.as_object().unwrap() {
        for (column, values) in columns.as_object().unwrap() {
            for (value, answer) in values.as_object().unwrap() {
                let want = &file[driver][way][column][value];
                if answer != want {
                    moved.push(format!("{way} {column} {value}: {answer}, was {want}"));
                }
            }
        }
    }
    assert!(moved.is_empty(), "{driver}:\n{}", moved.join("\n"));
    assert_eq!(got, file[driver], "{driver}: the file has other cases");
    Ok(())
}

#[test]
fn split_reads_follow_php_only_on_the_default_connection() {
    use laravel::config::database::{ConnectionConfig, Endpoint};
    use laravel::config::{Config, Env};
    use laravel::foundation::ServiceProvider;

    struct Reporting;
    impl ServiceProvider for Reporting {
        fn config(&self, config: &mut Config, _: &Env) {
            let reporting =
                ConnectionConfig::new("sqlite::memory:").read(Endpoint::new("sqlite://:memory:"));
            config.database.add_connection("reporting", reporting);
        }
    }

    const READER: &str = "sqlite://:memory:";
    // Empty environment values count as unset and mask any process settings.
    for (reader, sticky, expected) in [
        ("", "", true),
        ("", "false", false),
        (READER, "", false),
        (READER, "true", true),
        (READER, "false", false),
    ] {
        let app = app::configure()
            .for_testing(concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/routes-app"))
            .with_envs([
                ("DB_CONNECTION", "orders"),
                ("DATABASE_URL", "sqlite::memory:"),
                ("DB_READ_HOSTS", reader),
                ("DB_WRITE_URL", ""),
                ("DB_STICKY", sticky),
                ("DB_MAX_CONNECTIONS", "3"),
            ])
            .with_providers(|providers| {
                providers.add(Reporting);
            })
            .create();
        let database = &app.config().database;
        assert_eq!(database.default, "orders");
        let orders = &database.connections["orders"];
        assert_eq!(orders.read.is_some(), !reader.is_empty());
        assert_eq!(orders.max_connections, 3);
        assert_eq!(
            orders.sticky, expected,
            "reader={reader:?} sticky={sticky:?}"
        );
        assert!(database.connections["reporting"].sticky);
    }
}

// The configured test URL is the only database these checks may write to.
// Override both the process environment and the application's environment file.
pub(crate) fn driver_app(url: &str) -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "postgres"),
        ("DATABASE_URL", url),
        ("DB_WRITE_URL", ""),
        ("DB_READ_HOSTS", ""),
        ("DB_STICKY", "false"),
        ("LARAVEL_CLOUD", "false"),
    ])
}

fn sqlite() -> laravel::Application {
    driver_app("sqlite::memory:")
}

/// The PostgreSQL database a test runs on. Without one the test fails: a skipped test looks like
/// one that passed. `COGNATE_SKIP_PG_TESTS=1` leaves PostgreSQL out (`None`) on a machine that has
/// none.
pub(crate) fn postgres_url() -> Option<String> {
    let none = || {
        assert!(
            std::env::var("COGNATE_SKIP_PG_TESTS").is_ok_and(|skip| skip == "1"),
            "COGNATE_TEST_PG_URL isn't set. COGNATE_SKIP_PG_TESTS=1 leaves PostgreSQL out."
        );
        None
    };
    match std::env::var("COGNATE_TEST_PG_URL") {
        Ok(url) if url.is_empty() => none(),
        Ok(url) => {
            assert!(
                explicit_database(&url),
                "COGNATE_TEST_PG_URL must be a PostgreSQL URL with an explicit host and database"
            );
            Some(url)
        }
        Err(std::env::VarError::NotPresent) => none(),
        Err(std::env::VarError::NotUnicode(_)) => panic!("COGNATE_TEST_PG_URL must be UTF-8"),
    }
}

// Match the input before the driver fills in any missing fields. Never print the URL.
fn explicit_database(raw: &str) -> bool {
    let allowed = regex::Regex::new(concat!(
        r"^postgres(ql)?://",
        r"(([^@/?#[:space:]]+@)?",
        r"([A-Za-z0-9_-]+([.][A-Za-z0-9_-]+)*|\[[0-9a-fA-F:]+\])(:[0-9]{1,5})?",
        r"/[A-Za-z0-9_-]+(\?sslmode=(disable|allow|prefer|require|verify-ca|verify-full))?",
        r"|/[A-Za-z0-9_-]+\?host=(/[A-Za-z0-9_.-]+)+",
        r"(&user=[A-Za-z0-9_-]+)?(&port=[0-9]{1,5})?",
        r"(&sslmode=(disable|allow|prefer|require|verify-ca|verify-full))?)$",
    ))
    .unwrap();
    allowed.is_match(raw)
}

#[test]
fn postgres_requires_an_explicit_target() {
    let cases: Json =
        serde_json::from_str(include_str!("../../fixtures/driver-targets.json")).unwrap();
    for (group, expected) in [("accept", true), ("reject", false)] {
        let targets = cases[group].as_array().unwrap();
        assert!(!targets.is_empty(), "missing {group} cases");
        for (i, case) in targets.iter().enumerate() {
            let accepted = explicit_database(case.as_str().unwrap());
            assert_eq!(accepted, expected, "{group} case {i}");
        }
    }
}

fn postgres() -> laravel::Application {
    match postgres_url() {
        Some(url) => driver_app(&url),
        None => sqlite(),
    }
}

fn without_foreign_keys() -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "sqlite"),
        ("DATABASE_URL", "sqlite::memory:"),
        ("DB_FOREIGN_KEYS", "false"),
    ])
}

async fn foreign_keys() -> laravel::Result<Option<i64>> {
    db::default_connection()?
        .query("PRAGMA foreign_keys")
        .scalar::<i64>()
        .await
}

/// `foreign_key_constraints` of Laravel's own config/database.php.
#[laravel::test(app = without_foreign_keys)]
async fn foreign_keys_are_off_where_php_turns_them_off() -> laravel::Result<()> {
    assert_eq!(foreign_keys().await?, Some(0));
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn foreign_keys_are_on_without_the_variable() -> laravel::Result<()> {
    assert_eq!(foreign_keys().await?, Some(1));
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn values_on_sqlite() -> laravel::Result<()> {
    check("sqlite").await
}

// Use the same SQLite literal for the raw, boolean-cast and hidden model fields.
mod sqlite_tinyints {
    use super::{model, run, sqlite};
    use app::php::{self, SQLITE_TINY_GAP, not_translated};

    include!("../../../templates/laravel-rust/sqlite_tiny.rs");

    #[model(table = "tinyint_cells")]
    pub struct TinyintCell {
        pub id: i64,
        pub raw_flag: Option<SqliteTiny<i64>>,
        pub cast_flag: Option<SqliteTiny<bool>>,
        #[serde(skip)]
        pub secret_flag: Option<SqliteTiny<i64>>,
    }

    #[laravel::test(app = sqlite)]
    async fn tinyint_json_preserves_integers_booleans_and_nulls() -> laravel::Result<()> {
        run(
            "CREATE TABLE tinyint_cells (id INTEGER PRIMARY KEY, raw_flag TINYINT(1), \
             cast_flag TINYINT(1), secret_flag TINYINT(1))"
                .to_owned(),
        )
        .await?;
        for (id, literal, raw, cast) in [
            (1, "2", Some(2), Some(true)),
            (2, "-1", Some(-1), Some(true)),
            (3, "0", Some(0), Some(false)),
            (4, "1", Some(1), Some(true)),
            (5, "NULL", None, None),
        ] {
            run(format!(
                "INSERT INTO tinyint_cells VALUES ({id}, {literal}, {literal}, {literal})"
            ))
            .await?;
            let loaded = TinyintCell::find(id).await?.unwrap();
            assert_eq!(loaded.id, id);
            assert_eq!(opt_tiny_read(loaded.raw_flag)?, raw);
            assert_eq!(opt_tiny_read(loaded.cast_flag)?, cast);
            assert_eq!(opt_tiny_read(loaded.secret_flag)?, raw);
            assert_eq!(
                serde_json::to_value(&loaded).unwrap(),
                serde_json::json!({"id": id, "raw_flag": raw, "cast_flag": cast}),
                "{literal}"
            );
        }
        assert_eq!(TinyintCell::query().count().await?, 5);
        assert!(TinyintCell::query().exists().await?);
        Ok(())
    }

    #[laravel::test(app = sqlite)]
    async fn unsupported_tinyint_storage_fails_only_on_access() -> laravel::Result<()> {
        run(
            "CREATE TABLE tinyint_cells (id INTEGER PRIMARY KEY, raw_flag TINYINT(1), \
             cast_flag TINYINT(1), secret_flag TINYINT(1))"
                .to_owned(),
        )
        .await?;
        run("INSERT INTO tinyint_cells VALUES
            (1, 2, -1, 'N/A'), (2, NULL, 0, x'ff'),
            (3, 1.25, 1, NULL), (4, 'N/A', 1, 1.25), (5, x'ff', 1, NULL),
            (6, 1, 'N/A', NULL), (7, 1, 1.25, NULL), (8, 1, x'ff', NULL)"
            .to_owned())
        .await?;
        assert_eq!(TinyintCell::query().count().await?, 8);
        assert!(TinyintCell::query().exists().await?);
        assert_eq!(
            TinyintCell::query()
                .filter(TinyintCell::raw_flag.eq(sqlite_tiny(2_i64)))
                .count()
                .await?,
            1
        );
        for id in 1_i64..=8 {
            let row = TinyintCell::find(id).await?.unwrap();
            assert_eq!(row.id, id);
            if id <= 2 {
                assert_eq!(
                    php::json_finite(&row)?,
                    serde_json::json!({"id": id, "raw_flag": (id == 1).then_some(2), "cast_flag": id == 1})
                );
                let hidden = opt_tiny_read(row.secret_flag).unwrap_err();
                assert_eq!(hidden.status().as_u16(), 501);
                continue;
            }
            let error = if id <= 5 {
                opt_tiny_read(row.raw_flag).unwrap_err()
            } else {
                opt_tiny_read(row.cast_flag).unwrap_err()
            };
            assert_eq!(error.status().as_u16(), 501);
            assert_eq!(php::json_finite(&row).unwrap_err().status().as_u16(), 501);
            assert_eq!(php::json_leaf(&row).unwrap_err().status().as_u16(), 501);
            assert_eq!(php::view_float(&row).unwrap_err().status().as_u16(), 501);
            let nested = php::json_request(async { php::json_finite(&[&row]) }).await?;
            assert_eq!(nested.unwrap_err().status().as_u16(), 501);
        }
        assert_eq!(opt_tiny_read(opt_sqlite_tiny(Some(-1_i64)))?, Some(-1));
        assert_eq!(
            php::json_finite(&TinyintCell::find(1).await?.unwrap())?["raw_flag"],
            2
        );
        Ok(())
    }
}

// The regular driver table records the framework's Decimal behavior. Generated
// SQLite models use this template so even a hidden numeric cell can be loaded.
mod sqlite_cells {
    use super::{db, model, run, sqlite};

    include!("../../../templates/laravel-rust/sqlite_numeric.rs");

    #[model(table = "numeric_cells")]
    pub struct NumericCell {
        pub id: i64,
        #[serde(skip)]
        pub secret_amount: Option<SqliteNumeric>,
    }

    #[laravel::test(app = sqlite)]
    async fn numeric_cells_round_trip_without_exposing_hidden_values() -> laravel::Result<()> {
        use SqliteNumeric::{Integer, Real, Text};

        let sql =
            "CREATE TABLE numeric_cells (id INTEGER PRIMARY KEY, secret_amount NUMERIC(24,2))";
        run(sql.to_owned()).await?;
        for (literal, expected) in [
            ("9007199254740993", Some(Integer(9_007_199_254_740_993))),
            (
                "12345678901234567890.123456789",
                Some(Real(1.234_567_890_123_456_7e19)),
            ),
            ("1e999", Some(Real(f64::INFINITY))),
            ("'N/A'", Some(Text("N/A".to_owned()))),
            ("NULL", None),
        ] {
            run(format!(
                "INSERT INTO numeric_cells (secret_amount) VALUES ({literal})"
            ))
            .await?;
            let row = db::default_connection()?
                .query("SELECT secret_amount FROM numeric_cells ORDER BY id DESC LIMIT 1")
                .select_one()
                .await?
                .unwrap();
            let value = row.try_get::<Option<SqliteNumeric>>("secret_amount")?;
            assert_eq!(value, expected, "{literal}");

            let saved = NumericCell::create().secret_amount(value).await?;
            let loaded = NumericCell::find(saved.id).await?.unwrap();
            assert_eq!(loaded.secret_amount, expected, "{literal}");
            assert_eq!(
                serde_json::to_value(&loaded).unwrap(),
                serde_json::json!({"id": saved.id})
            );
        }
        Ok(())
    }
}

#[laravel::test(app = postgres)]
async fn values_on_postgres() -> laravel::Result<()> {
    if postgres_url().is_none() {
        eprintln!("not checked: COGNATE_SKIP_PG_TESTS leaves PostgreSQL out");
        return Ok(());
    }
    assert!(
        check("pgsql").await.is_ok(),
        "PostgreSQL driver test failed while checking the fixture"
    );
    Ok(())
}

/// A time past the last one `Timestamp` holds, as each driver itself fails on it: through the type
/// the generator gives a column and through the framework's own. Both are the named 501, so a
/// version of the driver with other words for it fails here.
mod late_times {
    use super::{AssertSqlSafe, DbTime, Timestamp, db, postgres, postgres_url, sqlite};
    use app::errors::{Exception, NOT_TRANSLATED};
    use laravel::db::Decode;

    async fn refused<T: Decode>(value: &str) -> laravel::Result<Option<String>> {
        let read = db::default_connection()?
            .query(AssertSqlSafe(format!("SELECT {value}")))
            .scalar::<T>()
            .await;
        let Err(error) = read else {
            return Ok(Some(format!("{value}: read")));
        };
        let caught = Exception::caught(&error, &[]);
        let named = caught.classes == NOT_TRANSLATED && caught.status == Some(501);
        Ok((!named).then(|| format!("{value}: {error:#}")))
    }

    async fn check(values: &[&str], own_alone: &[&str]) -> laravel::Result<()> {
        let mut bad = Vec::new();
        for value in values {
            bad.extend(refused::<DbTime>(value).await?);
            bad.extend(refused::<Timestamp>(value).await?);
        }
        for value in own_alone {
            bad.extend(refused::<DbTime>(value).await?);
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
        Ok(())
    }

    #[laravel::test(app = sqlite)]
    async fn a_late_time_is_a_named_501_on_sqlite() -> laravel::Result<()> {
        check(
            &["'9999-12-31 23:59:59'", "'9999-12-31T23:59:59Z'"],
            &["253402300799"],
        )
        .await
    }

    #[laravel::test(app = postgres)]
    async fn a_late_time_is_a_named_501_on_postgres() -> laravel::Result<()> {
        if postgres_url().is_none() {
            eprintln!("not checked: COGNATE_SKIP_PG_TESTS leaves PostgreSQL out");
            return Ok(());
        }
        check(
            &[
                "'9999-12-31 23:59:59'::timestamp",
                "'9999-12-31 23:59:59+00'::timestamptz",
                "'infinity'::timestamp",
                "'-infinity'::timestamptz",
            ],
            &[],
        )
        .await
    }
}

mod sqlite_dates {
    use super::{model, run, sqlite};
    use app::clock;
    use app::php::{self, SQLITE_DATE_GAP, time_json};
    use laravel::time::tz::TimeZone;
    use serde_json::json;

    include!("../../../templates/laravel-rust/sqlite_date.rs");

    #[model(table = "observations")]
    pub struct Observation {
        pub id: i64,
        pub observed_on: Option<SqliteDate>,
        #[serde(skip)]
        pub secret_on: Option<SqliteDate>,
    }

    #[test]
    fn date_casts_use_the_app_zone() {
        let zone = TimeZone::get("Europe/Berlin").unwrap();
        for (text, want) in [
            ("2026-02-28", "2026-02-27T23:00:00.000000Z"),
            ("2026-07-01 00:00:00", "2026-06-30T22:00:00.000000Z"),
        ] {
            let date = SqliteDate::<true>(text.to_owned().into());
            assert_eq!(date.json_in(&zone), Some(json!(want)));
        }
        for text in [
            "2026-02-29",
            "2026-2-28 ",
            "2026-02-28T00:00:00Z",
            "2026-02-28 00:00:01",
            "tomorrow",
        ] {
            let date = SqliteDate::<true>(text.to_owned().into());
            assert_eq!(date.json_in(&zone), None, "{text}");
        }
    }

    #[laravel::test(app = sqlite)]
    async fn date_casts_are_checked_only_when_visible() -> laravel::Result<()> {
        run(
            "CREATE TABLE observations (id INTEGER PRIMARY KEY, observed_on DATE, secret_on DATE)"
                .to_owned(),
        )
        .await?;
        run("INSERT INTO observations VALUES
            (1, '2026-02-28 00:00:00', 'not a date'),
            (2, '2026-02-28', x'ff'),
            (3, NULL, 17),
            (4, '2026-02-29', NULL),
            (5, '2026-02-28 07:00:00', NULL),
            (6, 17, NULL),
            (7, 1.25, NULL),
            (8, x'ff', NULL)"
            .to_owned())
        .await?;
        assert_eq!(Observation::query().count().await?, 8);
        assert!(Observation::query().exists().await?);
        let day = "2026-02-28T00:00:00.000000Z";
        for id in 1_i64..=8 {
            let row = Observation::find(id).await?.unwrap();
            assert_eq!(row.id, id);
            if id < 4 {
                let expected = json!({"id": id, "observed_on": (id != 3).then_some(day)});
                assert_eq!(php::json_finite(&row)?, expected);
                assert_eq!(serde_json::to_value(&row).unwrap(), expected);
                continue;
            }
            assert!(serde_json::to_value(&row).is_err());
            assert_eq!(php::json_finite(&row).unwrap_err().status().as_u16(), 501);
            assert_eq!(php::json_leaf(&row).unwrap_err().status().as_u16(), 501);
            assert_eq!(php::view_float(&row).unwrap_err().status().as_u16(), 501);
            let nested = php::json_request(async { php::json_finite(&[&row]) }).await?;
            assert_eq!(nested.unwrap_err().status().as_u16(), 501);
            let mixed = php::json_request(async { php::json_leaf((f64::NAN, &row)) }).await?;
            assert_eq!(mixed.unwrap_err().status().as_u16(), 501);
        }
        let visible = Observation::find(1).await?.unwrap();
        assert_eq!(php::json_finite(&visible)?["observed_on"], day);
        let write = php::date_cast_from_text("2026-02-28".to_owned()).unwrap_err();
        assert_eq!(write.status().as_u16(), 501);
        assert_eq!(Observation::query().count().await?, 8);
        Ok(())
    }
}
