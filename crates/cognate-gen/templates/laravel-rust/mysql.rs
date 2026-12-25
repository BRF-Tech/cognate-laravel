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
    let connection = match get("DATABASE_URL").filter(|s| !s.is_empty()) {
        Some(url) => {
            assert!(
                url.starts_with("mysql://") && !url.contains(['?', '#']),
                "unsupported MySQL DATABASE_URL"
            );
            ConnectionConfig::new(url)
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
                    .password(get("DB_PASSWORD").unwrap_or_default()),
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
    None
}

#[cfg(test)]
mod tests {
    use super::session;

    #[test]
    fn unsupported_column_values_stop_before_rendering() {
        let cases: [laravel::Error; 2] = [
            i64::try_from(u64::MAX).unwrap_err().into(),
            laravel::time::civil::DateTime::new(0, 0, 0, 0, 0, 0, 0).unwrap_err().into(),
        ];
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
