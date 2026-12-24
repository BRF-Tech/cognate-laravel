package apptests

// Views with anonymous components, slots, `route()` with parameters, `@error` and `old()`:
// crates/cognate-gen/tests/fixtures/ledger-pages.json is the pages Laravel answers for the fixture's
// LedgerController (ledger-pages.php writes it).

import (
	"encoding/json"
	"io/fs"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"testing/fstest"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"

	"app/php"
)

func TestPagesWithComponentsAnswerAsPHP(t *testing.T) {
	file := filepath.Join(t.TempDir(), "pages.sqlite")
	conn, err := db.Open(db.Config{URL: "sqlite:" + file, MaxConnections: 1}, sqlite.Driver)
	if err != nil {
		t.Fatal(err)
	}
	ctx := conn.Context(t.Context())
	for _, sql := range []string{
		"CREATE TABLE barges (id INTEGER PRIMARY KEY AUTOINCREMENT, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)",
		"CREATE TABLE anchors (id INTEGER PRIMARY KEY AUTOINCREMENT, barge_id INTEGER NOT NULL, name VARCHAR NOT NULL)",
		"CREATE TABLE ports (id INTEGER PRIMARY KEY AUTOINCREMENT, name VARCHAR NOT NULL)",
		"CREATE TABLE barge_port (barge_id INTEGER NOT NULL, port_id INTEGER NOT NULL)",
		"INSERT INTO ports (id, name) VALUES (1, 'Oslo'), (2, 'Bergen')",
		"INSERT INTO barge_port (barge_id, port_id) VALUES (7, 2), (7, 1)",
		"INSERT INTO barges (id, name, created_at) VALUES (7, 'seal''ed', '2024-03-02 21:05:09'), (8, 'bare', '2024-03-02 21:05:09')",
		"INSERT INTO anchors (id, barge_id, name) VALUES (1, 7, 'bow'), (2, 7, 'stern & \"spare\"'), (3, 7, 'kedge')",
		"CREATE TABLE crews (id INTEGER PRIMARY KEY AUTOINCREMENT, barge_id INTEGER NOT NULL, name VARCHAR NOT NULL, deleted_at DATETIME)",
		"CREATE TABLE badges (id INTEGER PRIMARY KEY AUTOINCREMENT, crew_id INTEGER, giver_id INTEGER NOT NULL)",
		"INSERT INTO crews (id, barge_id, name, deleted_at) WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 31) SELECT i, 7 + i % 2, 'hand ' || i, CASE WHEN i IN (3, 31) THEN '2024-03-02 21:05:09' END FROM n",
		"INSERT INTO badges (id, crew_id, giver_id) VALUES (1, 1, 1), (2, 3, 1), (3, NULL, 3)",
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
	t.Setenv("APP_NAME", "Ledgers & co")
	t.Setenv("APP_URL", "http://localhost")

	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/ledger-pages.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []struct {
		Method   string            `json:"method"`
		Path     string            `json:"path"`
		Form     string            `json:"form"`
		Public   map[string]string `json:"public"`
		Status   int               `json:"status"`
		Location *string           `json:"location"`
		Body     *string           `json:"body"`
	}
	if err := json.Unmarshal(text, &cases); err != nil {
		t.Fatal(err)
	}
	if len(cases) != 32 {
		t.Fatalf("%d cases, want 32", len(cases))
	}
	app := routesApp(t)
	cookies := map[string]string{}
	public := filepath.Join(os.Getenv("APP_BASE_PATH"), "public")
	for _, c := range cases {
		if err := os.RemoveAll(public); err != nil {
			t.Fatal(err)
		}
		for name, text := range c.Public {
			file := filepath.Join(public, filepath.FromSlash(name))
			if err := os.MkdirAll(filepath.Dir(file), 0o755); err != nil {
				t.Fatal(err)
			}
			if err := os.WriteFile(file, []byte(text), 0o644); err != nil {
				t.Fatal(err)
			}
		}
		req := httptest.NewRequest(c.Method, "http://localhost"+c.Path, strings.NewReader(c.Form))
		req.Header.Set("Accept", "text/html")
		req.Header.Set("Referer", "http://localhost/ledger-form")
		req.Header.Set("Sec-Fetch-Site", "same-origin")
		if c.Method == "POST" {
			req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		}
		var sent []string
		for name, value := range cookies {
			sent = append(sent, name+"="+value)
		}
		if len(sent) > 0 {
			req.Header.Set("Cookie", strings.Join(sent, "; "))
		}
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		for _, cookie := range res.Result().Cookies() {
			cookies[cookie.Name] = cookie.Value
		}
		var ours, php string // Laravel's own error page: its status only
		if c.Location != nil {
			ours, php = res.Header().Get("Location"), *c.Location
		} else if c.Body != nil {
			ours, php = res.Body.String(), *c.Body
		}
		t.Logf("answered %s %s: %d, %d bytes", c.Method, c.Path, res.Code, len(ours))
		if res.Code != c.Status || ours != php {
			t.Errorf("%s %s: %d\n%s\nPHP: %d\n%s", c.Method, c.Path, res.Code, ours, c.Status, php)
		}
	}
	// A related row PHP leaves out as deleted, on a key that can't be null: no answer.
	req := httptest.NewRequest("GET", "http://localhost/ledger-givers", nil)
	req.Header.Set("Accept", "text/html")
	res := httptest.NewRecorder()
	app.ServeHTTP(res, req)
	if res.Code != 501 {
		t.Errorf("ledger-givers: %d, want 501", res.Code)
	}
}

// The assets view as the generator writes it for Laravel before 13.8.0: that release's tags
// (ledger-assets-flat.json, `ledger-pages.php assets` with Laravel 12).
func TestAssetsOfAnOlderLaravelAnswerAsPHP(t *testing.T) {
	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/ledger-assets-flat.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []struct {
		Public map[string]string `json:"public"`
		Body   string            `json:"body"`
	}
	if err := json.Unmarshal(text, &cases); err != nil || len(cases) != 1 {
		t.Fatalf("%d cases, %v", len(cases), err)
	}
	t.Setenv("APP_URL", "http://localhost")
	app := routesApp(t)
	const name = "views/ledger/assets.tmpl"
	views := php.Views
	view, err := fs.ReadFile(views, name)
	if err != nil {
		t.Fatal(err)
	}
	flat := strings.ReplaceAll(string(view), "(vite ", "(viteFlat ")
	if flat == string(view) {
		t.Fatalf("no @vite in %s", view)
	}
	php.Views = fstest.MapFS{name: {Data: []byte(flat)}}
	t.Cleanup(func() { php.Views = views })
	build := filepath.Join(os.Getenv("APP_BASE_PATH"), "public", "build")
	if err := os.MkdirAll(build, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(build, "manifest.json"), []byte(cases[0].Public["build/manifest.json"]), 0o644); err != nil {
		t.Fatal(err)
	}
	res := httptest.NewRecorder()
	app.ServeHTTP(res, httptest.NewRequest("GET", "http://localhost/ledger-assets", nil))
	if res.Code != 200 || res.Body.String() != cases[0].Body {
		t.Errorf("%d\n%s\nPHP: 200\n%s", res.Code, res.Body.String(), cases[0].Body)
	}
}
