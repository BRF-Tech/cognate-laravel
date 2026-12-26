
// MySQL 8.4 does not support INSERT RETURNING. The model check requires an
// auto-increment or a text id and a single pool. Read by the text id given, or
// by the id from this exact statement, on the caller's transaction when there
// is one.
func mysqlInsert[T any](ctx context.Context, table string, values db.Values) (T, error) {
	if id, ok := values["id"].(string); ok {
		if err := db.Table(table).Insert(ctx, values); err != nil {
			var zero T
			return zero, err
		}

		return db.Table(table).Where("id", "=", id).First[T](ctx)
	}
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

// mysqlSixDigits rounds a FLOAT column's number as PHP reads it, to the double its six digits
// spell. A NULL's field is no value.
func mysqlSixDigits(v reflect.Value) {
	if v.Kind() != reflect.Float64 {
		return
	}
	x, err := strconv.ParseFloat(strconv.FormatFloat(float64(float32(v.Float())), 'e', 5, 64), 64)
	if err == nil {
		v.SetFloat(x)
	}
}

// FitsDecimal is a number a DECIMAL column of this scale keeps as it is. PHP's model goes on
// showing another one as it was given, while the row holds it rounded.
func FitsDecimal(f float64, scale int64) (float64, error) {
	kept, err := strconv.ParseFloat(strconv.FormatFloat(f, 'f', int(scale), 64), 64)
	bound, why := strconv.ParseFloat(FloatParam(f), 64)
	if err != nil || why != nil || kept != f || bound != f || math.IsInf(f, 0) || f == 0 && math.Signbit(f) {
		return 0, NotTranslatedHere("a number of more digits than its DECIMAL column: PHP shows it as given and MySQL rounds it")
	}

	return f, nil
}

// OptFitsDecimal is FitsDecimal of a number that may be null (null stays null).
func OptFitsDecimal(f *float64, scale int64) (*float64, error) {
	if f == nil {
		return nil, nil
	}
	v, err := FitsDecimal(*f, scale)

	return &v, err
}

// DayFromText is text written to a `date`-cast attribute. Eloquent stores its `Y-m-d H:i:s`, a
// DATE column keeps the day, and the cast reads that day's start in the app's zone: an hour later
// where the clocks skip midnight.
func DayFromText(text string) (time.Time, error) {
	t, err := DateFromText(text)
	if err != nil {
		return t, err
	}
	y, m, d := t.In(Zone).Date()

	return carbonResolve(carbonWall{y: int64(y), mo: int64(m), d: int64(d)}, false, false)
}

// OptDayFromText is DayFromText of text that may be null (null stays null).
func OptDayFromText(text *string) (*time.Time, error) {
	if text == nil {
		return nil, nil
	}
	t, err := DayFromText(*text)
	if err != nil {
		return nil, err
	}

	return &t, nil
}

// FitsChar is text a CHAR column gives back as it was written: MySQL drops the spaces it ends
// with, and PHP's model keeps them until the row is read again.
func FitsChar(text string) (string, error) {
	if strings.HasSuffix(text, " ") {
		return "", NotTranslatedHere("text that ends with a space, written to a CHAR column")
	}

	return text, nil
}

// OptFitsChar is FitsChar of text that may be null (null stays null).
func OptFitsChar(text *string) (*string, error) {
	if text == nil {
		return nil, nil
	}
	_, err := FitsChar(*text)

	return text, err
}
