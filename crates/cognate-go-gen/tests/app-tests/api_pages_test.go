package apptests

// A page of models: crates/cognate-gen/tests/fixtures/api-pages.json is Laravel's own answers to the
// fixture's controller (api-pages.php writes it), over the rows of api-resources-rows.json and 27 more
// books.

import (
	"encoding/json"
	"fmt"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
)

func TestAPageAnswersAsPHP(t *testing.T) {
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
	file := filepath.Join(t.TempDir(), "pages.sqlite")
	conn, err := db.Open(db.Config{URL: "sqlite:" + file, MaxConnections: 1}, sqlite.Driver)
	if err != nil {
		t.Fatal(err)
	}
	ctx := conn.Context(t.Context())
	var rows []string
	read("api-resources-rows.json", &rows)
	for id := 4; id <= 30; id++ {
		shelf := "NULL"
		if id%2 == 1 {
			shelf = "1"
		}
		rows = append(rows, fmt.Sprintf("INSERT INTO books (id, shelf_id, title, pages) VALUES (%d, %s, 'Book %d', 200)", id, shelf, id))
	}
	for _, sql := range rows {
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

	var cases []struct {
		Path   string `json:"path"`
		Status int    `json:"status"`
		Body   string `json:"body"`
	}
	read("api-pages.json", &cases)
	if len(cases) != 62 {
		t.Fatalf("%d cases, want 62", len(cases))
	}
	app := routesApp(t)
	for _, c := range cases {
		req := httptest.NewRequest("GET", c.Path, nil)
		req.Host = "localhost"
		req.Header.Set("Accept", "application/json")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		// A relation the model declares before the counted one: PHP shows the count first.
		if strings.HasPrefix(c.Path, "/api/pages/counted") {
			if res.Code != 501 {
				t.Errorf("%s: %d %s, want 501", c.Path, res.Code, res.Body)
			}
			continue
		}
		if res.Code != c.Status || res.Body.String() != c.Body {
			t.Errorf("%s: %d %s\nwant %d %s", c.Path, res.Code, res.Body, c.Status, c.Body)
		}
	}
}
