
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
