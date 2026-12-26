
/// A number of a FLOAT column, or of a DECIMAL one with a float cast. PHP reads a FLOAT as the
/// double its six digits spell, and `(float)` of a DECIMAL's text.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
#[serde(transparent)]
pub struct MysqlFloat(f64);

impl laravel::db::Decode for MysqlFloat {
    fn decode(row: &laravel::db::Row, index: usize) -> laravel::Result<Self> {
        if let Ok(x) = f32::decode(row, index) {
            return Ok(Self(six_digits(x)));
        }
        let text = laravel::numeric::Decimal::decode(row, index)?.to_string();
        text.parse().map(Self).map_err(|_| {
            not_translated("a DECIMAL whose text isn't a number")
        })
    }
}

fn six_digits(x: f32) -> f64 {
    format!("{:.5e}", f64::from(x)).parse().unwrap_or(f64::from(x))
}

impl laravel::db::Nullable for MysqlFloat {
    fn null() -> laravel::db::Value<'static> {
        laravel::db::Value::Double(None)
    }
}

impl From<MysqlFloat> for laravel::db::Value<'_> {
    fn from(value: MysqlFloat) -> Self {
        value.0.into()
    }
}

impl From<&MysqlFloat> for laravel::db::Value<'_> {
    fn from(value: &MysqlFloat) -> Self {
        value.0.into()
    }
}

impl From<&&MysqlFloat> for laravel::db::Value<'_> {
    fn from(value: &&MysqlFloat) -> Self {
        value.0.into()
    }
}

// The model's reads and writes call the names they have on SQLite.
pub fn sqlite_tiny(value: f64) -> MysqlFloat {
    MysqlFloat(value)
}

pub fn opt_sqlite_tiny(value: Option<f64>) -> Option<MysqlFloat> {
    value.map(MysqlFloat)
}

pub fn tiny_read(value: MysqlFloat) -> laravel::Result<f64> {
    Ok(value.0)
}

pub fn opt_tiny_read(value: Option<MysqlFloat>) -> laravel::Result<Option<f64>> {
    Ok(value.map(|v| v.0))
}

/// A number bound to a column, as the double PHP's text of it spells.
pub trait FloatParam: Sized {
    fn param(self) -> laravel::Result<Self>;
}

impl FloatParam for f64 {
    fn param(self) -> laravel::Result<Self> {
        float_param(self)
    }
}

impl FloatParam for MysqlFloat {
    fn param(self) -> laravel::Result<Self> {
        float_param(self.0).map(Self)
    }
}

pub fn db_float_param<T: FloatParam>(value: T) -> laravel::Result<T> {
    value.param()
}

/// A number a DECIMAL column of this scale keeps as it is. PHP's model goes on showing another
/// one as it was given, while the row holds it rounded.
pub fn fits_decimal(value: f64, scale: i64) -> laravel::Result<f64> {
    let kept = format!("{value:.*}", usize::try_from(scale).unwrap_or(0));
    if value.is_finite()
        && kept.parse() == Ok(value)
        && float_param(value)? == value
        && !(value == 0.0 && value.is_sign_negative())
    {
        Ok(value)
    } else {
        Err(not_translated(
            "a number of more digits than its DECIMAL column: PHP shows it as given and MySQL rounds it",
        ))
    }
}

pub fn opt_fits_decimal(value: Option<f64>, scale: i64) -> laravel::Result<Option<f64>> {
    value.map(|v| fits_decimal(v, scale)).transpose()
}

const OTHER_NUMBER: &str = "a number its column doesn't give back as PHP's model holds it";

