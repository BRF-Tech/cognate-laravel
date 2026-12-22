/// A SQLite DATE column may hold a day, a full datetime, or another storage class.
/// Load it without applying a cast. A hidden attribute or a lookup that reads
/// only the key must not fail because another column has an unexpected value.
#[derive(Clone, Debug, PartialEq)]
pub struct SqliteDate<const CAST: bool = true>(laravel::db::Value<'static>);

impl<const CAST: bool> laravel::db::Decode for SqliteDate<CAST> {
    fn decode(row: &laravel::db::Row, index: usize) -> laravel::Result<Self> {
        // Read text before bytes, and integers before floating-point numbers.
        if let Ok(text) = String::decode(row, index) {
            return Ok(Self(text.into()));
        }
        if let Ok(n) = i64::decode(row, index) {
            return Ok(Self(n.into()));
        }
        if let Ok(x) = f64::decode(row, index) {
            return Ok(Self(x.into()));
        }
        Vec::<u8>::decode(row, index).map(|bytes| Self(bytes.into()))
    }
}

impl<const CAST: bool> laravel::db::Nullable for SqliteDate<CAST> {
    fn null() -> laravel::db::Value<'static> {
        laravel::db::Value::Date(None)
    }
}

impl<const CAST: bool> From<SqliteDate<CAST>> for laravel::db::Value<'_> {
    fn from(value: SqliteDate<CAST>) -> Self {
        value.0
    }
}

impl<const CAST: bool> From<&SqliteDate<CAST>> for laravel::db::Value<'_> {
    fn from(value: &SqliteDate<CAST>) -> Self {
        value.0.clone()
    }
}

impl<const CAST: bool> From<&&SqliteDate<CAST>> for laravel::db::Value<'_> {
    fn from(value: &&SqliteDate<CAST>) -> Self {
        (*value).into()
    }
}

// The write helper still refuses text off PostgreSQL before converting a day.
impl From<laravel::time::civil::Date> for SqliteDate {
    fn from(day: laravel::time::civil::Date) -> Self {
        Self(day.into())
    }
}

impl<const CAST: bool> SqliteDate<CAST> {
    fn json_in(&self, tz: &laravel::time::tz::TimeZone) -> Option<serde_json::Value> {
        let laravel::db::Value::Text(Some(text)) = &self.0 else {
            return None;
        };
        let day = text.strip_suffix(" 00:00:00").unwrap_or(text);
        if !CAST
            || day.len() != 10
            || !day.bytes().enumerate().all(|(i, c)| match i {
                4 | 7 => c == b'-',
                _ => c.is_ascii_digit(),
            })
        {
            return None;
        }
        let at = clock::from_db_text_in(day, tz).ok()?.at();
        Some(time_json(at))
    }
}

impl<const CAST: bool> serde::Serialize for SqliteDate<CAST> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let value = self
            .json_in(clock::timezone())
            .ok_or_else(|| <S::Error as serde::ser::Error>::custom(SQLITE_DATE_GAP))?;
        serde::Serialize::serialize(&value, serializer)
    }
}
