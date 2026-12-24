package apptests

// Text compared with an integer column: crates/cognate-gen/tests/fixtures/text-keys-sqlite.json and
// text-keys-pgsql.json are Laravel's own answers to the fixture's controller on each database
// (text-keys.php writes them), over the rows of text-keys-rows.json.

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	laravel "go.laravel.com"
	"go.laravel.com/config"
	"go.laravel.com/db"
	"go.laravel.com/db/postgres"
	"go.laravel.com/db/sqlite"
)

func checkTextKeys(t *testing.T, url string, driver db.Driver, recorded string) {
	t.Helper()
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
	opened := db.Config{URL: url, MaxConnections: 1}
	if strings.HasPrefix(url, "sqlite:") {
		// The app's own journal mode: it can't leave WAL while another connection uses it.
		opened.Init = []string{"PRAGMA journal_mode = DELETE"}
	}
	conn, err := db.Open(opened, driver)
	if err != nil {
		t.Fatalf("Cannot open the test database (%T)", err)
	}
	defer conn.Close()
	ctx := conn.Context(t.Context())
	var rows []string
	read("text-keys-rows.json", &rows)
	for _, sql := range rows {
		if _, err := db.Exec(ctx, sql); err != nil {
			t.Fatal(err)
		}
	}
	defer func() {
		if _, err := db.Exec(ctx, "drop table books"); err != nil {
			t.Error(err)
		}
	}()
	t.Setenv("DB_CONNECTION", "sqlite")
	t.Setenv("DATABASE_URL", url)

	var cases []struct {
		Path   string `json:"path"`
		Status int    `json:"status"`
		Body   string `json:"body"`
	}
	read(recorded, &cases)
	if len(cases) <= 300 {
		t.Fatalf("%d cases", len(cases))
	}
	app := routesAppWith(t, func(opt *laravel.Options) {
		configure := opt.Configure
		opt.Drivers = []db.Driver{driver}
		opt.Configure = func(cfg *config.Config, env *config.Env) {
			configure(cfg, env)
			if !strings.HasPrefix(url, "sqlite:") {
				// The generated app's own database is SQLite.
				cfg.Database.Init = nil
			}
		}
	})
	for _, c := range cases {
		req := httptest.NewRequest("GET", c.Path, nil)
		req.Host = "localhost"
		req.Header.Set("Accept", "application/json")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		// Text only some versions of PostgreSQL read as an integer (0x1, 1_0).
		if recorded == "text-keys-pgsql.json" && res.Code == 501 && (strings.Contains(c.Path, "0x1") || strings.Contains(c.Path, "1_0")) {
			continue
		}
		if res.Code != c.Status || res.Body.String() != c.Body {
			t.Errorf("%s: %d %s\nwant %d %s", c.Path, res.Code, res.Body, c.Status, c.Body)
		}
	}
}

func TestTextOnAnIntegerColumnAnswersAsPHP(t *testing.T) {
	checkTextKeys(t, "sqlite:"+filepath.Join(t.TempDir(), "books.sqlite"), sqlite.Driver, "text-keys-sqlite.json")
}

func TestTextOnAnIntegerColumnOfPostgreSQLAnswersAsPHP(t *testing.T) {
	url := postgresURL(t)
	checkTextKeys(t, url, postgres.Driver, "text-keys-pgsql.json")
}
