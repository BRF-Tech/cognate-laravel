//! The app's clock: what translated code reads for PHP's `now()`, `Carbon::now()`,
//! `now()->format(..)`, a model's timestamps and `$date->isPast()`.
//!
//! It is the system clock, unless the differential test's replay shim (`src/replay.rs`) froze it
//! for one request, as PHP's `Carbon::setTestNow()` does for the recorded request
//! (`X-Cognate-Replay-Now`). The frozen time is a Tokio task-local value scoped to that request's future,
//! so it never leaks into another request, and only the replay shim sets it, after its checks.
//!
//! What it doesn't reach:
//! - laravel-rust's own clock (sessions, signed URLs, `laravel::now()`): it can't be set from an
//!   application (`Context::clock` is crate-private in laravel-rust-core 0.1.5,
//!   `src/context/mod.rs:508`, and `Application::travel_to` moves it for the whole application,
//!   from tests, `laravel-rust` 0.1.5 `src/testing.rs:138`);
//! - work that isn't awaited inside the request: a task started with `tokio::spawn` or
//!   `laravel::task::spawn`, a queued job that runs later, an after-commit callback that runs after
//!   the response. Those read the system clock; a job the request dispatches after the commit
//!   takes the frozen time with it (`crate::queueing::run`), as PHP's `sync` job reads it.
//!
//! PHP's `time()` isn't frozen by `Carbon::setTestNow()`, so `php_rt::time()` reads the system
//! clock; `Carbon::now()` in a translated service reads this clock (`php_rt::set_clock`).

#![allow(dead_code)]

use std::sync::OnceLock;

use laravel::time::Timestamp;
use laravel::time::tz::TimeZone;

tokio::task_local! {
    static FROZEN: Timestamp;
}

/// Runs `future` with the clock stopped at `at`. Only the replay shim calls it.
pub async fn frozen<F: std::future::Future>(at: Timestamp, future: F) -> F::Output {
    FROZEN.scope(at, future).await
}

/// The current time: the frozen time inside a replayed request, the system clock otherwise.
pub fn now() -> Timestamp {
    FROZEN.try_with(|at| *at).unwrap_or_else(|_| Timestamp::now())
}

/// The frozen time, when there is one (a job dispatched after the commit takes it along).
pub fn frozen_at() -> Option<Timestamp> {
    FROZEN.try_with(|at| *at).ok()
}

/// The frozen time in whole seconds, when there is one (`php_rt::set_clock`'s source).
pub fn frozen_seconds() -> Option<i64> {
    FROZEN.try_with(|at| at.as_second()).ok()
}

/// An `X-Cognate-Replay-Now` value: ISO 8601 with an offset, as the recorder writes it
/// (`Y-m-d\TH:i:s.uP`).
pub fn parse(text: &str) -> Option<Timestamp> {
    text.trim().parse::<Timestamp>().ok()
}

/// `config('app.timezone')`: the zone PHP's date functions and Carbon use.
pub fn timezone() -> &'static TimeZone {
    static ZONE: OnceLock<TimeZone> = OnceLock::new();
    ZONE.get_or_init(|| {
        let name = timezone_name();
        if name.eq_ignore_ascii_case("UTC") || name.is_empty() {
            TimeZone::UTC
        } else {
            TimeZone::get(&name).unwrap_or(TimeZone::UTC)
        }
    })
}

/// PHP's `date($format)` / Carbon's `format($format)` of a time in the app's zone, for the
/// letters the generator translates (`PHP_DATE_LETTERS` in cognate-gen); `\` escapes the next
/// character, other characters are copied.
pub fn php_format(at: Timestamp, format: &str) -> String {
    let z = at.to_zoned_datetime(timezone().clone());
    let mut out = String::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            'd' => out.push_str(&format!("{:02}", z.day())),
            'j' => out.push_str(&z.day().to_string()),
            'D' => out.push_str(&weekday(z.weekday().to_monday_zero_offset())[..3]),
            'l' => out.push_str(weekday(z.weekday().to_monday_zero_offset())),
            'S' => out.push_str(match z.day() {
                1 | 21 | 31 => "st",
                2 | 22 => "nd",
                3 | 23 => "rd",
                _ => "th",
            }),
            'm' => out.push_str(&format!("{:02}", z.month())),
            'M' => out.push_str(&month(z.month())[..3]),
            'F' => out.push_str(month(z.month())),
            'n' => out.push_str(&z.month().to_string()),
            'Y' => out.push_str(&z.year().to_string()),
            'y' => out.push_str(&format!("{:02}", z.year().rem_euclid(100))),
            'H' => out.push_str(&format!("{:02}", z.hour())),
            'G' => out.push_str(&z.hour().to_string()),
            'h' => out.push_str(&format!("{:02}", (z.hour() + 11) % 12 + 1)),
            'g' => out.push_str(&((z.hour() + 11) % 12 + 1).to_string()),
            'i' => out.push_str(&format!("{:02}", z.minute())),
            's' => out.push_str(&format!("{:02}", z.second())),
            'A' => out.push_str(if z.hour() < 12 { "AM" } else { "PM" }),
            'a' => out.push_str(if z.hour() < 12 { "am" } else { "pm" }),
            'u' => out.push_str(&format!("{:06}", z.subsec_nanosecond() / 1000)),
            'v' => out.push_str(&format!("{:03}", z.subsec_nanosecond() / 1_000_000)),
            'U' => out.push_str(&at.as_second().to_string()),
            'P' => {
                let secs = z.offset().seconds();
                let sign = if secs < 0 { '-' } else { '+' };
                let secs = secs.abs();
                out.push_str(&format!("{sign}{:02}:{:02}", secs / 3600, (secs % 3600) / 60));
            }
            'O' => {
                let secs = z.offset().seconds();
                let sign = if secs < 0 { '-' } else { '+' };
                let secs = secs.abs();
                out.push_str(&format!("{sign}{:02}{:02}", secs / 3600, (secs % 3600) / 60));
            }
            other => out.push(other),
        }
    }
    out
}

fn weekday(from_monday: i8) -> &'static str {
    const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    DAYS[usize::try_from(from_monday).unwrap_or(0)]
}

fn month(number: i8) -> &'static str {
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September",
        "October", "November", "December",
    ];
    MONTHS[usize::try_from(number - 1).unwrap_or(0)]
}

/// Carbon's `$at->diffForHumans()` at `now`, in English: the largest unit, cut.
pub fn diff_for_humans(at: Timestamp, now: Timestamp) -> String {
    diff_for_humans_in(at, now, timezone())
}

fn diff_for_humans_in(at: Timestamp, now: Timestamp, tz: &TimeZone) -> String {
    let (from, to) = if at <= now { (at, now) } else { (now, at) };
    let (a, b) = (wall_in(from, tz), wall_in(to, tz));
    let months = (b[0] * 12 + b[1]) - (a[0] * 12 + a[1]) - i64::from(b[2..] < a[2..]);
    let days = days_from_civil(b[0], b[1], b[2]) - days_from_civil(a[0], a[1], a[2]) - i64::from(b[3..] < a[3..]);
    let seconds = (micros(to) - micros(from)).div_euclid(1_000_000);
    let (count, unit) = [
        (months / 12, "year"),
        (months, "month"),
        (days / 7, "week"),
        (days, "day"),
        (seconds / 3600, "hour"),
        (seconds / 60, "minute"),
    ]
    .into_iter()
    .find(|(count, _)| *count > 0)
    .unwrap_or((seconds, "second"));
    let s = if count == 1 { "" } else { "s" };
    let when = if at <= now { "ago" } else { "from now" };
    format!("{count} {unit}{s} {when}")
}

