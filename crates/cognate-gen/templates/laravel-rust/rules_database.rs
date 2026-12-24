
/// Whether the table has a row with the value, as Laravel's `DatabasePresenceVerifier` counts it,
/// but for the one whose column `skip` names holds the text beside it.
async fn row_exists(table: &str, column: &str, value: &Value, skip: Option<(&str, &str)>) -> laravel::Result<bool> {
    use laravel::validation::{DatabaseRules, Rule, Rules};
    let whole = |column: &str| {
        COLUMNS
            .iter()
            .find(|(t, c, _)| *t == table && *c == column)
            .map(|(.., whole)| *whole)
            .ok_or_else(|| not_translated(format!("a validation rule on a column the models don't have: {table}.{column}")))
    };
    let number = |text: &str| {
        // The database reads the text of a number; what else it takes isn't decided here.
        text.parse::<i64>()
            .ok()
            .filter(|i| i.to_string() == text)
            .ok_or_else(|| not_translated("a text that is no whole number, looked up in a column of whole numbers"))
    };
    let text = scalar(value)?.unwrap_or_default();
    let mut input = Map::new();
    let mut rule = if whole(column)? {
        // SQLite finds no number for a word; PostgreSQL refuses the query.
        let sqlite = matches!(laravel::db::default_connection()?.driver(), laravel::db::Driver::Sqlite);
        if sqlite && text.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Ok(false);
        }
        input.insert("v".to_owned(), number(&text)?.into());
        Rule::unique_in::<i64>(table, column)
    } else {
        input.insert("v".to_owned(), text.into());
        Rule::unique_in::<String>(table, column)
    };
    if let Some((column, id)) = skip {
        rule = if whole(column)? { rule.ignore(number(id)?) } else { rule.ignore(id.to_owned()) }.ignore_column(column);
    }
    match Rules::new().field("v", [Rule::from(rule)]).validate(&input).await {
        Ok(()) => Ok(false),
        Err(ValidationError::Invalid(_)) => Ok(true),
        Err(ValidationError::Failed(error)) => Err(error),
    }
}
