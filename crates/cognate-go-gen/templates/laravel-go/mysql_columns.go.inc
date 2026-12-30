
// GetColumns is a query's get([...]) of some columns: PHP selects them alone, and MySQL may read an
// index that holds them, in its order. The model's other fields stay empty.
func GetColumns[T any](ctx context.Context, q *model.Builder[T], columns ...string) ([]T, error) {
	rows, err := q.Select(columns...).Get[T](ctx)
	if err != nil {
		return rows, err
	}
	reads := readsOf(ctx)
	table := reads.table(reflect.TypeFor[T]())
	for i := range rows {
		row := reflect.ValueOf(&rows[i]).Elem()
		for _, f := range db.Fields(row.Type()) {
			if !slices.Contains(columns, f.Column) {
				continue
			}
			value := row.FieldByIndex(f.Index)
			if row.Type().FieldByIndex(f.Index).Tag.Get("cognate") == "mysql_float" {
				mysqlSixDigits(reflect.Indirect(value))
			}
			if reads.jsonFirst(table, f.Column) {
				if err := storedJSON(value.Interface()); err != nil {
					return rows, err
				}
			}
			if err := fromDB(value, true, reads); err != nil {
				return rows, err
			}
		}
	}

	return rows, nil
}

// mysqlPluck reads a column's values as the model's field holds them: a FLOAT's six digits, a
// DECIMAL's text, a boolean cast's true.
func mysqlPluck[T any](ctx context.Context, q *model.Builder[T], column string) ([]any, error) {
	rows, err := GetColumns(ctx, q, column)
	if err != nil {
		return nil, err
	}
	values := make([]any, 0, len(rows))
	for _, f := range db.Fields(reflect.TypeFor[T]()) {
		if f.Column != column {
			continue
		}
		for i := range rows {
			values = append(values, plain(reflect.ValueOf(&rows[i]).Elem().FieldByIndex(f.Index).Interface()))
		}
	}

	return values, nil
}

// KeyText is the text PHP makes of a scalar: for find() or whereKey() on a model whose key type is
// string (Builder::whereKey()), and for a string parameter without strict_types. A false is the
// empty text, nil stays nil. A list answers 501.
func KeyText(v any) (any, error) {
	if text, ok := v.(*string); ok {
		if text == nil {
			return nil, nil
		}

		return *text, nil
	}
	switch x := v.(type) {
	case nil:
		return nil, nil
	case bool:
		if !x {
			return "", nil
		}

		return "1", nil
	case string, int, int64, float64:
		return Str(x), nil
	}

	return nil, NotTranslatedHere("a list where one text is expected isn't translated")
}