// --- The column time (`DbTime`): begin.

/// A time column's value: the point in time a model's `datetime` attribute holds, written as
/// Eloquent writes it and read as Eloquent reads it.
///
/// PHP writes the wall clock of the app's zone (`config('app.timezone')`), without the fraction,
/// as `Y-m-d H:i:s` text (`HasAttributes::fromDateTime`), and reads a column's text back as a
/// wall clock in that zone (`asDateTime`), an offset in the text kept. laravel-rust's
/// `Timestamp` binds the UTC instant (SQLite: `Y-m-d\TH:i:sP` text), and its SQLite decode of
/// text with an offset drops the offset, so the generated models hold this type instead.
///
/// There is no `From<Timestamp>`: a value comes from [`db_time`], which drops the fraction as
/// PHP's write does, or from the database. laravel-rust's `#[model]` derive stamps
/// `created_at` / `updated_at` from its own clock through `From<Timestamp>`; the generated models
/// declare them as raw identifiers (`r#created_at`), which the derive doesn't recognise, and set
/// both themselves on every write (`tests/stamp_guard.rs` in cognate-gen).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DbTime(Timestamp);

impl DbTime {
    /// The point in time.
    pub fn at(self) -> Timestamp {
        self.0
    }
}

impl std::ops::Deref for DbTime {
    type Target = Timestamp;

    fn deref(&self) -> &Timestamp {
        &self.0
    }
}

impl From<DbTime> for Timestamp {
    fn from(v: DbTime) -> Timestamp {
        v.0
    }
}

/// A time as PHP writes it to a time column: Eloquent's `Y-m-d H:i:s` drops the fraction (the
/// second it falls in, before 1970 too).
pub fn db_time(at: Timestamp) -> DbTime {
    let second = at.as_second() - i64::from(at.subsec_nanosecond() < 0);
    DbTime(Timestamp::from_second(second).unwrap_or(at))
}

/// The wall clock `v` is written as in `tz`, to the second.
fn db_wall_in(v: DbTime, tz: &TimeZone) -> laravel::time::civil::DateTime {
    tz.to_datetime(db_time(v.0).0)
}

/// The text PHP writes for `v` in an app whose zone is `tz` (`Y-m-d H:i:s`).
pub fn db_text_in(v: DbTime, tz: &TimeZone) -> String {
    db_wall_in(v, tz).strftime("%Y-%m-%d %H:%M:%S").to_string()
}

/// A wall clock a column holds, read in the app's zone `tz` as PHP reads it: a wall clock a DST
/// gap skips moves forward by the gap, one a fold repeats takes the offset the zone has at that
/// wall clock read as UTC (PHP's pick: the later one in Europe/Berlin, the earlier one in
/// America/New_York). One past the years a `Timestamp` holds answers 501 ([`out_of_range`]).
pub fn from_db_wall_in(
    wall: laravel::time::civil::DateTime,
    tz: &TimeZone,
) -> laravel::Result<DbTime> {
    use laravel::time::tz::{AmbiguousOffset, Offset};
    let offset = match tz.to_ambiguous_timestamp(wall).offset() {
        AmbiguousOffset::Unambiguous { offset } => offset,
        AmbiguousOffset::Gap { before, .. } => before,
        AmbiguousOffset::Fold { before, after } => {
            let picked = Offset::UTC
                .to_timestamp(wall)
                .map(|guess| tz.to_offset(guess))
                .unwrap_or(before);
            if picked == after { after } else { before }
        }
    };
    offset
        .to_timestamp(wall)
        .map(DbTime)
        .map_err(|_| out_of_range())
}

/// The text a time column holds, read as PHP reads it in an app whose zone is `tz`: `Y-m-d` is
/// the start of that day, `Y-m-d H:i:s` (a fraction kept) a wall clock in `tz`, and text with
/// `Z` or an offset (`T` or a space before the time) that point in time. Carbon reads some other
/// text too (`tomorrow`, an overflowing day) and throws at the rest; this code can't tell which,
/// so any other text answers 501 ([`crate::php::not_translated`]).
pub fn from_db_text_in(text: &str, tz: &TimeZone) -> laravel::Result<DbTime> {
    fn digits(s: &str, min: usize, max: usize) -> Option<(i64, &str)> {
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        if n < min || n > max {
            return None;
        }
        Some((s[..n].parse().ok()?, &s[n..]))
    }
    fn parts(s: &str) -> Option<(laravel::time::civil::DateTime, Option<i32>)> {
        let (y, r) = match s.strip_prefix('-') {
            Some(rest) => digits(rest, 4, 4).map(|(y, r)| (-y, r))?,
            None => digits(s, 4, 4)?,
        };
        let (mo, r) = digits(r.strip_prefix('-')?, 1, 2)?;
        let (d, r) = digits(r.strip_prefix('-')?, 1, 2)?;
        let (mut h, mut mi, mut sec, mut nanos, mut r) = (0, 0, 0, 0, r);
        if let Some(rest) = r.strip_prefix(['T', 't', ' ']) {
            let (hh, rest) = digits(rest, 2, 2)?;
            let (mm, mut rest) = digits(rest.strip_prefix(':')?, 2, 2)?;
            (h, mi) = (hh, mm);
            if let Some(more) = rest.strip_prefix(':') {
                let (ss, more) = digits(more, 2, 2)?;
                sec = ss;
                rest = more;
                if let Some(frac) = rest.strip_prefix('.') {
                    let n = frac.bytes().take_while(u8::is_ascii_digit).count();
                    if n == 0 || n > 9 {
                        return None;
                    }
                    nanos = format!("{:0<9}", &frac[..n]).parse().ok()?;
                    rest = &frac[n..];
                }
            }
            r = rest;
        }
        let offset = match r.trim_end() {
            "" => None,
            "Z" | "z" => Some(0),
            z => {
                let (sign, z) = match z.strip_prefix('+') {
                    Some(z) => (1, z),
                    None => (-1, z.strip_prefix('-')?),
                };
                let (oh, z) = digits(z, 2, 2)?;
                let om = match z.strip_prefix(':').unwrap_or(z) {
                    "" => 0,
                    m => match digits(m, 2, 2)? {
                        (m, "") => m,
                        _ => return None,
                    },
                };
                Some(sign * i32::try_from(oh * 3600 + om * 60).ok()?)
            }
        };
        let wall = laravel::time::civil::DateTime::new(
            i16::try_from(y).ok()?,
            i8::try_from(mo).ok()?,
            i8::try_from(d).ok()?,
            i8::try_from(h).ok()?,
            i8::try_from(mi).ok()?,
            i8::try_from(sec).ok()?,
            i32::try_from(nanos).ok()?,
        )
        .ok()?;
        Some((wall, offset))
    }
    let Some((wall, offset)) = parts(text.trim()) else {
        return Err(crate::php::not_translated(crate::php::TIME_TEXT_GAP));
    };
    match offset {
        None => from_db_wall_in(wall, tz),
        Some(seconds) => laravel::time::tz::Offset::from_seconds(seconds)
            .ok()
            .and_then(|o| o.to_timestamp(wall).ok())
            .map(DbTime)
            .ok_or_else(out_of_range),
    }
}

