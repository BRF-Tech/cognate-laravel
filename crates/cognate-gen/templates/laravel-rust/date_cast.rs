
/// PHP's JSON of a `date` cast (`HasAttributes::serializeDate()`): the start of the day in the
/// app's zone, as `Carbon::toJSON()` writes it.
pub fn date_cast_json<D, S>(day: &D, s: S) -> Result<S::Ok, S::Error>
where
    D: Copy + Into<Option<laravel::time::civil::Date>>,
    S: serde::Serializer,
{
    let shown = date_cast_value(*day).map_err(serde::ser::Error::custom)?;
    serde::Serialize::serialize(&shown, s)
}

/// [`date_cast_json`] of a value on its own: a column a query picks.
pub fn date_cast_value<D>(day: D) -> laravel::Result<Value>
where
    D: Copy + Into<Option<laravel::time::civil::Date>>,
{
    let Some(day) = day.into() else {
        return Ok(Value::Null);
    };
    let at = crate::clock::from_db_text_in(&day.to_string(), crate::clock::timezone())?;
    Ok(time_json(at.at()))
}