/// The text PHP binds for a number.
fn number_text(v: &Value) -> laravel::Result<String> {
    match v {
        Value::Number(n) => match n.as_i64() {
            Some(i) => Ok(i.to_string()),
            None => float_text(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => Ok(s.clone()),
        _ => Err(not_translated(OTHER_NUMBER)),
    }
}

/// The number `text` spells, with `scale` digits after its point, rounded half up as MySQL and the
/// `decimal` cast round it. `None` for text that is no number, a negative one that rounds to zero,
/// and one of more digits than a DECIMAL has.
fn decimal_text(text: &str, scale: usize) -> Option<String> {
    let (negative, body) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (mantissa, exponent) = match body.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i64>().ok().filter(|e| e.abs() <= 400)?),
        None => (body, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut digits: Vec<u8> = [whole, fraction].concat().into_bytes();
    if digits.is_empty() || digits.len() > 400 || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let zero = digits.iter().all(|d| *d == b'0');
    let extra = i64::try_from(fraction.len()).ok()? - exponent - i64::try_from(scale).ok()?;
    if extra <= 0 {
        digits.resize(digits.len() + usize::try_from(-extra).ok()?, b'0');
    } else {
        let extra = usize::try_from(extra).ok()?;
        if extra > digits.len() {
            digits = vec![b'0'];
        } else {
            let up = digits[digits.len() - extra] >= b'5';
            digits.truncate(digits.len() - extra);
            digits.insert(0, b'0');
            if up {
                for d in digits.iter_mut().rev() {
                    if *d == b'9' {
                        *d = b'0';
                    } else {
                        *d += 1;
                        break;
                    }
                }
            }
        }
    }
    if digits.len() <= scale {
        let mut padded = vec![b'0'; scale + 1 - digits.len()];
        padded.append(&mut digits);
        digits = padded;
    }
    let lead = digits.iter().take_while(|d| **d == b'0').count();
    digits.drain(..lead.min(digits.len() - scale - 1));
    if digits.len() > 65 + scale {
        return None;
    }
    let none = digits.iter().all(|d| *d == b'0');
    if negative && none && !zero {
        return None;
    }
    let mut out = String::from_utf8(digits).ok()?;
    if scale > 0 {
        out.insert(out.len() - scale, '.');
    }
    if negative && !none {
        out.insert(0, '-');
    }
    Some(out)
}

/// A number for a DECIMAL column, as the column holds it; one outside its range is the
/// database's error. `exact` takes only the text the row gives back.
pub fn opt_decimal_sent(v: Value, scale: i64, exact: bool) -> laravel::Result<Option<laravel::numeric::Decimal>> {
    if v.is_null() {
        return Ok(None);
    }
    let text = number_text(&v)?;
    decimal_text(&text, usize::try_from(scale).unwrap_or(0))
        .filter(|kept| !exact || v.as_str() == Some(kept))
        .and_then(|kept| kept.parse().ok())
        .map(Some)
        .ok_or_else(|| not_translated(OTHER_NUMBER))
}

pub fn decimal_sent(v: Value, scale: i64, exact: bool) -> laravel::Result<laravel::numeric::Decimal> {
    opt_decimal_sent(v, scale, exact)?.ok_or_else(|| not_translated(OTHER_NUMBER))
}

/// A number for a column PHP reads as a float: a DECIMAL of the scale `kind`, a DOUBLE (-1) or a
/// FLOAT (-2). PHP's model shows the number it was given, so only one the row gives back is
/// taken: PHP binds fourteen digits, a FLOAT gives six, a DECIMAL its scale.
pub fn opt_float_sent(v: Value, kind: i64, exact: bool) -> laravel::Result<Option<f64>> {
    if v.is_null() {
        return Ok(None);
    }
    let text = number_text(&v)?;
    let given = match &v {
        Value::Number(n) => n.as_f64(),
        _ => decimal_text(&text, 30).and_then(|_| text.parse().ok()),
    };
    let kept = |x: f64| match usize::try_from(kind) {
        Ok(scale) => {
            let held = decimal_text(&text, scale);
            (!exact || held.as_deref() == v.as_str() && held.is_some())
                && held.and_then(|t| t.parse().ok()) == Some(x)
        }
        Err(_) => (!exact || v.is_number()) && (kind == -1 || six_digits(x as f32) == x),
    };
    match given {
        Some(x) if x.is_finite() && !(x == 0.0 && x.is_sign_negative()) && float_param(x)? == x && kept(x) => {
            Ok(Some(x))
        }
        _ => Err(not_translated(OTHER_NUMBER)),
    }
}

pub fn float_sent(v: Value, kind: i64, exact: bool) -> laravel::Result<f64> {
    opt_float_sent(v, kind, exact)?.ok_or_else(|| not_translated(OTHER_NUMBER))
}

/// A float attribute, which may be null.
pub trait HeldFloat {
    fn held(self) -> Option<f64>;
}

impl HeldFloat for f64 {
    fn held(self) -> Option<f64> {
        Some(self)
    }
}

impl HeldFloat for MysqlFloat {
    fn held(self) -> Option<f64> {
        Some(self.0)
    }
}

impl<T: HeldFloat> HeldFloat for Option<T> {
    fn held(self) -> Option<f64> {
        self.and_then(T::held)
    }
}

/// Eloquent's change check of a `float` cast.
pub fn float_changed(value: impl HeldFloat, original: impl HeldFloat) -> bool {
    match (value.held(), original.held()) {
        (Some(a), Some(b)) => (a - b).abs() >= f64::EPSILON * 4.0,
        (a, b) => a.is_some() != b.is_some(),
    }
}

/// Eloquent's change check of a float without a cast.
pub fn float_text_changed(value: impl HeldFloat, original: impl HeldFloat) -> bool {
    value.held().map(float_to_string) != original.held().map(float_to_string)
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

/// Text a CHAR column gives back as it was written: MySQL drops the spaces it ends with, and
/// PHP's model keeps them until the row is read again.
pub fn fits_char(value: String) -> laravel::Result<String> {
    if value.ends_with(' ') {
        return Err(not_translated("text that ends with a space, written to a CHAR column"));
    }
    Ok(value)
}

pub fn opt_fits_char(value: Option<String>) -> laravel::Result<Option<String>> {
    value.map(fits_char).transpose()
}

#[cfg(test)]
mod mysql_float_tests {
    use super::{day_changed_in, decimal_text, fits_char, fits_decimal, opt_decimal_sent, opt_float_sent, sent_changed, six_digits};
    use serde_json::json;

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

    #[test]
    fn a_decimal_is_rounded_as_the_column_rounds_it() {
        for (text, want) in [
            ("1", Some("1.00")),
            ("+1.5", Some("1.50")),
            (".5", Some("0.50")),
            ("5.", Some("5.00")),
            ("01.5", Some("1.50")),
            ("1e2", Some("100.00")),
            ("12.345", Some("12.35")),
            ("12.344", Some("12.34")),
            ("0.005", Some("0.01")),
            ("9.995", Some("10.00")),
            ("-0", Some("0.00")),
            ("-1.5", Some("-1.50")),
            ("1.0E-7", Some("0.00")),
            ("-0.001", None),
            ("x", None),
            ("", None),
            ("1e999", None),
        ] {
            assert_eq!(decimal_text(text, 2).as_deref(), want, "{text}");
        }
        assert_eq!(decimal_text("12.5", 0).as_deref(), Some("13"));
    }

    #[test]
    fn a_number_is_taken_where_the_row_gives_it_back() {
        let decimal = |v, exact| opt_decimal_sent(v, 2, exact).map(|d| d.map(|d| d.to_string()));
        assert_eq!(decimal(json!(1.5), false).unwrap().as_deref(), Some("1.50"));
        assert_eq!(decimal(json!("1.50"), true).unwrap().as_deref(), Some("1.50"));
        assert_eq!(decimal(json!(null), true).unwrap(), None);
        assert!(decimal(json!(1.5), true).is_err());
        assert!(decimal(json!(true), false).is_err());
        for (v, kind) in [(json!(1), 2), (json!("12.3"), 2), (json!(0.1), -1), (json!("1e3"), -1), (json!(12.345), -2)] {
            assert!(opt_float_sent(v.clone(), kind, false).is_ok(), "{v}");
        }
        for (v, kind) in [
            (json!(12.345), 2),
            (json!(0.300_000_000_000_000_04), -1),
            (json!(-0.0), -1),
            (json!(1_234_567.891), -2),
            (json!("x"), -1),
        ] {
            assert_eq!(opt_float_sent(v.clone(), kind, false).unwrap_err().status().as_u16(), 501, "{v}");
        }
    }

    #[test]
    fn a_number_without_a_cast_is_compared_as_text() {
        assert!(sent_changed(&json!(1.5), &json!("1.50")));
        assert!(!sent_changed(&json!("1.50"), &json!("1.50")));
        assert!(!sent_changed(&json!("5"), &json!(5)));
        assert!(sent_changed(&json!(true), &json!(1)));
        assert!(!sent_changed(&json!(1), &json!(1.0)));
        assert!(!sent_changed(&json!(null), &json!(null)));
        assert!(sent_changed(&json!(null), &json!(0)));
    }

    #[test]
    fn a_char_column_keeps_text_without_a_space_at_its_end() {
        assert_eq!(fits_char(" a b".into()).unwrap(), " a b");
        assert_eq!(fits_char("a ".into()).unwrap_err().status().as_u16(), 501);
    }

    #[test]
    fn a_float_reads_as_its_six_digits() {
        for (x, want) in [
            (0.1_f32, 0.1),
            (16_777_216.0, 16_777_200.0),
            (1.234_567_9, 1.23457),
            (-3.402_823_5e38, -3.402_82e38),
            (0.0, 0.0),
        ] {
            assert_eq!(six_digits(x), want, "{x}");
        }
    }

    #[test]
    fn only_a_number_the_column_keeps_is_written_to_a_decimal() {
        for v in [0.0, 1.5, -12.34, 999_999.99, 0.1] {
            assert_eq!(fits_decimal(v, 2).unwrap(), v);
        }
        for v in [-0.0, 1.005, 12.345, 0.001, f64::NAN, f64::INFINITY, 1_234_567_890_123.45] {
            assert_eq!(fits_decimal(v, 2).unwrap_err().status().as_u16(), 501, "{v}");
        }
    }
}
