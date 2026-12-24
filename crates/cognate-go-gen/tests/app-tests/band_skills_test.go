package apptests

// Writes of a many-to-many relation: crates/cognate-gen/tests/fixtures/band-skills.json is Laravel's own
// answers to the fixture's controller and the rows it left after each request (band-skills.php writes
// it), over the rows of band-skills-rows.json.

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"testing"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
)

// bodyTime is a time in an answer's JSON.
var bodyTime = regexp.MustCompile(`"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{6}Z"`)

var rowTime = regexp.MustCompile(`\d{4}-\d\d-\d\d \d\d:\d\d:\d\d`)

func TestAManyToManyRelationIsWrittenAsPHP(t *testing.T) {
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
	// The app's own journal mode: it can't leave WAL while another connection uses it.
	file := filepath.Join(t.TempDir(), "bands.sqlite")
	conn, err := db.Open(db.Config{URL: "sqlite:" + file, MaxConnections: 1, Init: []string{"PRAGMA journal_mode = DELETE"}}, sqlite.Driver)
	if err != nil {
		t.Fatal(err)
	}
	ctx := conn.Context(t.Context())
	var rows []string
	read("band-skills-rows.json", &rows)
	for _, sql := range rows {
		if _, err := db.Exec(ctx, sql); err != nil {
			t.Fatal(err)
		}
	}
	t.Cleanup(func() { _ = conn.Close() })
	var reads []string
	read("band-skills-reads.json", &reads)
	t.Setenv("DATABASE_URL", "")
	t.Setenv("DB_CONNECTION", "sqlite")
	t.Setenv("DB_DATABASE", file)

	var cases []struct {
		Method string   `json:"method"`
		Path   string   `json:"path"`
		Sent   *string  `json:"sent"`
		Status int      `json:"status"`
		Body   string   `json:"body"`
		Rows   []string `json:"rows"`
	}
	read("band-skills.json", &cases)
	if len(cases) != 65 {
		t.Fatalf("%d cases, want 65", len(cases))
	}
	app := routesApp(t)
	for _, c := range cases {
		sent := ""
		if c.Sent != nil {
			sent = *c.Sent
		}
		req := httptest.NewRequest(c.Method, c.Path, strings.NewReader(sent))
		req.Header.Set("Accept", "application/json")
		if c.Sent != nil {
			req.Header.Set("Content-Type", "application/json")
		}
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		// This run's own times are `now`, as the recorder writes them.
		body := bodyTime.ReplaceAllStringFunc(res.Body.String(), func(at string) string {
			if strings.HasPrefix(at, `"2026-01-02T03:04:05.`) || strings.Contains(at, "T00:00:00.") {
				return at
			}

			return `"now"`
		})
		var rows []string
		for _, sql := range reads {
			found, err := db.SelectOne[string](ctx, sql)
			if err != nil {
				t.Fatal(err)
			}
			rows = append(rows, rowTime.ReplaceAllStringFunc(found, func(at string) string {
				if at == "2026-01-02 03:04:05" {
					return at
				}

				return "now"
			}))
		}
		// Reading a SQLite column under a `date` cast in the handler is a named 501.
		if strings.HasSuffix(c.Path, "/day") {
			if res.Code != 501 || !slices.Equal(rows, c.Rows) {
				t.Errorf("%s: %d %s %q, want 501 and %q", c.Path, res.Code, body, rows, c.Rows)
			}
			continue
		}
		if res.Code != c.Status || body != c.Body || !slices.Equal(rows, c.Rows) {
			t.Errorf("%s %s %s: %d %s %q\nwant %d %s %q", c.Method, c.Path, sent, res.Code, body, rows, c.Status, c.Body, c.Rows)
		}
	}
}
