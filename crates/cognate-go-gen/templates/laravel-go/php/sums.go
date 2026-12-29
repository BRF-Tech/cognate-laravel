package php

import (
	"slices"
	"strconv"
)

// SavedSum is `$m->column += $n` (minus: `-=`) right before `$m->save()`: what the column doesn't
// hold is PostgreSQL's error, PHP's QueryException. save() compares the column's integers first,
// and from PHP 8.5 a float past 64 bits has none: a warning.
func SavedSum[T ~int16 | ~int32 | ~int64](a, b T, minus bool) (T, error) {
	x, y := int64(a), int64(b)
	sum, fits := addInts(x, y)
	past := float64(x) + float64(y)
	if minus {
		sum, fits = subInts(x, y)
		past = float64(x) - float64(y)
	}
	if !fits {
		// As the column's integer it is the one it was: save() has nothing to write.
		if x < 0 && x == -x && past == float64(x) {
			return a, nil
		}
		if !slices.ContainsFunc(Versions, func(version int) bool { return version < 85 }) {
			return 0, Thrown("The float "+floatExport(past)+" is not representable as an int, cast occurred", "ErrorException", "Exception", "Throwable")
		}
		return 0, Thrown(`SQLSTATE[22P02]: Invalid text representation: 7 ERROR:  invalid input syntax for type bigint: "`+FloatString(past)+`"`, QueryException...)
	}
	if int64(T(sum)) != sum {
		column, wide := "integer", int64(1)<<20
		if int64(T(wide)) != wide {
			column = "smallint"
		}
		return 0, Thrown(`SQLSTATE[22003]: Numeric value out of range: 7 ERROR:  value "`+strconv.FormatInt(sum, 10)+`" is out of range for type `+column, QueryException...)
	}

	return T(sum), nil
}

// IntPassed is an integer operation whose result goes to an int parameter: past 64 bits it is a
// float, PHP's TypeError, whose words are refused.
func IntPassed(a, b int64, op, refused string) (int64, error) {
	var n int64
	var fits bool
	switch op {
	case "+":
		n, fits = addInts(a, b)
	case "-":
		n, fits = subInts(a, b)
	default:
		n, fits = mulInts(a, b)
	}
	if !fits {
		return 0, Thrown(refused, "TypeError", "Error", "Throwable")
	}

	return n, nil
}

func addInts(a, b int64) (int64, bool) {
	n := a + b

	return n, (n > a) == (b > 0)
}

func subInts(a, b int64) (int64, bool) {
	n := a - b

	return n, (n < a) == (b > 0)
}

func mulInts(a, b int64) (int64, bool) {
	if a == 0 || b == 0 {
		return 0, true
	}
	n := a * b

	return n, (n < 0) == ((a < 0) != (b < 0)) && n/b == a
}
