package apptests

import (
	"encoding/json"
	"errors"
	"os"
	"testing"
	"testing/fstest"

	"app/php"
	"app/phprt"
)

type jsonFlags struct {
	Flags []int64
	Cases []struct {
		Value, JS, Blade, Script string
		Encoded                  []string
	}
}

// json_encode()'s flags, Js::from() and @json: crates/cognate-gen/tests/fixtures/json-flags.json is
// PHP's own answers (json-flags.php writes it).
func TestJSONFlagsWriteWhatPHPWrites(t *testing.T) {
	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/json-flags.json")
	if err != nil {
		t.Fatal(err)
	}
	var table jsonFlags
	if err := json.Unmarshal(text, &table); err != nil {
		t.Fatal(err)
	}
	if len(table.Flags) != 20 || len(table.Cases) != 19 {
		t.Fatalf("%d flags, %d cases", len(table.Flags), len(table.Cases))
	}
	views, major := php.Views, php.LaravelMajor
	t.Cleanup(func() { php.Views, php.LaravelMajor = views, major })
	php.LaravelMajor = 13
	php.Views = fstest.MapFS{"views/script.tmpl": {Data: []byte(
		`<script>let a = {{json (get $ "v")}}, b = {{js (get $ "v")}}, c = {{js (get $ "v")}};</script>`)}}
	for _, c := range table.Cases {
		value := php.JSONColumn(c.Value)
		service := phprt.JsonDecodeAssoc(c.Value)
		for i, f := range table.Flags {
			if got := php.JSONEncode(value, int(f)); got != c.Encoded[i] {
				t.Errorf("flags %d of %s:\n%s\nPHP: %s", f, c.Value, got, c.Encoded[i])
			}
			if got := phprt.JsonEncode(service, f|4_194_304); got != c.Encoded[i] {
				t.Errorf("a service's flags %d of %s:\n%v\nPHP: %s", f, c.Value, got, c.Encoded[i])
			}
		}
		if got := php.JSONEncode(value, php.JSONBlade); got != c.Blade {
			t.Errorf("@json of %s:\n%s\nPHP: %s", c.Value, got, c.Blade)
		}
		got, err := php.RenderView(nil, "script", php.Object{{Key: "v", Value: value}})
		if err != nil || got != c.Script {
			t.Errorf("a script with %s: %v\n%s\nPHP: %s", c.Value, err, got, c.Script)
		}
	}
}

// Laravel 12 escapes the text Js::from() writes (json-js-12.json); without the app's version only
// text that both write alike is answered.
func TestJsFromWritesWhatEachLaravelWrites(t *testing.T) {
	read := func(name string) (table jsonFlags) {
		t.Helper()
		text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/" + name)
		if err != nil {
			t.Fatal(err)
		}
		if err := json.Unmarshal(text, &table); err != nil {
			t.Fatal(err)
		}

		return table
	}
	older, newer := read("json-js-12.json").Cases, read("json-flags.json").Cases
	if len(older) != 19 || len(newer) != 19 {
		t.Fatalf("%d and %d cases", len(older), len(newer))
	}
	views, major := php.Views, php.LaravelMajor
	t.Cleanup(func() { php.Views, php.LaravelMajor = views, major })
	php.Views = fstest.MapFS{"views/script.tmpl": {Data: []byte(
		`<script>let a = {{json (get $ "v")}}, b = {{js (get $ "v")}}, c = {{js (get $ "v")}};</script>`)}}
	differ := 0
	for i, c := range older {
		data := php.Object{{Key: "v", Value: php.JSONColumn(c.Value)}}
		php.LaravelMajor = 12
		if got, err := php.RenderView(nil, "script", data); err != nil || got != c.Script {
			t.Errorf("a script with %s: %v\n%s\nLaravel 12: %s", c.Value, err, got, c.Script)
		}
		php.LaravelMajor = 0
		got, err := php.RenderView(nil, "script", data)
		if c.Script == newer[i].Script {
			if err != nil || got != c.Script {
				t.Errorf("a script with %s, no version: %v\n%s", c.Value, err, got)
			}

			continue
		}
		differ++
		if err == nil {
			t.Errorf("a script with %s, no version: %s, want a 501", c.Value, got)
		}
	}
	if differ != 3 {
		t.Errorf("%d cases differ, want 3", differ)
	}
}

// Flags the encoder doesn't follow (JSON_NUMERIC_CHECK, JSON_INVALID_UTF8_IGNORE,
// JSON_INVALID_UTF8_SUBSTITUTE), and partial output of text that isn't UTF-8: the app's 501, which
// no `catch` takes.
func TestOtherJSONFlagsAreNamed(t *testing.T) {
	for _, c := range []struct {
		value string
		flags int64
	}{{"1", 32}, {"1", 1_048_576}, {"1", 2_097_152}, {"1", 32 | 4_194_304}, {"\xff", 512}} {
		_, err := phprt.Catch(func() phprt.Value { return phprt.JsonEncode(c.value, c.flags) })
		var e *php.Exception
		if !errors.As(err, &e) || !e.InstanceOf(php.NotTranslatedClass) {
			t.Errorf("%q with %d: %v", c.value, c.flags, err)
		}
	}
}
