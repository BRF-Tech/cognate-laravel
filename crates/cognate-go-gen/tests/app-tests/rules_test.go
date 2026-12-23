package apptests

// $request->validate(): crates/cognate-gen/tests/fixtures/rules.json, and nested.json for keys with
// dots and `*`, are Laravel 13's and 12's own answers to sets of rules and JSON bodies (rules.php
// writes them). The runtime runs every set as PHP
// wrote it and answers as PHP does, or with a 501 whose reason is listed below with its cells.

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"net/http"
	"net/http/httptest"
	"os"
	"slices"
	"strconv"
	"strings"
	"testing"
	"time"

	"app/php"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
	"go.laravel.com/web"
)

// pairs is a JSON object's members in their order, or a list's values by their index.
type pairs []struct {
	key   string
	value json.RawMessage
}

func (p *pairs) UnmarshalJSON(text []byte) error {
	in := json.NewDecoder(bytes.NewReader(text))
	open, err := in.Token()
	if err != nil {
		return err
	}
	if open == json.Delim('[') {
		var values []json.RawMessage
		if err := json.Unmarshal(text, &values); err != nil {
			return err
		}
		for i, value := range values {
			*p = append(*p, struct {
				key   string
				value json.RawMessage
			}{strconv.Itoa(i), value})
		}

		return nil
	}
	for in.More() {
		key, err := in.Token()
		if err != nil {
			return err
		}
		var value json.RawMessage
		if err := in.Decode(&value); err != nil {
			return err
		}
		*p = append(*p, struct {
			key   string
			value json.RawMessage
		}{key.(string), value})
	}

	return nil
}

type rulesTable struct {
	Versions []string
	// Recorded is when PHP answered: `y` is a zone to strtotime(), so `after:y` compares with the
	// time of day.
	Recorded time.Time
	Bodies   []string
	Answers  [][2]any
	Sets     []struct {
		Rules, Messages, Attributes pairs
		Cases                       [][]int
	}
}

func readRules(t *testing.T, name string) rulesTable {
	t.Helper()
	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/" + name)
	if err != nil {
		t.Fatal(err)
	}
	var table rulesTable
	if err := json.Unmarshal(text, &table); err != nil {
		t.Fatal(err)
	}

	return table
}

func texts(t *testing.T, of pairs) (out [][2]string) {
	t.Helper()
	for _, p := range of {
		var text string
		if err := json.Unmarshal(p.value, &text); err != nil {
			t.Fatal(err)
		}
		out = append(out, [2]string{p.key, text})
	}

	return out
}

// answerRules sends a body to a route that is
// `response()->json($request->validate(...))`. reason is what a 501 names.
func answerRules(ctx context.Context, set php.RuleSet, body string) (status int, text, reason string) {
	kernel := web.Kernel{
		Handler: func(r *web.Request) *web.Response {
			r.SetLimits(web.Limits{Body: 2 << 20, Uploads: 16 << 20, Fields: 1000, Files: 20})
			in, err := set.Validate(r)
			if err != nil {
				return web.Fail(err)
			}

			return php.JSONResponse(in.Array(), http.StatusOK)
		},
		Errors: web.Errors{
			Render: php.Render,
			Report: func(_ context.Context, err error) {
				if stopped, ok := errors.AsType[*php.Exception](err); ok && stopped.InstanceOf(php.NotTranslatedClass) {
					reason = stopped.Message
				}
			},
		},
	}
	hr := httptest.NewRequest("POST", "/rules", strings.NewReader(body))
	hr.Header.Set("Accept", "application/json")
	hr.Header.Set("Content-Type", "application/json")
	out := httptest.NewRecorder()
	kernel.ServeHTTP(out, hr.WithContext(ctx))

	return out.Code, out.Body.String(), reason
}

