package apptests

// Counts of rows: crates/cognate-gen/tests/fixtures/parcel-counts.json is Laravel's own answers to the
// fixture's controller (parcel-counts.php writes it), over the rows of parcel-counts-rows.json.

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

func checkParcelCounts(t *testing.T, url string, driver db.Driver) {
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
	read("parcel-counts-rows.json", &rows)
	for _, sql := range rows {
		if _, err := db.Exec(ctx, sql); err != nil {
			t.Fatal(err)
		}
	}
	defer func() {
		for _, table := range []string{"parcels", "depots"} {
			if _, err := db.Exec(ctx, "drop table "+table); err != nil {
				t.Error(err)
			}
		}
	}()
	t.Setenv("DB_CONNECTION", "sqlite")
	t.Setenv("DATABASE_URL", url)

	var cases []struct {
		Path   string `json:"path"`
		Status int    `json:"status"`
		Body   string `json:"body"`
	}
	read("parcel-counts.json", &cases)
	if len(cases) != 11 {
		t.Fatalf("%d cases, want 11", len(cases))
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
		if res.Code != c.Status || res.Body.String() != c.Body {
			t.Errorf("%s: %d %s\nwant %d %s", c.Path, res.Code, res.Body, c.Status, c.Body)
		}
	}
}

func TestACountAnswersAsPHP(t *testing.T) {
	checkParcelCounts(t, "sqlite:"+filepath.Join(t.TempDir(), "parcels.sqlite"), sqlite.Driver)
}

func TestACountOnPostgreSQLAnswersAsPHP(t *testing.T) {
	url := postgresURL(t)
	checkParcelCounts(t, url, postgres.Driver)
}
