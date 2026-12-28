package php

import (
	"errors"
	"math"
	"strings"
	"testing"
)

func TestSavedSum(t *testing.T) {
	was := Versions
	defer func() { Versions = was }()
	Versions = []int{84}
	refused := func(name, part string, err error) {
		t.Helper()
		if thrown, ok := errors.AsType[*Exception](err); !ok || !strings.Contains(thrown.Message, part) {
			t.Errorf("%s = %v, want %s", name, err, part)
		}
	}
	if n, err := SavedSum(int64(40), 2, false); n != 42 || err != nil {
		t.Errorf("40 + 2 = %d, %v", n, err)
	}
	if n, err := SavedSum(int64(math.MinInt64), 1, true); n != math.MinInt64 || err != nil {
		t.Errorf("the least - 1 = %d, %v", n, err)
	}
	_, err := SavedSum(int64(math.MaxInt64), 1, false)
	refused("bigint", `type bigint: "9.2233720368548E+18"`, err)
	_, err = SavedSum(int32(math.MaxInt32), 1, false)
	refused("integer", `"2147483648" is out of range for type integer`, err)
	_, err = SavedSum(int16(math.MinInt16), 1, true)
	refused("smallint", `"-32769" is out of range for type smallint`, err)
	Versions = []int{85}
	_, err = SavedSum(int64(math.MaxInt64), 1, false)
	refused("from PHP 8.5", "is not representable as an int", err)
}

func TestIntPassed(t *testing.T) {
	for _, c := range []struct {
		a, b int64
		op   string
		want int64
		fits bool
	}{
		{math.MaxInt64, 0, "+", math.MaxInt64, true},
		{math.MaxInt64, 1, "+", 0, false},
		{math.MinInt64, -1, "+", 0, false},
		{-1, math.MaxInt64, "-", math.MinInt64, true},
		{0, math.MinInt64, "-", 0, false},
		{-1, math.MinInt64, "-", math.MaxInt64, true},
		{math.MinInt64, -1, "*", 0, false},
		{-1, math.MinInt64, "*", 0, false},
		{math.MinInt64, 1, "*", math.MinInt64, true},
		{1 << 32, 1 << 31, "*", 0, false},
	} {
		n, err := IntPassed(c.a, c.b, c.op, "refused")
		if (err == nil) != c.fits || n != c.want {
			t.Errorf("%d %s %d = %d, %v", c.a, c.op, c.b, n, err)
		}
	}
}
