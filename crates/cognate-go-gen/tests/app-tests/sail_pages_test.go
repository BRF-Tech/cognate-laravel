package apptests

// Views that call methods of their model, and views of the app's own namespace:
// crates/cognate-gen/tests/fixtures/sail-pages.json is the pages Laravel answers for the fixture's
// SailController (sail-pages.php writes it).

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"path"
	"path/filepath"
	"slices"
	"testing"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
)

func TestPagesThatCallModelMethodsAnswerAsPHP(t *testing.T) {
	read := func(name string, into any) {
		text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/" + name)
		if err != nil {
			t.Fatal(err)
		}
		if err := json.Unmarshal(text, into); err != nil {
			t.Fatal(err)
		}
	}
	var rows []string
	read("sail-pages-rows.json", &rows)
	file := filepath.Join(t.TempDir(), "sails.sqlite")
	conn, err := db.Open(db.Config{URL: "sqlite:" + file, MaxConnections: 1}, sqlite.Driver)
	if err != nil {
		t.Fatal(err)
	}
	for _, sql := range rows {
		if _, err := db.Exec(conn.Context(t.Context()), sql); err != nil {
			t.Fatal(err)
		}
	}
	if err := conn.Close(); err != nil {
		t.Fatal(err)
	}
	t.Setenv("DATABASE_URL", "")
	t.Setenv("DB_CONNECTION", "sqlite")
	t.Setenv("DB_DATABASE", file)
	t.Setenv("APP_URL", "http://localhost")

	var cases []struct {
		Path   string  `json:"path"`
		Status int     `json:"status"`
		Body   *string `json:"body"`
	}
	read("sail-pages.json", &cases)
	if len(cases) != 22 {
		t.Fatalf("%d cases, want 22", len(cases))
	}
	app := routesApp(t)
	get := func(path string) *httptest.ResponseRecorder {
		req := httptest.NewRequest("GET", "http://localhost"+path, nil)
		req.Header.Set("Accept", "text/html")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		return res
	}
	// What the generated app answers with 501, whatever PHP does: a date printed as it is, an array
	// printed as text, a value drawn at random, a model a method gives, and a model written as JSON
	// after a method loaded a relation of it.
	stops := []string{"moment", "listed", "drawn", "first", "whole"}
	for _, c := range cases {
		if slices.Contains(stops, path.Base(c.Path)) {
			continue
		}
		res := get(c.Path)
		var ours, php string
		if c.Body != nil {
			ours, php = res.Body.String(), *c.Body
		}
		t.Logf("answered %s: %d, %d bytes", c.Path, res.Code, len(ours))
		if res.Code != c.Status || ours != php {
			t.Errorf("%s: %d\n%s\nPHP: %d\n%s", c.Path, res.Code, ours, c.Status, php)
		}
	}
	for _, page := range stops {
		if res := get("/sails/7/" + page); res.Code != 501 {
			t.Errorf("%s: %d, want 501", page, res.Code)
		}
	}
}
