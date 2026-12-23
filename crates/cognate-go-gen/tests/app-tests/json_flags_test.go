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
	views := php.Views
	t.Cleanup(func() { php.Views = views })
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
