package apptests

// Counted loops, a foreach over an array, keyed collections, value objects, exceptions used as
// values, sprintf() and app($class): crates/cognate-gen/tests/fixtures/skein-values.json holds
// Laravel's own answers to the fixture's controller, and the rows each request leaves
// (skein-values.php writes them), over the rows of skein-values-rows.json.

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
)

func TestValuesAndLoopsAnswerAsPHP(t *testing.T) {
	read := func(name string, into any) {
		t.Helper()
		text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/" + name)
		if err != nil {
			t.Fatal(err)
		}
		if err := json.Unmarshal(text, into); err != nil {
			t.Fatal(err)
		}
	}
	file := filepath.Join(t.TempDir(), "skeins.sqlite")
	conn, err := db.Open(db.Config{
		URL: "sqlite:" + file, MaxConnections: 1,
		// The app's own journal mode: it can't leave WAL while another connection uses it.
		Init: []string{"PRAGMA journal_mode = DELETE"},
	}, sqlite.Driver)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = conn.Close() })
	ctx := conn.Context(t.Context())
	run := func(all []string) {
		t.Helper()
		for _, sql := range all {
			if _, err := db.Exec(ctx, sql); err != nil {
				t.Fatal(err)
			}
		}
	}
	var setup struct {
		Create, Reset []string
		Rows          string
	}
	read("skein-values-rows.json", &setup)
	rows := func() string {
		t.Helper()
		all, err := db.SelectOne[string](ctx, setup.Rows)
		if err != nil {
			t.Fatal(err)
		}

		return all
	}
	run(setup.Create)
	t.Setenv("DATABASE_URL", "")
	t.Setenv("DB_CONNECTION", "sqlite")
	t.Setenv("DB_DATABASE", file)
	app := routesApp(t)
	var cases []struct {
		Method, Path, Type, Sent, Body, Rows string
		Status                               int
	}
	read("skein-values.json", &cases)
	if len(cases) != 348 {
		t.Fatalf("%d cases", len(cases))
	}
	arithmetic := regexp.MustCompile(`/(reach|spread|load/5)$`)
	for _, c := range cases {
		run(setup.Reset)
		before := rows()
		req := httptest.NewRequest(c.Method, c.Path, strings.NewReader(c.Sent))
		req.Header.Set("Accept", "application/json")
		req.Header.Set("Content-Type", c.Type)
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		after := rows()
		right := res.Code == c.Status && res.Body.String() == c.Body && after == c.Rows
		// The container's own errors for a class the generated code doesn't know, and a sum PHP goes
		// on with as a float: the request answers 501 and writes nothing. So does a form with a `%` that
		// starts no byte, which Laravel Go refuses before a handler sees it.
		stops := strings.HasSuffix(c.Path, "/knot/book") || strings.HasSuffix(c.Path, "/knot/gone") ||
			// An array's text where PHP's warning is silenced.
			strings.HasSuffix(c.Path, "/hush") ||
			c.Method == "POST" && strings.Contains(c.Sent, "%zz") ||
			arithmetic.MatchString(c.Path) && strings.Contains(c.Body, "e+")
		if stops {
			right = res.Code == 501 && after == before
		}
		if !right {
			t.Errorf("%s %s %s: %d %s, rows %s\nPHP: %d %s, rows %s", c.Method, c.Path, c.Sent, res.Code, res.Body, after, c.Status, c.Body, c.Rows)
		}
	}
}
