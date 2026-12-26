//! Match Laravel PHP on every physical connection, including replacements.
use laravel::config::database::{ConnectionConfig, Database, MySqlOptions};
use laravel::db::AssertSqlSafe;

fn session(zone: &str, collation: &str) -> String {
    let zone = if zone.is_empty() {
        "DEFAULT".to_owned()
    } else {
        assert!(
            zone.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-:/_".contains(&b)),
            "unsupported MySQL timezone"
        );
        format!("'{zone}'")
    };
    assert!(
        matches!(
            collation,
            "utf8mb4_unicode_ci" | "utf8mb4_0900_ai_ci" | "utf8mb4_general_ci" | "utf8mb4_bin"
        ),
        "unsupported MySQL collation"
    );
    format!(
        "SET SESSION time_zone = {zone}, SESSION character_set_client = 'utf8mb4', SESSION character_set_results = 'utf8mb4', SESSION collation_connection = '{collation}', SESSION sql_mode = 'ONLY_FULL_GROUP_BY,STRICT_TRANS_TABLES,NO_ZERO_IN_DATE,NO_ZERO_DATE,ERROR_FOR_DIVISION_BY_ZERO,NO_ENGINE_SUBSTITUTION'"
    )
}

pub(crate) fn configure(
    db: &mut Database,
    get: impl Fn(&'static str) -> Option<String>,
    zone: &str,
    collation: &str,
) {
    for key in [
        "DB_URL",
        "DB_SOCKET",
        "DB_READ_HOSTS",
        "DB_WRITE_URL",
        "MYSQL_ATTR_SSL_CA",
    ] {
        assert!(
            get(key).is_none_or(|s| s.is_empty()),
            "unsupported MySQL setting: {key}"
        );
    }
    assert!(
        get("DB_CONNECTION").is_none_or(|s| s == "mysql"),
        "expected DB_CONNECTION=mysql"
    );
    assert!(
        get("DB_CHARSET").is_none_or(|s| s == "utf8mb4"),
        "unsupported MySQL DB_CHARSET"
    );
    // PHP prepares each statement anew. The server settles a parameter's type at the first value
    // it is given, so a statement kept for the next one may read that otherwise: text that is no
    // date, compared with a date column.
    let connection = match get("DATABASE_URL").filter(|s| !s.is_empty()) {
        Some(url) => {
            assert!(
                url.starts_with("mysql://") && !url.contains(['?', '#']),
                "unsupported MySQL DATABASE_URL"
            );
            ConnectionConfig::new(format!("{url}?statement_cache_capacity=0"))
        }
        None => {
            let port =
                get("DB_PORT").map_or(3306, |s| s.parse::<u16>().expect("invalid MySQL DB_PORT"));
            let name = get("DB_DATABASE")
                .filter(|s| !s.is_empty())
                .expect("MySQL requires DB_DATABASE");
            ConnectionConfig::mysql(
                MySqlOptions::new()
                    .host(get("DB_HOST").unwrap_or_else(|| "127.0.0.1".into()))
                    .port(port)
                    .database(name)
                    .username(get("DB_USERNAME").unwrap_or_else(|| "root".into()))
                    .password(get("DB_PASSWORD").unwrap_or_default())
                    .statement_cache_capacity(0),
            )
        }
    };
    // laravel-rust-database 0.5.0, db/driver/mysql.rs:78 sets UTC before the
    // per-connection initializers in db/pools.rs:345-350.
    db.default = "mysql".to_owned();
    db.add_connection(
        "mysql",
        connection
            .time_precision(0)
            .initialize(AssertSqlSafe(session(zone, collation))),
    );
}

/// PHP binds a number with a fraction and text as text, and MySQL converts it to the column's
/// type: `2.5` is stored as 3 and `1e3` as 1000. Take what spells a whole number a signed 64-bit
/// integer holds; the column's own range is the server's to check.
pub(crate) fn whole_number(v: &serde_json::Value) -> laravel::Result<()> {
    let whole = match v {
        serde_json::Value::Number(n) => n.is_i64(),
        serde_json::Value::String(s) => {
            let text = s.trim_matches(' ');
            let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
            digits.bytes().all(|b| b.is_ascii_digit()) && text.parse::<i64>().is_ok()
        }
        _ => true,
    };
    if whole {
        Ok(())
    } else {
        Err(crate::php::not_translated(
            "a value MySQL converts to a whole number, written to an integer column",
        ))
    }
}

/// The driver boxes the original failure when it constructs ColumnDecode.
/// Compare diagnostics produced by the same integer and calendar decoders,
/// never a substring of an application exception or a SQL statement.
pub(crate) fn column_decode(message: &str) -> Option<laravel::Error> {
    if message == i64::try_from(u64::MAX).unwrap_err().to_string()
        || message == u64::MAX.to_string().parse::<i64>().unwrap_err().to_string()
    {
        return Some(crate::php::not_translated("MySQL integer outside the signed 64-bit range"));
    }
    if message == laravel::time::civil::DateTime::new(0, 0, 0, 0, 0, 0, 0).unwrap_err().to_string() {
        return Some(crate::php::not_translated("MySQL zero date"));
    }
    let far = crate::clock::out_of_range();
    if message == far.to_string() {
        return Some(far);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::session;

    #[test]
    fn unsupported_column_values_stop_before_rendering() {
        let cases: [laravel::Error; 3] = [
            i64::try_from(u64::MAX).unwrap_err().into(),
            laravel::time::civil::DateTime::new(0, 0, 0, 0, 0, 0, 0).unwrap_err().into(),
            crate::clock::out_of_range(),
        ];
        assert_eq!(crate::clock::out_of_range().to_string(), crate::php::DATE_RANGE_GAP);
        for source in cases {
            assert!(crate::php::numeric_decode(&source).is_none());
            let error = laravel::Error::new(500, laravel::db::DatabaseError::ColumnDecode {
                index: "value".into(),
                source: source.into(),
            });
            assert_eq!(crate::php::numeric_decode(&error).unwrap().status().as_u16(), 501);
        }
    }

    #[test]
    fn only_whole_numbers_are_bound_to_an_integer_column() {
        use serde_json::json;
        for v in [json!(null), json!(true), json!(-7), json!("7"), json!(" +7 "), json!("007")] {
            assert!(super::whole_number(&v).is_ok(), "{v}");
        }
        for v in [json!(2.0), json!(2.5), json!(u64::MAX), json!(""), json!("2.5"), json!("1e3"), json!("7x"), json!("9223372036854775808")] {
            assert_eq!(super::whole_number(&v).unwrap_err().status().as_u16(), 501, "{v}");
        }
    }

    #[test]
    fn initialization_preserves_the_php_session() {
        assert!(session("", "utf8mb4_unicode_ci").contains("time_zone = DEFAULT"));
        assert!(session("+03:00", "utf8mb4_0900_ai_ci").contains("time_zone = '+03:00'"));
        assert!(session("Europe/Berlin", "utf8mb4_unicode_ci").contains("'Europe/Berlin'"));
    }

    #[test]
    #[should_panic(expected = "unsupported MySQL timezone")]
    fn computed_zone_cannot_add_sql() {
        session("UTC', x='", "utf8mb4_unicode_ci");
    }
}
