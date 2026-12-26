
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

const otherNumber = "a number its column doesn't give back as PHP's model holds it"

// numberText is the text PHP binds for a number.
func numberText(v any) (string, bool) {
	switch v := v.(type) {
	case int64, float64, json.Number, string:
		return Str(v), true
	}

	return "", false
}

// decimalText is the number text spells, with scale digits after its point, rounded half up as
// MySQL and the `decimal` cast round it. No text for one that is no number, a negative one that
// rounds to zero, and one of more digits than a DECIMAL has.
func decimalText(text string, scale int) (string, bool) {
	body, negative := strings.CutPrefix(text, "-")
	if !negative {
		body = strings.TrimPrefix(text, "+")
	}
	mantissa, exponent := body, 0
	if at := strings.IndexAny(body, "eE"); at >= 0 {
		e, err := strconv.Atoi(body[at+1:])
		if err != nil || e > 400 || e < -400 {
			return "", false
		}
		mantissa, exponent = body[:at], e
	}
	whole, fraction, _ := strings.Cut(mantissa, ".")
	digits := whole + fraction
	if digits == "" || len(digits) > 400 || strings.Trim(digits, "0123456789") != "" {
		return "", false
	}
	zero := strings.Trim(digits, "0") == ""
	if extra := len(fraction) - exponent - scale; extra <= 0 {
		digits += strings.Repeat("0", -extra)
	} else if extra > len(digits) {
		digits = "0"
	} else {
		up := digits[len(digits)-extra] >= '5'
		kept := []byte("0" + digits[:len(digits)-extra])
		for i := len(kept) - 1; up && i >= 0; i-- {
			if kept[i] == '9' {
				kept[i] = '0'
				continue
			}
			kept[i]++
			up = false
		}
		digits = string(kept)
	}
	digits = strings.TrimLeft(digits, "0")
	if len(digits) <= scale {
		digits = strings.Repeat("0", scale+1-len(digits)) + digits
	}
	none := strings.Trim(digits, "0") == ""
	if len(digits) > 65+scale || negative && none && !zero {
		return "", false
	}
	if scale > 0 {
		digits = digits[:len(digits)-scale] + "." + digits[len(digits)-scale:]
	}
	if negative && !none {
		digits = "-" + digits
	}

	return digits, true
}

// OptDecimalSent is a number for a DECIMAL column, as the column holds it; one outside its range
// is the database's error. exact takes only the text the row gives back.
func OptDecimalSent(v any, scale int64, exact bool) (*string, error) {
	if v == nil {
		return nil, nil
	}
	text, ok := numberText(v)
	kept, number := decimalText(text, int(scale))
	if !ok || !number || exact && v != any(kept) {
		return nil, NotTranslatedHere(otherNumber)
	}

	return &kept, nil
}

// DecimalSent is OptDecimalSent of a number that isn't null.
func DecimalSent(v any, scale int64, exact bool) (string, error) {
	kept, err := OptDecimalSent(v, scale, exact)
	if err != nil || kept == nil {
		return "", NotTranslatedHere(otherNumber)
	}

	return *kept, nil
}

// OptFloatSent is a number for a column PHP reads as a float: a DECIMAL of the scale kind, a
// DOUBLE (-1) or a FLOAT (-2). PHP's model shows the number it was given, so only one the row
// gives back is taken: PHP binds fourteen digits, a FLOAT gives six, a DECIMAL its scale.
func OptFloatSent(v any, kind int64, exact bool) (*float64, error) {
	if v == nil {
		return nil, nil
	}
	text, ok := numberText(v)
	spelled, isText := v.(string)
	if ok && isText {
		_, ok = decimalText(text, 30)
	}
	var f float64
	if ok {
		switch n := v.(type) {
		case int64:
			f = float64(n)
		case float64:
			f = n
		default:
			parsed, err := strconv.ParseFloat(strings.TrimSpace(Str(v)), 64)
			if n, number := v.(json.Number); number {
				parsed, err = n.Float64()
			}
			f, ok = parsed, err == nil
		}
	}
	bound, err := strconv.ParseFloat(FloatParam(f), 64)
	ok = ok && err == nil && bound == f && !math.IsInf(f, 0) && !(f == 0 && math.Signbit(f))
	switch {
	case kind >= 0:
		kept, number := decimalText(text, int(kind))
		held, err := strconv.ParseFloat(kept, 64)
		ok = ok && number && err == nil && held == f && (!exact || isText && spelled == kept)
	case exact && isText:
		ok = false
	case kind == -2:
		six, err := strconv.ParseFloat(strconv.FormatFloat(float64(float32(f)), 'e', 5, 64), 64)
		ok = ok && err == nil && six == f
	}
	if !ok {
		return nil, NotTranslatedHere(otherNumber)
	}

	return &f, nil
}

// FloatSent is OptFloatSent of a number that isn't null.
func FloatSent(v any, kind int64, exact bool) (float64, error) {
	f, err := OptFloatSent(v, kind, exact)
	if err != nil || f == nil {
		return 0, NotTranslatedHere(otherNumber)
	}

	return *f, nil
}

// FloatChanged is Eloquent's change check of a `float` cast.
func FloatChanged(v, original *float64) bool {
	if v == nil || original == nil {
		return v != original
	}

	return math.Abs(*v-*original) >= 4*2.220446049250313e-16
}

// FloatTextChanged is Eloquent's change check of a float without a cast.
func FloatTextChanged(v, original *float64) bool {
	if v == nil || original == nil {
		return v != original
	}

	return FloatString(*v) != FloatString(*original)
}

// DayChanged is Eloquent's change check of a `date` cast, on the text it was given: `Y-m-d H:i:s`
// of both, and the row's is the start of its day.
func DayChanged(text *string, original *time.Time) bool {
	if text == nil || original == nil {
		return text != nil || original != nil
	}
	at, err := DateFromText(*text)
	if err != nil {
		return true
	}
	at = at.In(Zone)
	y, m, d := original.In(Zone).Date()
	year, month, day := at.Date()

	return y != year || m != month || d != day || at.Hour() != 0 || at.Minute() != 0 || at.Second() != 0
}

// DayFromText is text written to a `date`-cast attribute. Eloquent stores its `Y-m-d H:i:s`, a
// DATE column keeps the day, and the cast reads that day's start in the app's zone.
func DayFromText(text string) (time.Time, error) {
	t, err := DateFromText(text)
	if err != nil {
		return t, err
	}
	t = t.In(Zone)
	y, m, d := t.Date()

	return time.Date(y, m, d, 0, 0, 0, 0, t.Location()), nil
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