func TestValidateAnswersAsPHPOrNamesWhyNot(t *testing.T) {
	tables := []rulesTable{readRules(t, "rules.json"), readRules(t, "nested.json")}
	was := php.LaravelMajor
	t.Cleanup(func() { php.LaravelMajor = was })
	conn, err := db.Open(db.Config{URL: "sqlite::memory:", MaxConnections: 1}, sqlite.Driver)
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	ctx := php.WithNow(conn.Context(t.Context()), tables[0].Recorded)
	// rules.php's rows.
	for _, sql := range []string{
		"create table barges (id integer primary key autoincrement not null, name varchar not null)",
		"insert into barges values (1, 'rope'), (7, 'tin')",
	} {
		if _, err := db.Exec(ctx, sql); err != nil {
			t.Fatal(err)
		}
	}
	got := map[string]int{}
	cells, wrong, differ := 0, 0, 0
	for _, table := range tables {
		for _, s := range table.Sets {
			set := php.RuleSet{Messages: texts(t, s.Messages), Attributes: texts(t, s.Attributes)}
			for _, field := range s.Rules {
				var rules []string
				if err := json.Unmarshal(field.value, &rules); err != nil {
					t.Fatal(err)
				}
				set.Fields = append(set.Fields, php.RuleField{Key: field.key, Rules: rules})
			}
			for _, c := range s.Cases {
				body := table.Bodies[c[0]]
				wants := map[int]int{13: c[1], 12: c[len(c)-1]}
				for _, major := range []int{13, 12} {
					cells++
					php.LaravelMajor = major
					status, text, reason := answerRules(ctx, set, body)
					want := table.Answers[wants[major]]
					if status == http.StatusNotImplemented {
						got[reason]++
						continue
					}
					if float64(status) != want[0] || text != want[1] {
						if wrong++; wrong <= 60 {
							t.Errorf("%v of %s on Laravel %d:\n%d %s, PHP answers\n%v %s", set, body, major, status, text, want[0], want[1])
						}
					}
				}
				if len(c) > 2 {
					differ++
					php.LaravelMajor = 0
					if status, text, _ := answerRules(ctx, set, body); status != http.StatusNotImplemented {
						t.Errorf("%v of %s, where Laravel 12 and 13 differ: %d %s without a version, want a 501", set, body, status, text)
					}
				}
			}
		}
	}
	if differ == 0 {
		t.Error("no case where Laravel 12 and 13 differ")
	}
	if out := os.Getenv("RULES_REFUSED"); out != "" {
		var b strings.Builder
		for _, reason := range slices.Sorted(maps.Keys(got)) {
			fmt.Fprintf(&b, "\t%q: %d,\n", reason, got[reason])
		}
		if err := os.WriteFile(out, []byte(b.String()), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	stops := 0
	for reason, n := range got {
		stops += n
		if refusedRules[reason] != n {
			t.Errorf("%d cells answer 501 with %q, the list has %d", n, reason, refusedRules[reason])
		}
	}
	for reason, n := range refusedRules {
		if got[reason] == 0 {
			t.Errorf("no cell answers 501 with %q, the list has %d", reason, n)
		}
	}
	t.Logf("%d cells: %d as PHP, %d a listed 501, %d another answer", cells, cells-stops-wrong, stops, wrong)
	if cells != ruleCells {
		t.Errorf("%d cells, want %d", cells, ruleCells)
	}
}

// ruleCells is the tables' cases, once per Laravel version.
const ruleCells = 125428

// refusedRules are the 501s of the tables: the reason, and how many cells have it.
var refusedRules = map[string]int{
	"a case mapping of a character PHP 8.3 to 8.6 don't all map alike isn't translated": 2,
	"a date text that isn't Y-m-d, Y-m-d H:i[:s] or ISO 8601":                           1622,
	"a nested validation key: *":                                                        48,
	"a nested validation key: *.b":                                                      26,
	"a position placeholder in a validation message":                                    4,
	"a validation rule on a column the table doesn't have: exists:barges":               210,
	"a validation rule on a column the table doesn't have: unique:barges":               214,
	"a validation rule that isn't translated: accepted_if:y,1":                          144,
	"a validation rule that isn't translated: active_url":                               218,
	"a validation rule that isn't translated: after:08:00":                              8,
	"a validation rule that isn't translated: after_or_equal:08:00":                     4,
	"a validation rule that isn't translated: base64":                                   218,
	"a validation rule that isn't translated: before:08:00":                             14,
	"a validation rule that isn't translated: before_or_equal:08:00":                    10,
	"a validation rule that isn't translated: bogus":                                    220,
	"a validation rule that isn't translated: contains:a":                               218,
	"a validation rule that isn't translated: current_password":                         218,
	"a validation rule that isn't translated: date_equals:08:00":                        12,
	"a validation rule that isn't translated: decimal:a":                                140,
	"a validation rule that isn't translated: declined_if:y,1":                          144,
	"a validation rule that isn't translated: digits:02":                                140,
	"a validation rule that isn't translated: digits:a":                                 140,
	"a validation rule that isn't translated: digits_between:3":                         140,
	"a validation rule that isn't translated: dimensions:min_width=1":                   218,
	"a validation rule that isn't translated: doesnt_end_with:c":                        218,
	"a validation rule that isn't translated: email:filter":                             6,
	"a validation rule that isn't translated: email:strict":                             232,
	"a validation rule that isn't translated: encoding:UTF-8":                           218,
	"a validation rule that isn't translated: enum:x":                                   220,
	"a validation rule that isn't translated: exclude_if:y,1":                           144,
	"a validation rule that isn't translated: extensions:pdf":                           218,
	"a validation rule that isn't translated: in:":                                      90,
	"a validation rule that isn't translated: max":                                      218,
	"a validation rule that isn't translated: max:abc":                                  306,
	"a validation rule that isn't translated: max_digits:2":                             140,
	"a validation rule that isn't translated: min:":                                     306,
	"a validation rule that isn't translated: min_digits:2":                             140,
	"a validation rule that isn't translated: missing":                                  144,
	"a validation rule that isn't translated: not_in:01":                                4,
	"a validation rule that isn't translated: not_in:1,2":                               4,
	"a validation rule that isn't translated: not_in:1.0,a":                             4,
	"a validation rule that isn't translated: not_in:1e1":                               4,
	"a validation rule that isn't translated: not_regex:/ a b /x":                       58,
	"a validation rule that isn't translated: not_regex:/(?<=a)b/":                      58,
	"a validation rule that isn't translated: not_regex:/(?=a)a/":                       58,
	"a validation rule that isn't translated: not_regex:/(?i)a/":                        58,
	"a validation rule that isn't translated: not_regex:/(a)\\1/":                       58,
	"a validation rule that isn't translated: not_regex:/^(?=a)a|b/":                    58,
	"a validation rule that isn't translated: not_regex:/^[A-Z][a-z]*$/m":               58,
	"a validation rule that isn't translated: not_regex:/^[[:alpha:]]+$/":               58,
	"a validation rule that isn't translated: not_regex:/^[a-z]{1,1001}$/":              58,
	"a validation rule that isn't translated: not_regex:/^\\N+$/":                       58,
	"a validation rule that isn't translated: not_regex:/^\\R$/":                        58,
	"a validation rule that isn't translated: not_regex:/^\\h+$/":                       58,
	"a validation rule that isn't translated: not_regex:/^a++b/":                        58,
	"a validation rule that isn't translated: not_regex:/^a{,3}/":                       58,
	"a validation rule that isn't translated: not_regex:/^é$/i":                         58,
	"a validation rule that isn't translated: not_regex:/a":                             58,
	"a validation rule that isn't translated: not_regex:/a$b/":                          58,
	"a validation rule that isn't translated: not_regex:a":                              58,
	"a validation rule that isn't translated: present_if:y,1":                           144,
	"a validation rule that isn't translated: prohibited_if:y,1":                        92,
	"a validation rule that isn't translated: regex:/ a b /x":                           112,
	"a validation rule that isn't translated: regex:/(?<=a)b/":                          112,
	"a validation rule that isn't translated: regex:/(?=a)a/":                           112,
	"a validation rule that isn't translated: regex:/(?i)a/":                            112,
	"a validation rule that isn't translated: regex:/(a)\\1/":                           112,
	"a validation rule that isn't translated: regex:/^(?=a)a|b/":                        112,
	"a validation rule that isn't translated: regex:/^[A-Z][a-z]*$/m":                   112,
	"a validation rule that isn't translated: regex:/^[[:alpha:]]+$/":                   112,
	"a validation rule that isn't translated: regex:/^[a-z]{1,1001}$/":                  112,
	"a validation rule that isn't translated: regex:/^\\N+$/":                           112,
	"a validation rule that isn't translated: regex:/^\\R$/":                            112,
	"a validation rule that isn't translated: regex:/^\\h+$/":                           112,
	"a validation rule that isn't translated: regex:/^a++b/":                            112,
	"a validation rule that isn't translated: regex:/^a{,3}/":                           112,
	"a validation rule that isn't translated: regex:/^é$/i":                             112,
	"a validation rule that isn't translated: regex:/a":                                 112,
	"a validation rule that isn't translated: regex:/a$b/":                              112,
	"a validation rule that isn't translated: regex:a":                                  112,
	"a validation rule that isn't translated: required_unless:y,1":                      144,
	"a validation rule that isn't translated: required_with:items.*.qty":                24,
	"a validation rule that isn't translated: required_with_all:y,z":                    144,
	"a validation rule that isn't translated: required_without_all:y,z":                 144,
	"a validation rule that isn't translated: required|email":                           18,
	"a validation rule that isn't translated: starts_with:":                             218,
	"a validation rule that isn't translated: timezone:all":                             218,
	"a validation rule that isn't translated: uuid:4":                                   218,
	"an input key with a dot or a `*` under the validation key tags.*":                  84,
	"the rule after:2020-01-01 of a float value":                                        12,
	"the rule after:today of a float value":                                             12,
	"the rule after:tomorrow of a float value":                                          12,
	"the rule after:y of a float value":                                                 12,
	"the rule after_or_equal:2020-01-01 of a float value":                               12,
	"the rule after_or_equal:today of a float value":                                    12,
	"the rule after_or_equal:tomorrow of a float value":                                 12,
	"the rule after_or_equal:y of a float value":                                        12,
	"the rule alpha of a string value":                                                  4,
	"the rule alpha_num of a string value":                                              4,
	"the rule before:2020-01-01 of a float value":                                       12,
	"the rule before:today of a float value":                                            12,
	"the rule before:tomorrow of a float value":                                         12,
	"the rule before:y of a float value":                                                12,
	"the rule before_or_equal:2020-01-01 of a float value":                              12,
	"the rule before_or_equal:today of a float value":                                   12,
	"the rule before_or_equal:tomorrow of a float value":                                12,
	"the rule before_or_equal:y of a float value":                                       12,
	"the rule date_equals:2024-02-29 of a float value":                                  12,
	"the rule date_format:D of a float value":                                           4,
	"the rule date_format:D of a string value":                                          110,
	"the rule date_format:D of an int value":                                            8,
	"the rule date_format:U of a float value":                                           4,
	"the rule date_format:U of a string value":                                          110,
	"the rule date_format:U of an int value":                                            8,
	"the rule date_format:Y-m-d\\TH:i:sP of a string value":                             2,
	"the rule digits_between:1,2 of an array value":                                     100,
	"the rule digits_between:2,3 of an array value":                                     1,
	"the rule distinct of a bool value":                                                 2,
	"the rule distinct of a null value":                                                 2,
	"the rule distinct of a string value":                                               4,
	"the rule distinct of an array value":                                               4,
	"the rule email of a string value":                                                  92,
	"the rule email:rfc of a string value":                                              44,
	"the rule exists:barges of an array value":                                          6,
	"the rule exists:barges,id of an array value":                                       6,
	"the rule exists:barges,name of an array value":                                     2,
	"the rule not_regex:/^[\\pL\\s\\-]+$/u of a string value":                           8,
	"the rule not_regex:/^[\\p{L}\\p{N}\\s]+$/u of a string value":                      8,
	"the rule regex:/^[\\pL\\s\\-]+$/u of a string value":                               26,
	"the rule regex:/^[\\p{L}\\p{N}\\s]+$/u of a string value":                          26,
	"the rule regex:/^\\D+$/u of a string value":                                        4,
	"the rule regex:/^\\d+$/u of a string value":                                        4,
	"the rule regex:/^\\pL+$/ of a string value":                                        4,
	"the rule regex:/^\\p{Lu}/ of a string value":                                       4,
	"the rule regex:/^\\p{Lu}/u of a string value":                                      4,
	"the rule regex:/^\\p{L}+$/u of a string value":                                     4,
	"the rule unique:barges of an array value":                                          14,
	"the rule unique:barges,id of an array value":                                       100,
	"the rule unique:barges,name of an array value":                                     56,
	"the rule url of a string value":                                                    2,
	"the rule url:foo of a string value":                                                2,
	"the rule url:http,https of a string value":                                         2,
}
