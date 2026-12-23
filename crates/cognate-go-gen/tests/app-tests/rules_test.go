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
var refusedRules = map[string]int{}
