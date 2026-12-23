package apptests

// Rules that ask for a row (`exists`, `unique`, but for the row at hand), an enum's value and a list's
// items, from the request to the answer: crates/cognate-gen/tests/fixtures/row-routes.json is Laravel's
// own answers to the fixture's ChestController (row-routes.php writes it).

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

func TestARuleFindsItsRowsAsPHP(t *testing.T) {
	file := filepath.Join(t.TempDir(), "rows.sqlite")
	conn, err := db.Open(db.Config{URL: "sqlite:" + file, MaxConnections: 1}, sqlite.Driver)
	if err != nil {
		t.Fatal(err)
	}
	ctx := conn.Context(t.Context())
	for _, sql := range []string{
		"CREATE TABLE barges (id INTEGER PRIMARY KEY AUTOINCREMENT, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)",
		"CREATE TABLE chests (id INTEGER PRIMARY KEY AUTOINCREMENT, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)",
		"INSERT INTO barges (id, name) VALUES (1, 'rope'), (7, 'sealed')",
		"INSERT INTO chests (id, name) VALUES (1, 'tin'), (2, 'oak')",
	} {
		if _, err := db.Exec(ctx, sql); err != nil {
			t.Fatal(err)
		}
	}
	if err := conn.Close(); err != nil {
		t.Fatal(err)
	}
	t.Setenv("DATABASE_URL", "")
	t.Setenv("DB_CONNECTION", "sqlite")
	t.Setenv("DB_DATABASE", file)

	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/row-routes.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []struct {
		Method string `json:"method"`
		Path   string `json:"path"`
		Sent   string `json:"sent"`
		Status int    `json:"status"`
		Body   string `json:"body"`
	}
	if err := json.Unmarshal(text, &cases); err != nil {
		t.Fatal(err)
	}
	if len(cases) != 22 {
		t.Fatalf("%d cases, want 22", len(cases))
	}
	app := routesApp(t)
	for _, c := range cases {
		req := httptest.NewRequest(c.Method, c.Path, strings.NewReader(c.Sent))
		req.Header.Set("Accept", "application/json")
		req.Header.Set("Content-Type", "application/json")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		if res.Code != c.Status || res.Body.String() != c.Body {
			t.Errorf("%s %s %s:\n%d %s, PHP answers\n%d %s", c.Method, c.Path, c.Sent, res.Code, res.Body, c.Status, c.Body)
		}
	}
}
