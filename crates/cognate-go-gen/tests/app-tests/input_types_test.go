package apptests

// $request->input('key') where the code reads text, of a JSON body that has another value there.
// PHP keeps the value as it is: a string parameter raises a TypeError for a number and ===
// differs, so the app must not take it for its text.

import (
	"net/http/httptest"
	"strings"
	"testing"

	"app/models"
	"app/php"

	"go.laravel.com/web"
)

// find() of a list is a collection in PHP: not a model, and not none.
func TestAListIsNoKey(t *testing.T) {
	for _, value := range []any{[]any{int64(1)}, php.Object{{Key: "a", Value: int64(1)}}} {
		_, err := php.FindJSON[models.Book](t.Context(), value, 0)
		if err == nil || !strings.Contains(err.Error(), "find() of a list") {
			t.Errorf("%v: %v", value, err)
		}
	}
}

func TestOnlyTextIsReadAsText(t *testing.T) {
	request := func(kind, body string) *web.Request {
		hr := httptest.NewRequest("POST", "/", strings.NewReader(body))
		hr.Header.Set("Content-Type", kind)
		r := web.NewRequest(hr)
		r.SetLimits(web.Limits{Body: 2 << 20, Uploads: 16 << 20, Fields: 1000, Files: 20})

		return r
	}
	sent := func(value string) *web.Request {
		return request("application/json", `{"word":`+value+`}`)
	}
	// InputText raises the 501.
	read := func(r *web.Request, key string) (text *string, stopped bool) {
		defer func() { stopped = recover() != nil }()

		return php.InputText(r, key), false
	}
	for _, value := range []string{
		"1", "-1", "0", "1.0", "1e19", "9223372036854775807", "9223372036854775808", "true", "false", "[1]", `{"a":1}`,
	} {
		if _, stopped := read(sent(value), "word"); !stopped {
			t.Errorf("%s is read as text", value)
		}
		if _, err := php.InputTextOr(php.InputOpt(sent(value), "word"), "none"); err == nil {
			t.Errorf("%s with a default is read as text", value)
		}
	}
	shown := func(text *string) string {
		if text == nil {
			return "null"
		}

		return *text
	}
	for value, want := range map[string]string{`"7"`: "7", `" a "`: "a", `""`: "null", "null": "null"} {
		text, stopped := read(sent(value), "word")
		if stopped || shown(text) != want {
			t.Errorf("%s: %s, stopped: %t", value, shown(text), stopped)
		}
		text, err := php.InputTextOr(php.InputOpt(sent(value), "word"), "none")
		if err != nil || shown(text) != want {
			t.Errorf("%s with a default: %s, %v", value, shown(text), err)
		}
	}
	if text, stopped := read(sent("1"), "other"); stopped || text != nil {
		t.Errorf("a key that isn't sent: %s, stopped: %t", shown(text), stopped)
	}
	// A form has only text.
	if text, stopped := read(request("application/x-www-form-urlencoded", "word=7"), "word"); stopped || shown(text) != "7" {
		t.Errorf("a form: %s, stopped: %t", shown(text), stopped)
	}
	// Without the rule string a validated number stays one.
	rules := php.RuleSet{Fields: []php.RuleField{{Key: "word", Rules: []string{"nullable", "max:9"}}}}
	for value, stops := range map[string]bool{"7": true, "true": true, `"7"`: false} {
		valid, err := rules.Validate(sent(value))
		if err != nil {
			t.Fatal(err)
		}
		stopped := func() (stopped bool) {
			defer func() { stopped = recover() != nil }()
			php.InputExactPtr[string](valid, "word", false)

			return false
		}()
		if stopped != stops {
			t.Errorf("%s validated, stopped: %t", value, stopped)
		}
	}
	// $request->boolean('key') takes a number and true.
	for _, value := range []string{"1", "true"} {
		if text := php.InputScalar(sent(value), "word"); shown(text) != "1" {
			t.Errorf("%s: %s", value, shown(text))
		}
	}
}
