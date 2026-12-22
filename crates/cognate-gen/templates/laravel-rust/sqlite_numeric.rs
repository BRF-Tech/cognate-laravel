/// The storage class of a SQLite NUMERIC cell. Hydrating a model for its
/// key or another field must not parse a hidden value as a decimal. In
/// particular, SQLite may store text or an infinite REAL in this column.
/// PHP's decimal cast happens on access. The generator reports a gap when
/// a response would need the cast or the value of an uncast numeric field.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(untagged)]
pub enum SqliteNumeric {
    Integer(i64),
    Real(f64),
    Text(String),
}

impl laravel::db::Decode for SqliteNumeric {
    fn decode(row: &laravel::db::Row, index: usize) -> laravel::Result<Self> {
        // The SQLite f64 decoder also accepts INTEGER and can round it.
        if let Ok(n) = i64::decode(row, index) {
            return Ok(Self::Integer(n));
        }
        if let Ok(x) = f64::decode(row, index) {
            return Ok(Self::Real(x));
        }
        String::decode(row, index).map(Self::Text)
    }
}

impl laravel::db::Nullable for SqliteNumeric {
    fn null() -> laravel::db::Value<'static> {
        laravel::db::Value::Decimal(None)
    }
}

impl From<SqliteNumeric> for laravel::db::Value<'_> {
    fn from(value: SqliteNumeric) -> Self {
        match value {
            SqliteNumeric::Integer(n) => n.into(),
            SqliteNumeric::Real(x) => x.into(),
            SqliteNumeric::Text(text) => text.into(),
        }
    }
}

impl<'a> From<&'a SqliteNumeric> for laravel::db::Value<'a> {
    fn from(value: &'a SqliteNumeric) -> Self {
        match value {
            SqliteNumeric::Integer(n) => (*n).into(),
            SqliteNumeric::Real(x) => (*x).into(),
            SqliteNumeric::Text(text) => text.as_str().into(),
        }
    }
}

impl<'a> From<&&'a SqliteNumeric> for laravel::db::Value<'a> {
    fn from(value: &&'a SqliteNumeric) -> Self {
        (*value).into()
    }
}
