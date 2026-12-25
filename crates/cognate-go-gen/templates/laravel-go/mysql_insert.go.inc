
// MySQL 8.4 does not support INSERT RETURNING. The model check requires
// an auto-increment id and a single pool. Read by the id from this exact
// statement, on the caller's transaction when there is one.
func mysqlInsert[T any](ctx context.Context, table string, values db.Values) (T, error) {
	id, err := db.Table(table).InsertGetID(ctx, values)
	if err != nil {
		var zero T
		return zero, err
	}

	return db.Table(table).Where("id", "=", id).First[T](ctx)
}