impl laravel::db::Nullable for DbTime {
    fn null() -> laravel::db::Value<'static> {
        laravel::db::Value::DateTime(None)
    }
}

impl From<DbTime> for laravel::db::Value<'_> {
    fn from(v: DbTime) -> Self {
        laravel::db::Value::DateTime(Some(db_wall_in(v, timezone())))
    }
}

impl From<&DbTime> for laravel::db::Value<'_> {
    fn from(v: &DbTime) -> Self {
        (*v).into()
    }
}

impl From<&&DbTime> for laravel::db::Value<'_> {
    fn from(v: &&DbTime) -> Self {
        (**v).into()
    }
}

/// SQLite holds text, which is read here as PHP reads it (laravel-rust's own decode drops an
/// offset); PostgreSQL's `timestamp` is a wall clock, and its `timestamp with time zone` (mapped
/// in an app whose zone is a fixed `UTC` only) a point in time.
impl laravel::db::Decode for DbTime {
    fn decode(row: &laravel::db::Row, index: usize) -> laravel::Result<Self> {
        read_column(row, index)
    }
}

fn read_column(row: &laravel::db::Row, index: usize) -> laravel::Result<DbTime> {
    if let Ok(text) = <String as laravel::db::Decode>::decode(row, index) {
        // In UTC, as JSON has it, a day of the year 0 may be one of the year before.
        let at = from_db_text_in(&text, timezone())?;
        if TimeZone::UTC.to_datetime(at.0).year() < 0 {
            return Err(crate::php::not_translated(crate::php::DATE_BC_GAP));
        }
        return Ok(at);
    }
    if let Ok(wall) = <laravel::time::civil::DateTime as laravel::db::Decode>::decode(row, index) {
        return from_db_wall_in(php_parses(wall)?, timezone());
    }
    let at = <Timestamp as laravel::db::Decode>::decode(row, index)?;
    php_parses(TimeZone::UTC.to_datetime(at)).map(|_| DbTime(at))
}

/// PHP can't parse PostgreSQL's text of a time before the year 1 (`0044-03-15 00:00:00 BC`): the
/// code that asks for the column gets a `DateMalformedStringException`.
fn php_parses(
    wall: laravel::time::civil::DateTime,
) -> laravel::Result<laravel::time::civil::DateTime> {
    if wall.year() < 1 {
        return Err(crate::php::not_translated(crate::php::DATE_BC_GAP));
    }
    Ok(wall)
}

#[test]
fn a_stored_date_before_the_year_1_stops() {
    let wall = |year| laravel::time::civil::DateTime::new(year, 3, 15, 1, 2, 3, 0).unwrap();
    for year in [-43, 0] {
        let why = php_parses(wall(year)).unwrap_err();
        assert_eq!(why.to_string(), crate::php::DATE_BC_GAP, "{year}");
    }
    for year in [1, 2026, 9999] {
        assert_eq!(php_parses(wall(year)).unwrap(), wall(year));
    }
}

/// PHP's JSON of a model's time (`HasAttributes::serializeDate()`): `Carbon::toJSON()`, always with
/// six digits of a fraction, which a `Timestamp` leaves out when there is none.
impl serde::Serialize for DbTime {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(&crate::php::time_json(self.0), s)
    }
}

impl<'de> serde::Deserialize<'de> for DbTime {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        <Timestamp as serde::Deserialize>::deserialize(d).map(DbTime)
    }
}

impl laravel::model::__Date for DbTime {}
impl laravel::model::__Time for DbTime {}
impl laravel::model::Ordered for DbTime {
    type Value = DbTime;
}

/// A value translated code reads as a point in time: a time column's (`DbTime`), a time's, or
/// an optional one.
pub trait AtTime {
    type At;
    fn at_time(self) -> Self::At;
}

impl AtTime for DbTime {
    type At = Timestamp;

    fn at_time(self) -> Timestamp {
        self.0
    }
}

impl AtTime for Timestamp {
    type At = Timestamp;

    fn at_time(self) -> Timestamp {
        self
    }
}

impl<T: AtTime> AtTime for Option<T> {
    type At = Option<T::At>;

    fn at_time(self) -> Self::At {
        self.map(T::at_time)
    }
}

impl<T: AtTime> AtTime for Vec<T> {
    type At = Vec<T::At>;

    fn at_time(self) -> Self::At {
        self.into_iter().map(T::at_time).collect()
    }
}

/// A model's time attribute as translated code reads it (`$post->created_at`): the point in time.
pub fn at<T: AtTime>(v: T) -> T::At {
    v.at_time()
}

// --- The column time (`DbTime`): end.

/// PHP's `$date->isPast()`: strictly before now.
pub fn is_past(at: Timestamp) -> bool {
    at < now()
}

/// PHP's `$date->isFuture()`: strictly after now.
pub fn is_future(at: Timestamp) -> bool {
    at > now()
}

// ---------------------------------------------------------------------------------------------
// Carbon's arithmetic and differences (generators v0.12), as nesbot/carbon 3.13 computes them on
// PHP's `DateTime` (timelib) in the app's zone. Carbon holds whole microseconds, so every
// operation first drops what lies below one.
// ---------------------------------------------------------------------------------------------

/// A time in whole microseconds since the epoch, as PHP's `DateTime` holds it.
fn micros(at: Timestamp) -> i64 {
    at.as_nanosecond().div_euclid(1000) as i64
}

/// A date beyond the years jiff represents (-9999..=9999): PHP's `DateTime` would go on.
pub fn out_of_range() -> laravel::Error {
    crate::php::not_translated("a date beyond the years -9999..9999 isn't translated")
}

/// The wall time of `at` in `tz`, to the microsecond: year, month, day, hour, minute, second,
/// microsecond.
fn wall_in(at: Timestamp, tz: &TimeZone) -> [i64; 7] {
    let at = Timestamp::from_microsecond(micros(at)).unwrap_or(at);
    let dt = tz.to_datetime(at);
    [
        i64::from(dt.year()),
        i64::from(dt.month()),
        i64::from(dt.day()),
        i64::from(dt.hour()),
        i64::from(dt.minute()),
        i64::from(dt.second()),
        i64::from(dt.subsec_nanosecond() / 1000),
    ]
}

/// Days since 1970-01-01 of a proleptic Gregorian date (timelib's `timelib_epoch_days_from_time`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date `days` after 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// A wall time back to a point in time, as timelib's `timelib_update_ts` reads relative fields
/// (`do_range_limit`): months past December carry into the year, days past the month's end into
/// the next month (PHP's overflow: 31 January plus one month is 3 March). A wall time a DST gap
/// skips moves forward by the gap, an ambiguous one takes the earlier offset (jiff's
/// `compatible`).
fn from_wall_in(w: [i64; 7], tz: &TimeZone) -> laravel::Result<Timestamp> {
    let months = w[0] * 12 + (w[1] - 1);
    let days = days_from_civil(months.div_euclid(12), months.rem_euclid(12) + 1, 1) + (w[2] - 1);
    let (y, m, d) = civil_from_days(days);
    let dt = i16::try_from(y)
        .ok()
        .and_then(|y| {
            laravel::time::civil::DateTime::new(
                y,
                m as i8,
                d as i8,
                w[3] as i8,
                w[4] as i8,
                w[5] as i8,
                (w[6] * 1000) as i32,
            )
            .ok()
        })
        .ok_or_else(out_of_range)?;
    tz.to_timestamp(dt).map_err(|_| out_of_range())
}

