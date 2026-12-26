//! The time zone of the PostgreSQL server. PHP's session keeps it when config/database.php names
//! none, and the framework's is in UTC. The two agree only where the server's is UTC too.

/// Runs on each new connection, a tenant's too. The framework has set the session's zone by then,
/// and `reset_val` is still the one of the server, the database or the role.
pub(crate) const SERVER_ZONE: &str = r"DO $zone$
DECLARE
    zone text := (SELECT reset_val FROM pg_catalog.pg_settings WHERE name = 'TimeZone');
BEGIN
    IF lower(zone) NOT IN ('utc', 'etc/utc', 'uct', 'etc/uct', 'universal', 'etc/universal', 'zulu', 'etc/zulu', 'gmt', 'etc/gmt', 'gmt0', 'etc/gmt0', 'gmt+0', 'etc/gmt+0', 'gmt-0', 'etc/gmt-0', 'greenwich', 'etc/greenwich', '<+00>-00') THEN
        RAISE EXCEPTION 'The time zone of the PostgreSQL server, database or role is %, and PHP uses it because config/database.php names none. This application uses UTC. Write ''timezone'' => ''UTC'' in the connection in config/database.php and generate again, or set the zone to UTC there (ALTER DATABASE or ALTER ROLE ... SET timezone TO ''UTC''). Either one changes the time PHP reads and writes: check the stored times first.', zone
            USING ERRCODE = 'CGTZ0';
    END IF;
END
$zone$";

/// Stops the start where [`SERVER_ZONE`] would refuse each connection. A server that can't be
/// reached stops nothing: the first connection asks it.
pub(crate) async fn server_zone() -> laravel::Result<()> {
    let Ok(connection) = laravel::db::default_connection() else {
        return Ok(());
    };
    match connection.query("SELECT 1").scalar::<i32>().await {
        Err(error) if is_refusal(&error) => Err(error),
        _ => Ok(()),
    }
}

fn is_refusal(error: &laravel::Error) -> bool {
    error
        .downcast_ref::<laravel::db::DatabaseError>()
        .and_then(laravel::db::DatabaseError::as_server_error)
        .is_some_and(|e| e.code.as_deref() == Some("CGTZ0"))
}
