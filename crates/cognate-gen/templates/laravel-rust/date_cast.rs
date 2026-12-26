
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
<<<<<<< HEAD
    let tz = crate::clock::timezone();
    match crate::clock::from_db_text_in(&day.to_string(), tz) {
        Ok(at) => serde::Serialize::serialize(&time_json(at.at()), s),
        Err(why) => match last_days_json(day, tz) {
            Some(text) => s.serialize_str(&text),
            None => Err(serde::ser::Error::custom(why)),
        },
    }
}

/// The same of the last days of the year 9999, which a `Timestamp` doesn't hold: `9999-12-31` is
/// what an app writes for "never". A start past the year 9999 in UTC stays refused.
fn last_days_json(
    day: laravel::time::civil::Date,
    tz: &laravel::time::tz::TimeZone,
) -> Option<String> {
    if (day.year(), day.month()) != (9999, 12) {
        return None;
    }
    let last = laravel::time::Timestamp::MAX;
    let offset = laravel::time::SignedDuration::from_secs(tz.to_offset(last).seconds().into());
    let start = laravel::time::civil::DateTime::new(9999, 12, day.day(), 0, 0, 0, 0).ok()?;
    let utc = start.checked_sub(offset).ok()?;
    Some(utc.strftime("%Y-%m-%dT%H:%M:%S.000000Z").to_string())
}

#[test]
fn the_last_day_of_the_year_9999_is_json() {
    let day = laravel::time::civil::Date::new(9999, 12, 31).unwrap();
    for (zone, want) in [
        ("UTC", Some("9999-12-31T00:00:00.000000Z")),
        ("Europe/Berlin", Some("9999-12-30T23:00:00.000000Z")),
        ("America/Sao_Paulo", Some("9999-12-31T03:00:00.000000Z")),
    ] {
        let tz = laravel::time::tz::TimeZone::get(zone).unwrap();
        assert_eq!(last_days_json(day, &tz).as_deref(), want, "{zone}");
    }
=======
    let at = crate::clock::from_db_text_in(&day.to_string(), crate::clock::timezone())?;
    Ok(time_json(at.at()))
>>>>>>> dac578196bcafbd0f145a630ef231acb18ebb44f
}
