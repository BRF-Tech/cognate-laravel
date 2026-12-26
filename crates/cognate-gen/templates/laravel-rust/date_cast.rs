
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
    let tz = crate::clock::timezone();
    match crate::clock::from_db_text_in(&day.to_string(), tz) {
        Ok(at) => Ok(time_json(at.at())),
        Err(why) => match last_days_json(day, tz) {
            Some(text) => Ok(Value::String(text)),
            None => Err(why),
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
}

/// Eloquent's change check of a `date` cast, on the text it was given: `Y-m-d H:i:s` of both, and
/// the row's is the start of its day: an hour later where the clocks skip midnight.
pub fn day_changed(
    text: impl Into<Option<String>>,
    original: impl Into<Option<laravel::time::civil::Date>>,
) -> bool {
    day_changed_in(text.into(), original.into(), crate::clock::timezone())
}

fn day_changed_in(
    text: Option<String>,
    original: Option<laravel::time::civil::Date>,
    tz: &laravel::time::tz::TimeZone,
) -> bool {
    use laravel::time::civil::DateTime;
    let (Some(text), Some(day)) = (&text, original) else {
        return text.is_some() != original.is_some();
    };
    let written = |wall: DateTime| {
        match crate::clock::from_db_wall_in(wall, tz) {
            Ok(at) => crate::clock::db_text_in(at, tz),
            // The last days of the year 9999.
            Err(_) => wall.strftime("%Y-%m-%d %H:%M:%S").to_string(),
        }
    };
    let start = DateTime::new(day.year(), day.month(), day.day(), 0, 0, 0, 0).ok();
    match date_wall(text, tz).map(written) {
        Some(sent) => Some(sent) != start.map(written),
        None => true,
    }
}

#[test]
fn a_day_starts_an_hour_later_where_the_clocks_skip_midnight() {
    let tz = laravel::time::tz::TimeZone::get("America/Sao_Paulo").unwrap();
    let day = laravel::time::civil::Date::new(2018, 11, 4).unwrap();
    for (text, changed) in [
        ("2018-11-04", false),
        ("2018-11-04 00:30:00", true),
        ("2018-11-04 01:00:00", false),
        ("2018-11-04 12:00:00", true),
        ("2018-11-03", true),
    ] {
        assert_eq!(day_changed_in(Some(text.to_owned()), Some(day), &tz), changed, "{text}");
    }
}
