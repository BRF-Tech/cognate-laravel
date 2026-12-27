package apptests

// Models of another connection than the current one: crates/cognate-gen/tests/fixtures/
// named-connections.json holds Laravel's own answers to the fixture's `LogbookController`. The
// generated app has one database here: each action on the other answers 501, and nothing is written
// in it. `apart` and `keyed` read the current one.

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

func TestAModelOfAnotherConnectionIsRefused(t *testing.T) {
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
	var setup struct {
		Create string
		Reset  map[string][]string
		Rows   string
	}
	read("named-connections-rows.json", &setup)
	var cases []struct {
		Method, Path, Sent, Body string
		Status                   int
	}
	read("named-connections.json", &cases)
	if len(cases) != 77 {
		t.Fatalf("%d cases", len(cases))
	}
	file := filepath.Join(t.TempDir(), "named.sqlite")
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
	for _, sql := range append([]string{setup.Create}, setup.Reset["app"]...) {
		if _, err := db.Exec(ctx, sql); err != nil {
			t.Fatal(err)
		}
	}
	rows := func() string {
		t.Helper()
		all, err := db.SelectOne[string](ctx, setup.Rows)
		if err != nil {
			t.Fatal(err)
		}

		return all
	}
	t.Setenv("DATABASE_URL", "")
	t.Setenv("DB_CONNECTION", "sqlite")
	t.Setenv("DB_DATABASE", file)
	app := routesApp(t)
	before := rows()
	for _, c := range cases {
		req := httptest.NewRequest(c.Method, c.Path, strings.NewReader(c.Sent))
		req.Header.Set("Accept", "application/json")
		req.Header.Set("Content-Type", "application/json")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		right := res.Code == 501
		if strings.HasPrefix(c.Path, "/api/logbook/apart/") || strings.HasPrefix(c.Path, "/api/logbook/keyed/") {
			right = res.Code == c.Status && res.Body.String() == c.Body
		}
		if after := rows(); !right || after != before {
			t.Errorf("%s %s %s: %d %s, rows %s", c.Method, c.Path, c.Sent, res.Code, res.Body, after)
		}
	}
}
