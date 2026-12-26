/// The rows Laravel's `DatabasePresenceVerifier` counts for a rule's values (`getCount()`, and
/// `getMultiCount()` for an array's), but for the one whose column `skip` names holds the value
/// beside it, and how many `exists` needs. The statement and the bound values are PHP's, so the
/// server converts and collates them as it does there.
async fn rows_found(table: &str, column: &str, values: &[&Value], list: bool, skip: Option<(&str, &str)>) -> laravel::Result<(i64, i64)> {
    use laravel::db::Value as Bound;
    let name = |name: &str| {
        let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if name.is_empty() || !plain {
            return Err(not_translated("a validation rule on a table or column with this name"));
        }
        Ok(format!("`{name}`"))
    };
    if DATES.contains(&(table, column)) && !values.iter().all(|v| crate::php::a_date(v)) {
        return Err(not_translated("a value that is no date, looked up in a column that may hold dates"));
    }
    let text = |text: &str| Bound::Text(Some(text.to_owned().into()));
    let (table, column) = (name(table)?, name(column)?);
    let mut bound: Vec<Bound<'static>> = Vec::new();
    let mut texts: Vec<String> = Vec::new();
    for value in values {
        // `array_unique()` compares the values as texts.
        let shown = scalar(value)?.unwrap_or_default();
        bound.push(COGNATE_RULE_VALUE);
        if !texts.contains(&shown) {
            texts.push(shown);
        }
    }
    let needed = i64::try_from(texts.len()).unwrap_or(i64::MAX);
    if values.is_empty() {
        return Ok((0, 0));
    }
    let mut sql = if list {
        let marks = vec!["?"; values.len()].join(", ");
        format!("select count(distinct {column}) as aggregate from {table} where {column} in ({marks})")
    } else {
        format!("select count(*) as aggregate from {table} where {column} = ?")
    };
    if let Some((column, id)) = skip {
        sql.push_str(&format!(" and {} <> ?", name(column)?));
        // `prepareUniqueId()`: the text of a whole number is that number.
        bound.push(match id.trim().parse::<i64>() {
            Ok(n) if n.to_string() == id => Bound::BigInteger(Some(n)),
            Ok(_) => return Err(not_translated("a number to ignore that isn't written as one")),
            Err(_) => text(id),
        });
    }
    let mut query = laravel::db::default_connection()?.query(laravel::db::AssertSqlSafe(sql)).use_write_connection();
    for value in bound {
        query = query.bind(value);
    }
    Ok((query.scalar::<i64>().await?.unwrap_or(0), needed))
}
