/// SQLite applies integer affinity but can still store a real, text or a blob.
/// A missing inner value records unsupported storage, distinct from a SQL
/// NULL in the outer Option. Loading the model never exposes that value.
/// The default is that missing value: an attribute a new model doesn't have yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SqliteTiny<T>(Option<T>);

pub fn sqlite_tiny<T>(value: T) -> SqliteTiny<T> {
    SqliteTiny(Some(value))
}

pub fn opt_sqlite_tiny<T>(value: Option<T>) -> Option<SqliteTiny<T>> {
    value.map(sqlite_tiny)
}

pub fn tiny_read<T>(value: SqliteTiny<T>) -> laravel::Result<T> {
    value.0.ok_or_else(|| not_translated(SQLITE_TINY_GAP))
}

pub fn opt_tiny_read<T>(value: Option<SqliteTiny<T>>) -> laravel::Result<Option<T>> {
    value.map(tiny_read).transpose()
}

impl<T: serde::Serialize> serde::Serialize for SqliteTiny<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.0 {
            Some(v) => v.serialize(serializer),
            None => Err(serde::ser::Error::custom(SQLITE_TINY_GAP)),
        }
    }
}

macro_rules! tiny_cell {
    ($ty:ty, $decode:expr) => {
        impl laravel::db::Decode for SqliteTiny<$ty> {
            const NULLABLE: bool = true;

            fn decode(row: &laravel::db::Row, index: usize) -> laravel::Result<Self> {
                Ok(Self(i64::decode(row, index).ok().map($decode)))
            }
        }

        impl laravel::db::Nullable for SqliteTiny<$ty> {
            fn null() -> laravel::db::Value<'static> {
                laravel::db::Value::BigInteger(None)
            }
        }

        impl From<SqliteTiny<$ty>> for laravel::db::Value<'_> {
            fn from(value: SqliteTiny<$ty>) -> Self {
                match value.0 {
                    Some(n) => n.into(),
                    // Value::json keeps a serialization error until binding.
                    // Never rewrite unsupported storage as NULL or zero.
                    None => laravel::db::Value::json(value),
                }
            }
        }

        impl From<&SqliteTiny<$ty>> for laravel::db::Value<'_> {
            fn from(value: &SqliteTiny<$ty>) -> Self {
                (*value).into()
            }
        }

        impl From<&&SqliteTiny<$ty>> for laravel::db::Value<'_> {
            fn from(value: &&SqliteTiny<$ty>) -> Self {
                (**value).into()
            }
        }
    };
}

tiny_cell!(i64, std::convert::identity);
tiny_cell!(bool, |n| n != 0);
