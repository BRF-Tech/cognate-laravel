package apptests

// TrimStrings and ConvertEmptyStringsToNull: crates/cognate-gen/tests/fixtures/input-trim.json is the
// characters Laravel's Str::trim() takes off and what the middleware leave of some inputs
// (input-trim.php writes it).

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"slices"
	"strings"
	"testing"

	"app/php"

	"go.laravel.com/web"
)

func inputOf(body string) string {
	hr := httptest.NewRequest("POST", "/", strings.NewReader(body))
	hr.Header.Set("Content-Type", "application/json")
	r := web.NewRequest(hr)
	r.SetLimits(web.Limits{Body: 2 << 20, Uploads: 16 << 20, Fields: 1000, Files: 20})

	return php.JSONEncode(php.Input(r), 0)
}

func TestInputIsTrimmedAsPHPDoes(t *testing.T) {
	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/input-trim.json")
	if err != nil {
		t.Fatal(err)
	}
	var in struct {
		Trims [][2]rune
		Cases []struct {
			Except        []string
			Input, Output json.RawMessage
		}
	}
	if err := json.Unmarshal(text, &in); err != nil {
		t.Fatal(err)
	}
	if len(in.Trims) == 0 || len(in.Cases) == 0 {
		t.Fatal("an empty table")
	}
	for c := rune(1); c <= 0x10FFFF; c++ {
		if c >= 0xD800 && c <= 0xDFFF {
			continue
		}
		trims := slices.ContainsFunc(in.Trims, func(of [2]rune) bool { return of[0] <= c && c <= of[1] })
		if got := php.StrTrim(string(c)+"a"+string(c)) == "a"; got != trims {
			t.Errorf("U+%04X: trimmed %v, PHP %v", c, got, trims)
		}
	}
	was := php.TrimExcept
	t.Cleanup(func() { php.TrimExcept = was })
	for _, c := range in.Cases {
		php.TrimExcept = append(slices.Clone(was), c.Except...)
		want, err := php.DecodeJSON(string(c.Output))
		if err != nil {
			t.Fatal(err)
		}
		if got := inputOf(string(c.Input)); got != php.JSONEncode(want, 0) {
			t.Errorf("%s but %q: %s, PHP has %s", c.Input, c.Except, got, php.JSONEncode(want, 0))
		}
	}
}
