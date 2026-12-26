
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

// PHP binds a number with a fraction and text as text, and MySQL converts it to the column's
// type: 2.5 is stored as 3 and 1e3 as 1000. Take what spells a whole number a signed 64-bit
// integer holds; the column's own range is the server's to check.
func mysqlWholeNumber(v any) bool {
	switch x := v.(type) {
	case float64:
		return false
	case string:
		text := strings.Trim(x, " ")
		digits := text
		if digits != "" && (digits[0] == '+' || digits[0] == '-') {
			digits = digits[1:]
		}
		if digits == "" || strings.Trim(digits, "0123456789") != "" {
			return false
		}
		_, err := strconv.ParseInt(text, 10, 64)

		return err == nil
	}

	return true
}