/// Carbon's `addMonths($n)` / `subMonths($n)` (`addUnit('month', ..)`, months overflow, the
/// default): PHP's `DateTime::add()` of `n` months on the wall time, the day kept and carried
/// into the next month when the month is shorter.
fn add_months_in(at: Timestamp, n: i64, tz: &TimeZone) -> laravel::Result<Timestamp> {
    if n == 0 {
        return Ok(at);
    }
    let mut w = wall_in(at, tz);
    w[1] += n;
    from_wall_in(w, tz)
}

/// Carbon's `addDays($n)` / `subDays($n)`: `n` days on the wall time, the time of day kept.
fn add_days_in(at: Timestamp, n: i64, tz: &TimeZone) -> laravel::Result<Timestamp> {
    if n == 0 {
        return Ok(at);
    }
    let mut w = wall_in(at, tz);
    w[2] += n;
    from_wall_in(w, tz)
}

/// `$date->addMonths($n)` (a negative `n` subtracts) in the app's zone.
pub fn add_months(at: Timestamp, n: i64) -> laravel::Result<Timestamp> {
    add_months_in(at, n, timezone())
}

/// `$date->addDays($n)` (a negative `n` subtracts) in the app's zone.
pub fn add_days(at: Timestamp, n: i64) -> laravel::Result<Timestamp> {
    add_days_in(at, n, timezone())
}

/// `$date->subMonths($n)` (Carbon's `subUnit`: `addUnit` of `-$n`) in the app's zone.
pub fn sub_months(at: Timestamp, n: i64) -> laravel::Result<Timestamp> {
    add_months_in(at, n.checked_neg().ok_or_else(out_of_range)?, timezone())
}

/// `$date->subDays($n)` in the app's zone.
pub fn sub_days(at: Timestamp, n: i64) -> laravel::Result<Timestamp> {
    add_days_in(at, n.checked_neg().ok_or_else(out_of_range)?, timezone())
}

/// Carbon's `lt()`: PHP compares two `DateTime`s by their microseconds since the epoch.
pub fn lt(a: Timestamp, b: Timestamp) -> bool {
    micros(a) < micros(b)
}

/// Carbon's `gt()`.
pub fn gt(a: Timestamp, b: Timestamp) -> bool {
    micros(a) > micros(b)
}

/// Carbon's `lte()`.
pub fn lte(a: Timestamp, b: Timestamp) -> bool {
    micros(a) <= micros(b)
}

/// Carbon's `gte()`.
pub fn gte(a: Timestamp, b: Timestamp) -> bool {
    micros(a) >= micros(b)
}

/// timelib's `timelib_diff_days()` of two times in one zone, `start` not after `end`: whole
/// days between their wall dates, one less when `end`'s time of day comes before `start`'s
/// (compared as timelib's decimal hours).
fn whole_days_in(start: Timestamp, end: Timestamp, tz: &TimeZone) -> i64 {
    let a = wall_in(start, tz);
    let b = wall_in(end, tz);
    let hour = |w: &[i64; 7]| {
        (w[3] as f64 + w[4] as f64 / 60.0 + w[5] as f64 / 3600.0) + w[6] as f64 / 3_600_000_000.0
    };
    let mut days = (days_from_civil(b[0], b[1], b[2]) - days_from_civil(a[0], a[1], a[2])).abs();
    if hour(&b) < hour(&a) && days > 0 {
        days -= 1;
    }
    days
}

/// Carbon 3's `$this->diffInDays($date)` (signed, a float,
/// `Carbon\Traits\Difference::diffInDays()`): the whole days of `DateTime::diff()`, then the
/// fraction of the day the rest makes between the two wall-clock day boundaries around it.
fn diff_in_days_in(this: Timestamp, date: Timestamp, tz: &TimeZone) -> laravel::Result<f64> {
    let negative = micros(date) < micros(this);
    let (start, end) = if negative { (date, this) } else { (this, date) };
    let days_a = whole_days_in(start, end, tz);
    let floor_end = add_days_in(start, days_a, tz)?;
    let days_b = days_a + if micros(floor_end) <= micros(end) { 1 } else { -1 };
    let ceil_end = add_days_in(start, days_b, tz)?;
    let between = (micros(ceil_end) - micros(floor_end)) as f64;
    let to_end = (micros(end) - micros(floor_end)) as f64;
    let sign = if negative { -1.0 } else { 1.0 };
    Ok(sign * (days_a as f64 * (between - to_end) + days_b as f64 * to_end) / between)
}

/// Carbon 3's `$this->diffInMonths($date)` (signed, a float,
/// `Carbon\Traits\Difference::diffInMonths()`): whole months by the wall dates (`Y`, `m`, then
/// `dHisu` compared), then the fraction of the next month the rest makes, in days.
fn diff_in_months_in(this: Timestamp, date: Timestamp, tz: &TimeZone) -> laravel::Result<f64> {
    let s = wall_in(this, tz);
    let e = wall_in(date, tz);
    let mut months = (e[0] - s[0]) * 12 + e[1] - s[1];
    if months > 0 && s[2..] > e[2..] {
        months -= 1;
    } else if months < 0 && s[2..] < e[2..] {
        months += 1;
    }
    let ascending = micros(this) <= micros(date);
    let sign: i64 = if ascending { 1 } else { -1 };
    let months = months.abs();
    let (start, end) = if ascending { (this, date) } else { (date, this) };
    let floor_end = add_months_in(start, months, tz)?;
    if micros(floor_end) >= micros(end) {
        // `$sign * $monthsDiff`: two integers (no negative zero), returned as a float.
        return Ok((sign * months) as f64);
    }
    let ceil_end = add_months_in(start, months + 1, tz)?;
    let to_floor = diff_in_days_in(floor_end, end, tz)?;
    let to_ceil = diff_in_days_in(end, ceil_end, tz)?;
    Ok(sign as f64 * (months as f64 + to_floor / (to_ceil + to_floor)))
}

/// `$this->diffInDays($date)` in the app's zone.
pub fn diff_in_days(this: Timestamp, date: Timestamp) -> laravel::Result<f64> {
    diff_in_days_in(this, date, timezone())
}

