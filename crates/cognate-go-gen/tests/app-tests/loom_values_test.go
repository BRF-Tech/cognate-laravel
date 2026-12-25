package apptests

// Language lines whose key the request gives, as text, as JSON and in a view:
// crates/cognate-gen/tests/fixtures/loom-values.json holds Laravel's own answers to the fixture's
// LoomController, and the rows each request leaves (loom-values.php writes them), over the rows of
// skein-values-rows.json. PHP converts no group of lines to text.

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
)

func TestLinesAndGroupsAnswerAsPHP(t *testing.T) {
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
		Path, Sent, Body, Rows string
		Raised                 []string
		Status                 int
	}
	read("loom-values.json", &cases)
	if len(cases) != 224 {
		t.Fatalf("%d cases", len(cases))
	}
	for _, c := range cases {
		run(setup.Reset)
		before := rows()
		req := httptest.NewRequest("POST", c.Path, strings.NewReader(c.Sent))
		req.Header.Set("Accept", "application/json")
		req.Header.Set("Content-Type", "application/json")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		after := rows()
		right := res.Code == c.Status && res.Body.String() == c.Body && after == c.Rows
		// A function's own TypeError for a group: the request answers 501 before the write.
		if strings.HasSuffix(c.Path, "/loud") && len(c.Raised) > 0 && c.Raised[0] == "TypeError" {
			right = res.Code == 501 && after == before
		}
		if !right {
			t.Errorf("%s %s: %d %s, rows %s\nPHP: %d %s, rows %s", c.Path, c.Sent, res.Code, res.Body, after, c.Status, c.Body, c.Rows)
		}
	}
}
