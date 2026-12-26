
/// Some columns of a model, for a query that selects them alone.
pub trait Columns {
    type Row: laravel::db::FromRow;

    fn list(self) -> Vec<laravel::db::Expr>;
}

macro_rules! columns {
    ($($column:ident)+) => {
        impl<Model, $($column: laravel::db::Decode),+> Columns for ($(laravel::model::Column<Model, $column>,)+) {
            type Row = ($($column,)+);

            #[allow(non_snake_case)]
            fn list(self) -> Vec<laravel::db::Expr> {
                let ($($column,)+) = self;
                vec![$($column.expr()),+]
            }
        }
    };
}
columns!(A);
columns!(A B);
columns!(A B C);
columns!(A B C D);
columns!(A B C D E);
columns!(A B C D E F);
columns!(A B C D E F G);
columns!(A B C D E F G H);
columns!(A B C D E F G H I);
columns!(A B C D E F G H I J);
columns!(A B C D E F G H I J K);
columns!(A B C D E F G H I J K L);
columns!(A B C D E F G H I J K L M);
columns!(A B C D E F G H I J K L M N);
columns!(A B C D E F G H I J K L M N O);
columns!(A B C D E F G H I J K L M N O P);

/// `get([...])` of some columns: PHP selects them alone, and MySQL may read an index that holds
/// them, in its order.
pub async fn columns<C: Columns>(query: laravel::db::Builder, columns: C) -> laravel::Result<Vec<C::Row>> {
    query.select(columns.list()).get::<C::Row>().await
}

/// The text PHP makes of a scalar: for `find()` or `whereKey()` on a model whose key type is
/// `string` (`Builder::whereKey()`), and for a `string` parameter without `strict_types`. A false
/// is the empty text, null stays null. A list answers 501.
pub fn key_text(v: impl Into<Value>) -> laravel::Result<Value> {
    match v.into() {
        Value::Array(_) | Value::Object(_) => Err(not_translated("a list where one text is expected isn't translated")),
        Value::Bool(false) => Ok(Value::String(String::new())),
        other => Ok(bind_opt_text(other)?.map_or(Value::Null, Value::String)),
    }
}
