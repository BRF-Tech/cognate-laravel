package apptests

// A form's text written to an integer column and to a column with an enum cast:
// crates/cognate-gen/tests/fixtures/parcel-forms-sqlite.json and parcel-forms-pgsql.json are
// Laravel's own answers to the fixture's controller on each database, and the row each one leaves
// (parcel-forms.php writes them), over the rows of parcel-forms-rows.json.

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"

	laravel "go.laravel.com"
	"go.laravel.com/config"
	"go.laravel.com/db"
	"go.laravel.com/db/postgres"
	"go.laravel.com/db/sqlite"
)

// unusualDepot is text or a number no rule says is an integer, which the generated app may refuse
// with a 501.
var unusualDepot = regexp.MustCompile(`depot_id(=|":"?)(%2B2|\+2|02|2\.0|2\.5|2e0|2abc|abc|true|\[\])`)

func checkParcelForms(t *testing.T, url string, driver db.Driver, database string) {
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
	if database == "sqlite" {
		// The app's own journal mode: it can't leave WAL while another connection uses it.
		opened.Init = []string{"PRAGMA journal_mode = DELETE"}
	}
	conn, err := db.Open(opened, driver)
	if err != nil {
		t.Fatalf("Cannot open the test database (%T)", err)
	}
	defer conn.Close()
	ctx := conn.Context(t.Context())
	run := func(all ...string) {
		t.Helper()
		for _, sql := range all {
			if _, err := db.Exec(ctx, sql); err != nil {
				t.Fatal(err)
			}
		}
	}
	var rows map[string]struct{ Create, Reset []string }
	read("parcel-forms-rows.json", &rows)
	run("drop table if exists parcels", "drop table if exists depots")
	run(rows[database].Create...)
	defer run("drop table parcels", "drop table depots")
	t.Setenv("DB_CONNECTION", "sqlite")
	t.Setenv("DATABASE_URL", url)

	type answer struct {
		Status int    `json:"status"`
		Body   string `json:"body"`
	}
	var cases []struct {
		answer
		Method string  `json:"method"`
		Path   string  `json:"path"`
		Type   *string `json:"type"`
		Sent   *string `json:"sent"`
		Row    string  `json:"row"`
		Then   answer  `json:"then"`
	}
	read("parcel-forms-"+database+".json", &cases)
	if len(cases) <= 90 {
		t.Fatalf("%d cases", len(cases))
	}
	app := routesAppWith(t, func(opt *laravel.Options) {
		configure := opt.Configure
		opt.Drivers = []db.Driver{driver}
		opt.Configure = func(cfg *config.Config, env *config.Env) {
			configure(cfg, env)
			if database != "sqlite" {
				// The generated app's own database is SQLite.
				cfg.Database.Init = nil
			}
		}
	})
	ask := func(req *http.Request) answer {
		req.Host = "localhost"
		req.Header.Set("Accept", "application/json")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		// This run's own times are `now`, as the recorder writes them.
		body := resourceTime.ReplaceAllStringFunc(res.Body.String(), func(at string) string {
			if strings.HasPrefix(at, `"2026-01-02`) {
				return at
			}

			return `"now"`
		})

		return answer{res.Code, body}
	}
	for _, c := range cases {
		run(rows[database].Reset...)
		sent := ""
		if c.Sent != nil {
			sent = *c.Sent
		}
		req := httptest.NewRequest(c.Method, c.Path, strings.NewReader(sent))
		if c.Type != nil {
			req.Header.Set("Content-Type", *c.Type)
		}
		got := ask(req)
		if got.Status == 501 && unusualDepot.MatchString(sent) {
			continue
		}
		if got != c.answer {
			t.Errorf("%s %s %s: %d %s\nwant %d %s", c.Method, c.Path, sent, got.Status, got.Body, c.Status, c.Body)

			continue
		}
		if row := ask(httptest.NewRequest("GET", c.Row, nil)); row != c.Then {
			t.Errorf("the row after %s %s %s: %d %s\nwant %d %s", c.Method, c.Path, sent, row.Status, row.Body, c.Then.Status, c.Then.Body)
		}
	}
}

func TestAFormsTextIsWrittenAsPHP(t *testing.T) {
	checkParcelForms(t, "sqlite:"+filepath.Join(t.TempDir(), "parcels.sqlite"), sqlite.Driver, "sqlite")
}

func TestAFormsTextIsWrittenToPostgreSQLAsPHP(t *testing.T) {
	url := postgresURL(t)
	checkParcelForms(t, url, postgres.Driver, "pgsql")
}
