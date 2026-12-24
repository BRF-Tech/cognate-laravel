
/// `where($column, 'like', $pattern)`: the database's own `like`, as PHP asks for it. PostgreSQL's
/// tells upper and lower case apart; laravel-rust's `like` there is `ilike`.
pub fn like(column: laravel::db::Expr, pattern: String) -> laravel::db::Condition {
    let postgres = laravel::db::default_connection()
        .is_ok_and(|c| matches!(c.driver(), laravel::db::Driver::Postgres));
    if postgres {
        column.like_case_sensitive(pattern)
    } else {
        column.like(pattern)
    }
}
