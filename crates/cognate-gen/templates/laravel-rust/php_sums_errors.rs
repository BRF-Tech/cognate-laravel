
/// `$m->column += $n` (`minus`: `-=`) right before `$m->save()`: what the column doesn't hold is
/// PostgreSQL's error, PHP's `QueryException`. `save()` compares the column's integers first, and
/// from PHP 8.5 a float past 64 bits has none: a warning.
pub fn saved_sum<T: Into<i64> + TryFrom<i64>>(a: T, b: T, minus: bool) -> laravel::Result<T> {
    match sum_to_save(a.into(), b.into(), minus, 8 * std::mem::size_of::<T>()) {
        Ok(n) => T::try_from(n).map_err(|_| overflow(if minus { "-" } else { "+" })),
        Err(Unsaved::Range(n, column)) => Err(error(
            QUERY_EXCEPTION,
            format!("SQLSTATE[22003]: Numeric value out of range: 7 ERROR:  value \"{n}\" is out of range for type {column}"),
        )),
        Err(Unsaved::Float(f)) => {
            if let Err(crate::php_version::Stop::Warns(message)) = crate::php_version::float_to_int(f, float_export) {
                return Err(error(&["ErrorException", "Exception", "Throwable"], message));
            }
            Err(error(
                QUERY_EXCEPTION,
                format!("SQLSTATE[22P02]: Invalid text representation: 7 ERROR:  invalid input syntax for type bigint: \"{}\"", float_to_string(f)),
            ))
        }
    }
}

/// An integer operation whose result goes to an `int` parameter: past 64 bits it is a float, PHP's
/// `TypeError`, whose words are `refused`.
pub fn int_passed(a: i64, b: i64, op: String, refused: String) -> laravel::Result<i64> {
    let n = match op.as_str() {
        "+" => a.checked_add(b),
        "-" => a.checked_sub(b),
        _ => a.checked_mul(b),
    };
    n.ok_or_else(|| error(&["TypeError", "Error", "Throwable"], refused))
}
