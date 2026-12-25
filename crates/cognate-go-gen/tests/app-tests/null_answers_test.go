package apptests

// A null where a response's body goes, and a column's cast where pluck() and toArray() read it:
// crates/cognate-gen/tests/fixtures/null-answers.json holds Laravel's own answers to the fixture's
// controller (null-answers.php writes them), over each set of rows of null-answers-rows.json.

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
)

func TestANullAndACastColumnAnswerAsPHP(t *testing.T) {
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
	file := filepath.Join(t.TempDir(), "lockets.sqlite")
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
		Create []string
		Sets   map[string][]string
	}
	read("null-answers-rows.json", &setup)
	run(setup.Create)
	t.Setenv("DATABASE_URL", "")
	t.Setenv("DB_CONNECTION", "sqlite")
	t.Setenv("DB_DATABASE", file)
	app := routesApp(t)
	var cases []struct {
		Rows, Path, Body string
		Type             *string
		Status           int
	}
	read("null-answers.json", &cases)
	if len(cases) != 120 {
		t.Fatalf("%d cases", len(cases))
	}
	rows, wrong := "", 0
	for _, c := range cases {
		if rows != c.Rows {
			rows = c.Rows
			run(setup.Sets[rows])
		}
		req := httptest.NewRequest(http.MethodGet, c.Path, http.NoBody)
		req.Header.Set("Accept", "application/json")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		want := ""
		if c.Type != nil {
			want = *c.Type
		}
		if got := res.Header().Get("Content-Type"); res.Code != c.Status || got != want || res.Body.String() != c.Body {
			wrong++
			t.Errorf("%s %s: %d %q %s\n  PHP: %d %q %s", c.Rows, c.Path, res.Code, got, res.Body, c.Status, want, c.Body)
		}
	}
	if wrong > 0 {
		t.Errorf("%d of %d answers", wrong, len(cases))
	}
}
