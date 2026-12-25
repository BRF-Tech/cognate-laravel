
// database/sql formats the conversion error before wrapping it in a Scan
// error. Do not match the same words in an application exception.
func mysqlIntegerOverflow(err error) bool {
	for ; err != nil; err = errors.Unwrap(err) {
		if !strings.HasPrefix(err.Error(), "sql: Scan error on column index ") {
			continue
		}
		cause := errors.Unwrap(err)
		if cause == nil {
			return false
		}
		message := cause.Error()

		return strings.HasPrefix(message, "converting driver.Value type ") &&
			strings.HasSuffix(message, " to a int64: value out of range")
	}

	return false
}
