
// GetColumns is a query's get([...]) of some columns: PHP selects them alone, and MySQL may read an
// index that holds them, in its order. The model's other fields stay empty.
func GetColumns[T any](ctx context.Context, q *model.Builder[T], columns ...string) ([]T, error) {
	rows, err := q.Select(columns...).Get[T](ctx)
	if err != nil {
		return rows, err
	}
	for i := range rows {
		row := reflect.ValueOf(&rows[i]).Elem()
		for _, f := range db.Fields(row.Type()) {
			if !slices.Contains(columns, f.Column) {
				continue
			}
			if err := fromDB(row.FieldByIndex(f.Index), true); err != nil {
				return rows, err
			}
		}
	}

	return rows, nil
}
