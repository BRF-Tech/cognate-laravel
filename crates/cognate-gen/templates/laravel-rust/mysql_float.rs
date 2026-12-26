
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
    use super::{fits_char, fits_decimal, six_digits};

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