/// `$this->diffInMonths($date)` in the app's zone.
pub fn diff_in_months(this: Timestamp, date: Timestamp) -> laravel::Result<f64> {
    diff_in_months_in(this, date, timezone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_frozen_time_stays_in_its_own_request() {
        let a = parse("2026-01-02T03:04:05.000000+00:00").unwrap();
        let b = parse("2030-06-07T08:09:10.000000+00:00").unwrap();
        let first = tokio::spawn(frozen(a, async move {
            for _ in 0..50 {
                assert_eq!(now(), a);
                tokio::task::yield_now().await;
            }
            now()
        }));
        let second = tokio::spawn(frozen(b, async move {
            for _ in 0..50 {
                assert_eq!(now(), b);
                tokio::task::yield_now().await;
            }
            now()
        }));
        assert_eq!(first.await.unwrap(), a);
        assert_eq!(second.await.unwrap(), b);
        // Outside a frozen request: the system clock.
        assert_ne!(now(), a);
        assert_ne!(now(), b);
        assert_eq!(frozen_seconds(), None);
    }

    #[tokio::test]
    async fn a_spawned_task_reads_the_system_clock() {
        let at = parse("2001-01-01T00:00:00+00:00").unwrap();
        frozen(at, async {
            assert_eq!(now(), at);
            assert_eq!(frozen_seconds(), Some(at.as_second()));
            let spawned = tokio::spawn(async { now() }).await.unwrap();
            assert_ne!(spawned, at);
        })
        .await;
    }

    #[test]
    fn formats_like_php() {
        let at = parse("2026-12-03T09:05:07.123456+00:00").unwrap();
        assert_eq!(php_format(at, "Y-m-d H:i"), "2026-12-03 09:05");
        assert_eq!(php_format(at, "\\D\\a\\y j/n/y g A"), "Day 3/12/26 9 AM");
        assert_eq!(php_format(at, "u v U"), format!("123456 123 {}", at.as_second()));
        assert!(parse("not a date").is_none());
        assert_eq!(db_time(at).at().as_second(), at.as_second());
        assert_eq!(db_time(at).at().subsec_nanosecond(), 0);
    }

    /// php/tests/fixtures/time-writes.json, which PHP wrote (the example app's `TimeWritesTest`, Laravel 13
    /// written and 12 checked, SQLite and PostgreSQL): (driver, the app's zone, how the value reaches the
    /// column (`now`: a point in time written, a Carbon in the app's zone; `zone`: a Carbon in another
    /// zone, which PHP writes as its own wall clock; `text`: text written to a `datetime`-cast
    /// attribute; `read`: text the column held), case, the value, the text the column holds after the
    /// write, the attribute in `toArray()`).
    const TIME_WRITES: &[(&str, &str, &str, &str, &str, &str, &str)] = &[
        ("sqlite", "UTC", "now", "a regular time", "2026-03-04T05:06:07.250000+00:00", "2026-03-04 05:06:07", "2026-03-04T05:06:07.000000Z"),
        ("sqlite", "Europe/Berlin", "now", "winter time", "2026-03-04T05:06:07.250000+00:00", "2026-03-04 06:06:07", "2026-03-04T05:06:07.000000Z"),
        ("sqlite", "Europe/Berlin", "now", "summer time", "2026-07-04T05:06:07.250000+00:00", "2026-07-04 07:06:07", "2026-07-04T05:06:07.000000Z"),
        ("sqlite", "Europe/Istanbul", "now", "a fixed offset", "2026-03-04T05:06:07.250000+00:00", "2026-03-04 08:06:07", "2026-03-04T05:06:07.000000Z"),
        ("sqlite", "America/New_York", "now", "a negative offset on the day before UTC", "2026-03-04T03:06:07.250000+00:00", "2026-03-03 22:06:07", "2026-03-04T03:06:07.000000Z"),
        ("sqlite", "Europe/Berlin", "now", "the first 02:30 of the autumn fold", "2026-10-25T00:30:00.250000+00:00", "2026-10-25 02:30:00", "2026-10-25T01:30:00.000000Z"),
        ("sqlite", "Europe/Berlin", "now", "the second 02:30 of the autumn fold", "2026-10-25T01:30:00.250000+00:00", "2026-10-25 02:30:00", "2026-10-25T01:30:00.000000Z"),
        ("sqlite", "Europe/Berlin", "now", "the last second before the spring gap", "2026-03-29T00:59:59.750000+00:00", "2026-03-29 01:59:59", "2026-03-29T00:59:59.000000Z"),
        ("sqlite", "Europe/Berlin", "now", "the first second after the spring gap", "2026-03-29T01:00:00.250000+00:00", "2026-03-29 03:00:00", "2026-03-29T01:00:00.000000Z"),
        ("sqlite", "UTC", "now", "half a second before 1970", "1969-12-31T23:59:59.500000+00:00", "1969-12-31 23:59:59", "1969-12-31T23:59:59.000000Z"),
        ("sqlite", "Europe/Berlin", "now", "half a second before 1970 in the app zone", "1969-12-31T22:59:59.500000+00:00", "1969-12-31 23:59:59", "1969-12-31T22:59:59.000000Z"),
        ("sqlite", "UTC", "now", "a fraction in 1960", "1960-06-15T12:00:00.250000+00:00", "1960-06-15 12:00:00", "1960-06-15T12:00:00.000000Z"),
        ("pgsql", "UTC", "now", "a regular time", "2026-03-04T05:06:07.250000+00:00", "2026-03-04 05:06:07", "2026-03-04T05:06:07.000000Z"),
        ("pgsql", "Europe/Berlin", "now", "winter time", "2026-03-04T05:06:07.250000+00:00", "2026-03-04 06:06:07", "2026-03-04T05:06:07.000000Z"),
        ("pgsql", "Europe/Berlin", "now", "summer time", "2026-07-04T05:06:07.250000+00:00", "2026-07-04 07:06:07", "2026-07-04T05:06:07.000000Z"),
        ("pgsql", "Europe/Istanbul", "now", "a fixed offset", "2026-03-04T05:06:07.250000+00:00", "2026-03-04 08:06:07", "2026-03-04T05:06:07.000000Z"),
        ("pgsql", "America/New_York", "now", "a negative offset on the day before UTC", "2026-03-04T03:06:07.250000+00:00", "2026-03-03 22:06:07", "2026-03-04T03:06:07.000000Z"),
        ("pgsql", "Europe/Berlin", "now", "the first 02:30 of the autumn fold", "2026-10-25T00:30:00.250000+00:00", "2026-10-25 02:30:00", "2026-10-25T01:30:00.000000Z"),
        ("pgsql", "Europe/Berlin", "now", "the second 02:30 of the autumn fold", "2026-10-25T01:30:00.250000+00:00", "2026-10-25 02:30:00", "2026-10-25T01:30:00.000000Z"),
        ("pgsql", "Europe/Berlin", "now", "the last second before the spring gap", "2026-03-29T00:59:59.750000+00:00", "2026-03-29 01:59:59", "2026-03-29T00:59:59.000000Z"),
        ("pgsql", "Europe/Berlin", "now", "the first second after the spring gap", "2026-03-29T01:00:00.250000+00:00", "2026-03-29 03:00:00", "2026-03-29T01:00:00.000000Z"),
        ("pgsql", "UTC", "now", "half a second before 1970", "1969-12-31T23:59:59.500000+00:00", "1969-12-31 23:59:59", "1969-12-31T23:59:59.000000Z"),
        ("pgsql", "Europe/Berlin", "now", "half a second before 1970 in the app zone", "1969-12-31T22:59:59.500000+00:00", "1969-12-31 23:59:59", "1969-12-31T22:59:59.000000Z"),
        ("pgsql", "UTC", "now", "a fraction in 1960", "1960-06-15T12:00:00.250000+00:00", "1960-06-15 12:00:00", "1960-06-15T12:00:00.000000Z"),
        ("sqlite", "UTC", "now", "a microsecond before 1970", "1969-12-31T23:59:59.999999+00:00", "1969-12-31 23:59:59", "1969-12-31T23:59:59.000000Z"),
        ("sqlite", "Europe/Berlin", "now", "a Carbon in the app zone", "2026-01-02T02:04:05.250000+00:00", "2026-01-02 03:04:05", "2026-01-02T02:04:05.000000Z"),
        ("sqlite", "Europe/Berlin", "zone", "a Carbon in UTC", "2026-01-02T02:04:05.250000+00:00", "2026-01-02 02:04:05", "2026-01-02T01:04:05.000000Z"),
        ("sqlite", "Europe/Berlin", "zone", "a Carbon in Europe/Istanbul", "2026-01-02T02:04:05.250000+00:00", "2026-01-02 05:04:05", "2026-01-02T04:04:05.000000Z"),
        ("sqlite", "Europe/Berlin", "text", "Y-m-d H:i:s text", "2026-01-02 03:04:05", "2026-01-02 03:04:05", "2026-01-02T02:04:05.000000Z"),
        ("sqlite", "Europe/Berlin", "text", "a wall time the spring gap skips", "2026-03-29 02:30:00", "2026-03-29 03:30:00", "2026-03-29T01:30:00.000000Z"),
        ("sqlite", "Europe/Berlin", "text", "a wall time the autumn fold repeats", "2026-10-25 02:30:00", "2026-10-25 02:30:00", "2026-10-25T01:30:00.000000Z"),
        ("sqlite", "America/New_York", "text", "a wall time the spring gap skips", "2026-03-08 02:30:00", "2026-03-08 03:30:00", "2026-03-08T07:30:00.000000Z"),
        ("sqlite", "America/New_York", "text", "a wall time the autumn fold repeats", "2026-11-01 01:30:00", "2026-11-01 01:30:00", "2026-11-01T05:30:00.000000Z"),
        ("pgsql", "UTC", "now", "a microsecond before 1970", "1969-12-31T23:59:59.999999+00:00", "1969-12-31 23:59:59", "1969-12-31T23:59:59.000000Z"),
        ("pgsql", "Europe/Berlin", "now", "a Carbon in the app zone", "2026-01-02T02:04:05.250000+00:00", "2026-01-02 03:04:05", "2026-01-02T02:04:05.000000Z"),
        ("pgsql", "Europe/Berlin", "zone", "a Carbon in UTC", "2026-01-02T02:04:05.250000+00:00", "2026-01-02 02:04:05", "2026-01-02T01:04:05.000000Z"),
        ("pgsql", "Europe/Berlin", "zone", "a Carbon in Europe/Istanbul", "2026-01-02T02:04:05.250000+00:00", "2026-01-02 05:04:05", "2026-01-02T04:04:05.000000Z"),
        ("pgsql", "Europe/Berlin", "text", "Y-m-d H:i:s text", "2026-01-02 03:04:05", "2026-01-02 03:04:05", "2026-01-02T02:04:05.000000Z"),
        ("pgsql", "Europe/Berlin", "text", "a wall time the spring gap skips", "2026-03-29 02:30:00", "2026-03-29 03:30:00", "2026-03-29T01:30:00.000000Z"),
        ("pgsql", "Europe/Berlin", "text", "a wall time the autumn fold repeats", "2026-10-25 02:30:00", "2026-10-25 02:30:00", "2026-10-25T01:30:00.000000Z"),
        ("pgsql", "America/New_York", "text", "a wall time the spring gap skips", "2026-03-08 02:30:00", "2026-03-08 03:30:00", "2026-03-08T07:30:00.000000Z"),
        ("pgsql", "America/New_York", "text", "a wall time the autumn fold repeats", "2026-11-01 01:30:00", "2026-11-01 01:30:00", "2026-11-01T05:30:00.000000Z"),
        ("sqlite", "UTC", "read", "Y-m-d H:i:s before 1970", "1969-12-31 23:59:59", "1969-12-31 23:59:59", "1969-12-31T23:59:59.000000Z"),
        ("sqlite", "Europe/Berlin", "read", "a wall time the spring gap skips", "2026-03-29 02:30:00", "2026-03-29 02:30:00", "2026-03-29T01:30:00.000000Z"),
        ("sqlite", "Europe/Berlin", "read", "a wall time the autumn fold repeats", "2026-10-25 02:30:00", "2026-10-25 02:30:00", "2026-10-25T01:30:00.000000Z"),
        ("sqlite", "America/New_York", "read", "a wall time the spring gap skips", "2026-03-08 02:30:00", "2026-03-08 02:30:00", "2026-03-08T07:30:00.000000Z"),
        ("sqlite", "America/New_York", "read", "a wall time the autumn fold repeats", "2026-11-01 01:30:00", "2026-11-01 01:30:00", "2026-11-01T05:30:00.000000Z"),
        ("sqlite", "Europe/Berlin", "read", "Y-m-d H:i:s with a fraction", "2026-01-02 03:04:05.5", "2026-01-02 03:04:05.5", "2026-01-02T02:04:05.500000Z"),
        ("sqlite", "Europe/Berlin", "read", "ISO 8601 with +00:00", "2026-01-02T03:04:05+00:00", "2026-01-02T03:04:05+00:00", "2026-01-02T03:04:05.000000Z"),
        ("sqlite", "Europe/Berlin", "read", "ISO 8601 with a fraction and +00:00", "2026-01-02T03:04:05.250000+00:00", "2026-01-02T03:04:05.250000+00:00", "2026-01-02T03:04:05.250000Z"),
        ("sqlite", "Europe/Berlin", "read", "Y-m-d", "2026-01-02", "2026-01-02", "2026-01-01T23:00:00.000000Z"),
        ("pgsql", "UTC", "read", "Y-m-d H:i:s before 1970", "1969-12-31 23:59:59", "1969-12-31 23:59:59", "1969-12-31T23:59:59.000000Z"),
        ("pgsql", "Europe/Berlin", "read", "a wall time the spring gap skips", "2026-03-29 02:30:00", "2026-03-29 02:30:00", "2026-03-29T01:30:00.000000Z"),
        ("pgsql", "Europe/Berlin", "read", "a wall time the autumn fold repeats", "2026-10-25 02:30:00", "2026-10-25 02:30:00", "2026-10-25T01:30:00.000000Z"),
        ("pgsql", "America/New_York", "read", "a wall time the spring gap skips", "2026-03-08 02:30:00", "2026-03-08 02:30:00", "2026-03-08T07:30:00.000000Z"),
        ("pgsql", "America/New_York", "read", "a wall time the autumn fold repeats", "2026-11-01 01:30:00", "2026-11-01 01:30:00", "2026-11-01T05:30:00.000000Z"),
        ("pgsql", "Europe/Berlin", "read", "Y-m-d H:i:s with a fraction", "2026-01-02 03:04:05.5", "2026-01-02 03:04:06", "2026-01-02T02:04:06.000000Z"),
        ("pgsql", "Europe/Berlin", "read", "ISO 8601 with +00:00", "2026-01-02T03:04:05+00:00", "2026-01-02 03:04:05", "2026-01-02T02:04:05.000000Z"),
        ("pgsql", "Europe/Berlin", "read", "ISO 8601 with a fraction and +00:00", "2026-01-02T03:04:05.250000+00:00", "2026-01-02 03:04:05", "2026-01-02T02:04:05.000000Z"),
        ("pgsql", "Europe/Berlin", "read", "Y-m-d", "2026-01-02", "2026-01-02 00:00:00", "2026-01-01T23:00:00.000000Z"),
    ];

    /// A time column holds what PHP writes (the app zone's wall clock, floored to the second, in the
    /// `Y-m-d H:i:s` the bind sends), and what a column holds reads back as PHP reads it (an offset kept,
    /// a wall clock in the app's zone: forward over a DST gap, PHP's offset in a fold).
    #[test]
    fn time_columns_hold_and_read_what_php_writes() {
        let mut checked = 0;
        for &(driver, zone, kind, name, input, stored, array) in TIME_WRITES {
            let tz = TimeZone::get(zone).unwrap();
            let case = format!("{driver} {zone} {kind}: {name}");
            match kind {
                "now" => {
                    let at = parse(input).unwrap();
                    assert_eq!(db_text_in(db_time(at), &tz), stored, "{case}");
                }
                // A Carbon in another zone than the app's: PHP writes its own wall clock. A time
                // the Rust runtime holds has no zone, and every one the generated code makes is
                // in the app's (now(), text read in it, a column's value), so `DbTime` writes the
                // app zone's wall clock: pinned here, PHP's differs.
                "zone" => {
                    let at = parse(input).unwrap();
                    let wall = tz.to_datetime(at).strftime("%Y-%m-%d %H:%M:%S").to_string();
                    assert_eq!(db_text_in(db_time(at), &tz), wall, "{case}");
                    assert_ne!(wall, stored, "{case}");
                }
                "text" => {
                    let at = crate::php::date_from_text_in(input.to_owned(), &tz).unwrap();
                    assert_eq!(db_text_in(db_time(at), &tz), stored, "{case}");
                }
                _ if driver == "sqlite" => assert_eq!(input, stored, "{case}"),
                _ => {}
            }
            let read = from_db_text_in(stored, &tz).unwrap();
            assert_eq!(crate::php::time_json(read.at()).as_str(), Some(array), "{case}");
            assert_eq!(serde_json::to_value(read).unwrap().as_str(), Some(array), "{case}");
            checked += 1;
        }
        assert_eq!(checked, 60);
    }

    /// php/tests/fixtures/time-writes.json's text written to a time column without a date cast
    /// (`c_plain`), which PHP binds as given (Laravel 13 and 12 on PHP 8.4 and 8.3 wrote the same
    /// rows): (driver, the app's zone, case, the text, whether PHP threw, the text the column holds
    /// after the write).
    const UNCAST_TEXT_WRITES: &[(&str, &str, &str, &str, bool, &str)] = &[
        ("sqlite", "UTC", "Y-m-d H:i:s text", "2026-01-02 03:04:05", false, "2026-01-02 03:04:05"),
        ("sqlite", "UTC", "Y-m-d H:i:s with a fraction text", "2026-01-02 03:04:05.5", false, "2026-01-02 03:04:05.5"),
        ("sqlite", "UTC", "ISO 8601 with a fraction and Z text", "2026-01-02T03:04:05.999999Z", false, "2026-01-02T03:04:05.999999Z"),
        ("sqlite", "UTC", "ISO 8601 with an offset text", "2026-01-02T03:04:05+05:00", false, "2026-01-02T03:04:05+05:00"),
        ("sqlite", "UTC", "ISO 8601 without a zone text", "2026-01-02T03:04:05", false, "2026-01-02T03:04:05"),
        ("sqlite", "UTC", "Y-m-d H:i text", "2026-01-02 03:04", false, "2026-01-02 03:04"),
        ("sqlite", "UTC", "Y-m-d text", "2026-01-02", false, "2026-01-02"),
        ("sqlite", "UTC", "empty text text", "", false, ""),
        ("sqlite", "UTC", "text that is no date text", "not a date", false, "not a date"),
        ("sqlite", "Europe/Berlin", "ISO 8601 with Z text", "2026-01-02T03:04:05.500000Z", false, "2026-01-02T03:04:05.500000Z"),
        ("sqlite", "UTC", "February 30 text", "2026-02-30 03:04:05", false, "2026-02-30 03:04:05"),
        ("sqlite", "Europe/Berlin", "Y-m-d H:i:s text", "2026-01-02 03:04:05", false, "2026-01-02 03:04:05"),
        ("sqlite", "Europe/Berlin", "a wall time the spring gap skips", "2026-03-29 02:30:00", false, "2026-03-29 02:30:00"),
        ("sqlite", "Europe/Berlin", "a wall time the autumn fold repeats", "2026-10-25 02:30:00", false, "2026-10-25 02:30:00"),
        ("sqlite", "America/New_York", "a wall time the spring gap skips", "2026-03-08 02:30:00", false, "2026-03-08 02:30:00"),
        ("sqlite", "America/New_York", "a wall time the autumn fold repeats", "2026-11-01 01:30:00", false, "2026-11-01 01:30:00"),
        ("pgsql", "UTC", "Y-m-d H:i:s text", "2026-01-02 03:04:05", false, "2026-01-02 03:04:05"),
        ("pgsql", "UTC", "Y-m-d H:i:s with a fraction text", "2026-01-02 03:04:05.5", false, "2026-01-02 03:04:06"),
        ("pgsql", "UTC", "ISO 8601 with a fraction and Z text", "2026-01-02T03:04:05.999999Z", false, "2026-01-02 03:04:06"),
        ("pgsql", "UTC", "ISO 8601 with an offset text", "2026-01-02T03:04:05+05:00", false, "2026-01-02 03:04:05"),
        ("pgsql", "UTC", "ISO 8601 without a zone text", "2026-01-02T03:04:05", false, "2026-01-02 03:04:05"),
        ("pgsql", "UTC", "Y-m-d H:i text", "2026-01-02 03:04", false, "2026-01-02 03:04:00"),
        ("pgsql", "UTC", "Y-m-d text", "2026-01-02", false, "2026-01-02 00:00:00"),
        ("pgsql", "UTC", "empty text text", "", true, ""),
        ("pgsql", "UTC", "text that is no date text", "not a date", true, ""),
        ("pgsql", "Europe/Berlin", "ISO 8601 with Z text", "2026-01-02T03:04:05.500000Z", false, "2026-01-02 03:04:06"),
        ("pgsql", "UTC", "February 30 text", "2026-02-30 03:04:05", true, ""),
        ("pgsql", "Europe/Berlin", "Y-m-d H:i:s text", "2026-01-02 03:04:05", false, "2026-01-02 03:04:05"),
        ("pgsql", "Europe/Berlin", "a wall time the spring gap skips", "2026-03-29 02:30:00", false, "2026-03-29 02:30:00"),
        ("pgsql", "Europe/Berlin", "a wall time the autumn fold repeats", "2026-10-25 02:30:00", false, "2026-10-25 02:30:00"),
        ("pgsql", "America/New_York", "a wall time the spring gap skips", "2026-03-08 02:30:00", false, "2026-03-08 02:30:00"),
        ("pgsql", "America/New_York", "a wall time the autumn fold repeats", "2026-11-01 01:30:00", false, "2026-11-01 01:30:00"),
    ];

    /// `crate::php::uncast_time_text` takes text only where `DbTime` writes it back byte for byte,
    /// as PHP stored it: exact `Y-m-d H:i:s` text naming a real second the app's zone has, a wall
    /// time an autumn fold repeats included; a wall time a DST gap skips (which PHP stores as
    /// given) and every other text answer 501.
    #[test]
    fn text_without_a_date_cast_is_written_as_php_stores_it() {
        let mut written = 0;
        for &(driver, zone, name, given, thrown, stored) in UNCAST_TEXT_WRITES {
            let tz = TimeZone::get(zone).unwrap();
            let case = format!("{driver} {zone}: {name}");
            match crate::php::uncast_time_text_in(given, &tz) {
                Ok(at) => {
                    assert!(!thrown, "{case}");
                    assert_eq!(stored, given, "{case}");
                    assert_eq!(db_text_in(db_time(at), &tz), stored, "{case}");
                    written += 1;
                }
                Err(why) if name.contains("gap") => {
                    assert_eq!(why, "a wall time in the app zone's DST gap", "{case}");
                }
                Err(_) => {}
            }
        }
        assert_eq!(written, 8);
    }

    /// A stored text this code can't read and a date past the years it holds are Cognate's 501:
    /// PHP reads some of them and throws at others, so the code can't say which.
    #[test]
    fn a_time_php_may_read_is_a_guard() {
        use crate::errors::guard_tests::assert_guard;
        let utc = TimeZone::UTC;
        for text in [
            "tomorrow",
            "2026-02-30 00:00:00",
            "10000-01-01 00:00:00",
            "2026-01-02 03:04:05 Europe/Berlin",
        ] {
            assert_guard(text, &from_db_text_in(text, &utc).unwrap_err());
        }
        let late = "9999-12-31 23:00:00";
        let new_york = TimeZone::get("America/New_York").unwrap();
        assert_guard(late, &from_db_text_in(late, &new_york).unwrap_err());
        let end = parse("9999-12-01T00:00:00+00:00").unwrap();
        assert_guard("a month past the year 9999", &add_months_in(end, 2, &utc).unwrap_err());
    }

    /// Carbon's arithmetic against PHP 8.4.28 with nesbot/carbon 3.13.2 (a sample of 390 and 120
    /// cases PHP printed: month ends, a leap day, DST gaps and folds in New York, Istanbul's
    /// last DST year): times in microseconds since the epoch, floats as their bits.
    #[test]
    fn carbon_arithmetic_matches_php() {
        const ADD: &[(&str, i64, &str, i64, i64)] = &[
            ("UTC", 1706696130123456, "months", 1, 1709374530123456),
            ("UTC", 1706696130123456, "months", -13, 1672481730123456),
            ("UTC", 1680220800000000, "months", -1, 1677801600000000),
            ("UTC", 1709251199999999, "months", 12, 1740873599999999),
            ("UTC", 1445743800500000, "months", 11, 1474774200500000),
            ("UTC", 1445743800500000, "days", -20, 1444015800500000),
            ("UTC", 1710037800000000, "days", 1, 1710124200000000),
            ("UTC", 1710037800000000, "months", -1, 1707532200000000),
            ("UTC", 1730597400250000, "days", 1, 1730683800250000),
            ("UTC", 1796464381654321, "months", -130, 1454665981654321),
            ("Europe/Istanbul", 1706685330123456, "months", 1, 1709363730123456),
            ("Europe/Istanbul", 1706685330123456, "months", -13, 1672470930123456),
            ("Europe/Istanbul", 1680210000000000, "months", -1, 1677790800000000),
            ("Europe/Istanbul", 1709240399999999, "months", 12, 1740862799999999),
            ("Europe/Istanbul", 1445733000500000, "months", 11, 1474763400500000),
            ("Europe/Istanbul", 1445733000500000, "days", -20, 1444005000500000),
            ("Europe/Istanbul", 1710027000000000, "days", 1, 1710113400000000),
            ("Europe/Istanbul", 1710027000000000, "months", -1, 1707521400000000),
            ("Europe/Istanbul", 1730586600250000, "days", 1, 1730673000250000),
            ("Europe/Istanbul", 1796453581654321, "months", -130, 1454658781654321),
            ("America/New_York", 1706714130123456, "months", 1, 1709392530123456),
            ("America/New_York", 1706714130123456, "months", -13, 1672499730123456),
            ("America/New_York", 1680235200000000, "months", -1, 1677819600000000),
            ("America/New_York", 1709269199999999, "months", 12, 1740891599999999),
            ("America/New_York", 1445758200500000, "months", 11, 1474788600500000),
            ("America/New_York", 1445758200500000, "days", -20, 1444030200500000),
            ("America/New_York", 1710055800000000, "days", 1, 1710142200000000),
            ("America/New_York", 1710055800000000, "months", -1, 1707553800000000),
            ("America/New_York", 1730611800250000, "days", 1, 1730701800250000),
            ("America/New_York", 1796482381654321, "months", -130, 1454683981654321),
        ];
        const DIFF: &[(&str, i64, i64, u64, u64)] = &[
            ("UTC", 1706696130123456, 1680220800000000, 0xc024070f3cd23909, 0xc07326d6c2eba741),
            ("UTC", 1680220800000000, 1706696130123456, 0x4024070f3cd23909, 0x407326d6c2eba741),
            ("UTC", 1706696130123456, 1712139337123456, 0x4000c632eb2a4b24, 0x404f8002a7a1f197),
            ("UTC", 1706696130123456, 1704017730123457, 0xbfeffffffffff2dd, 0xc03efffffffff346),
            ("UTC", 1445743800500000, 1706696130123456, 0x4058ccf7ec5335a6, 0x40a798902cf09bf8),
            ("UTC", 1710037800000000, 1715567407000000, 0x4000c632eb2a4b24, 0x4050000153d0f8cb),
            ("Europe/Istanbul", 1706685330123456, 1680210000000000, 0xc024070f3cd23909, 0xc07326d6c2eba741),
            ("Europe/Istanbul", 1680210000000000, 1706685330123456, 0x4024070f3cd23909, 0x407326d6c2eba741),
            ("Europe/Istanbul", 1706685330123456, 1712128537123456, 0x4000c632eb2a4b24, 0x404f8002a7a1f197),
            ("Europe/Istanbul", 1706685330123456, 1704006930123457, 0xbfeffffffffff2dd, 0xc03efffffffff346),
            ("Europe/Istanbul", 1445733000500000, 1706685330123456, 0x4058ccf7ec5335a6, 0x40a798902cf09bf8),
            ("Europe/Istanbul", 1710027000000000, 1715556607000000, 0x4000c632eb2a4b24, 0x4050000153d0f8cb),
            ("America/New_York", 1706714130123456, 1680235200000000, 0xc024070f3cd23909, 0xc07326d6c2eba741),
            ("America/New_York", 1680235200000000, 1706714130123456, 0x4024070f3cd23909, 0x407326d6c2eba741),
            ("America/New_York", 1706714130123456, 1712153737123456, 0x4000c632eb2a4b24, 0x404f8002a7a1f197),
            ("America/New_York", 1706714130123456, 1704035730123457, 0xbfeffffffffff2dd, 0xc03efffffffff346),
            ("America/New_York", 1445758200500000, 1706714130123456, 0x4058ccf7ec5335a6, 0x40a798902cf09bf8),
            ("America/New_York", 1710055800000000, 1715585407000000, 0x4000c632eb2a4b24, 0x4050000153d0f8cb),
        ];
        for &(zone, at, op, n, want) in ADD {
            let tz = TimeZone::get(zone).unwrap();
            let t = Timestamp::from_microsecond(at).unwrap();
            let got = if op == "months" {
                add_months_in(t, n, &tz)
            } else {
                add_days_in(t, n, &tz)
            };
            assert_eq!(micros(got.unwrap()), want, "{zone} {at} {op} {n}");
        }
        for &(zone, a, b, months, days) in DIFF {
            let tz = TimeZone::get(zone).unwrap();
            let x = Timestamp::from_microsecond(a).unwrap();
            let y = Timestamp::from_microsecond(b).unwrap();
            let m = diff_in_months_in(x, y, &tz).unwrap();
            let d = diff_in_days_in(x, y, &tz).unwrap();
            assert_eq!(m.to_bits(), months, "{zone} {a} {b}: {m}");
            assert_eq!(d.to_bits(), days, "{zone} {a} {b}: {d}");
        }
    }
}
