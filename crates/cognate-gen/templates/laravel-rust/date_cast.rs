
/// PHP's JSON of a `date` cast (`HasAttributes::serializeDate()`): the start of the day in the
/// app's zone, as `Carbon::toJSON()` writes it.
pub fn date_cast_json<D, S>(day: &D, s: S) -> Result<S::Ok, S::Error>
where
    D: Copy + Into<Option<laravel::time::civil::Date>>,
    S: serde::Serializer,
{
    let Some(day) = (*day).into() else {
        return s.serialize_none();
    };
    let at = crate::clock::from_db_text_in(&day.to_string(), crate::clock::timezone())
        .map_err(serde::ser::Error::custom)?;
    serde::Serialize::serialize(&time_json(at.at()), s)
}

/// [`date_cast_json`] of a value on its own: a column a query picks.
pub fn date_cast_value<D>(day: D) -> laravel::Result<Value>
where
    D: Copy + Into<Option<laravel::time::civil::Date>>,
{
    date_cast_json(&day, serde_json::value::Serializer)
        .map_err(|e| laravel::Error::new(laravel::http::StatusCode::INTERNAL_SERVER_ERROR, e))
}
