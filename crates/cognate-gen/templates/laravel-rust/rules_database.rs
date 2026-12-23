
/// Whether the table has a row with the value, as Laravel's `DatabasePresenceVerifier` counts it.
async fn row_exists(table: &str, column: &str, value: &Value) -> laravel::Result<bool> {
    use laravel::validation::{DatabaseRules, Rule, Rules};
    let Some((.., whole)) = COLUMNS.iter().find(|(t, c, _)| *t == table && *c == column) else {
        return Err(not_translated(format!("a validation rule on a column the models don't have: {table}.{column}")));
    };
    let text = scalar(value)?.unwrap_or_default();
    let mut input = Map::new();
    let rule = if *whole {
        // The database reads the text of a number; what else it takes isn't decided here.
        let Some(number) = text.parse::<i64>().ok().filter(|i| i.to_string() == text) else {
            return Err(not_translated("a text that is no whole number, looked up in a column of whole numbers"));
        };
        input.insert("v".to_owned(), number.into());
        Rule::exists_in::<i64>(table, column)
    } else {
        input.insert("v".to_owned(), text.into());
        Rule::exists_in::<String>(table, column)
    };
    match Rules::new().field("v", [rule]).validate(&input).await {
        Ok(()) => Ok(true),
        Err(ValidationError::Invalid(_)) => Ok(false),
        Err(ValidationError::Failed(error)) => Err(error),
    }
}
