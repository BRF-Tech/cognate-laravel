package apptests

// A missing row and an input the rules refuse, in one request: PHP binds the route's models before the
// action validates, so the row's 404 comes first. crates/cognate-gen/tests/fixtures/validate-order.json
// is Laravel's own answers to the fixture's controller (validate-order.php writes it). The refused
// inputs lack a field, so that no rule's reading of a value's type decides a case.

import (
	"context"
	"encoding/json"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
)

func TestAMissingRowAnswersBeforeTheInputIsValidated(t *testing.T) {
	file := filepath.Join(t.TempDir(), "order.sqlite")
	conn, err := db.Open(db.Config{URL: "sqlite:" + file, MaxConnections: 1}, sqlite.Driver)
	if err != nil {
		t.Fatal(err)
	}
	ctx := conn.Context(context.Background())
	for _, sql := range []string{
		"CREATE TABLE barges (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)",
		"CREATE TABLE chests (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)",
		"INSERT INTO barges (id, name) VALUES (1, 'rope'), (2, 'sealed')",
		"INSERT INTO chests (id, name) VALUES (1, 'tin')",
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

	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/validate-order.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []struct {
		Path   string `json:"path"`
		Sent   string `json:"sent"`
		Status int    `json:"status"`
		Body   string `json:"body"`
	}
	if err := json.Unmarshal(text, &cases); err != nil {
		t.Fatal(err)
	}
	if len(cases) != 32 {
		t.Fatalf("%d cases, want 32", len(cases))
	}
	app := routesApp(t)
	for _, c := range cases {
		req := httptest.NewRequest("PATCH", c.Path, strings.NewReader(c.Sent))
		req.Header.Set("Accept", "application/json")
		req.Header.Set("Content-Type", "application/json")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		// Not translated, and says so: an enum parameter, a form request, a body that isn't JSON.
		if strings.Contains(c.Path, "/rig/") || strings.HasSuffix(c.Path, "/load") || !json.Valid([]byte(c.Sent)) {
			if res.Code != 501 {
				t.Errorf("%s %s: %d, want 501", c.Path, c.Sent, res.Code)
			}
			continue
		}
		if res.Code != c.Status || res.Body.String() != c.Body {
			t.Errorf("%s %s: %d %s, want %d %s", c.Path, c.Sent, res.Code, res.Body, c.Status, c.Body)
		}
	}
}
