package apptests

// API resources: crates/cognate-gen/tests/fixtures/api-resources.json is Laravel's own answers to the
// fixture's controller (api-resources.php writes it), over the rows of api-resources-rows.json.

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
)

var resourceTime = regexp.MustCompile(`"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{6}Z"`)

func TestAResourceAnswersAsPHP(t *testing.T) {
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
	file := filepath.Join(t.TempDir(), "shelves.sqlite")
	conn, err := db.Open(db.Config{URL: "sqlite:" + file, MaxConnections: 1}, sqlite.Driver)
	if err != nil {
		t.Fatal(err)
	}
	ctx := conn.Context(t.Context())
	var rows []string
	read("api-resources-rows.json", &rows)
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
		Method string  `json:"method"`
		Path   string  `json:"path"`
		Sent   *string `json:"sent"`
		Status int     `json:"status"`
		Body   string  `json:"body"`
		// A read the generator refuses, whatever PHP answers.
		Refused bool `json:"refused"`
	}
	read("api-resources.json", &cases)
	if len(cases) != 45 {
		t.Fatalf("%d cases, want 45", len(cases))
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
		body := resourceTime.ReplaceAllStringFunc(res.Body.String(), func(at string) string {
			if strings.HasPrefix(at, `"2026-01-02`) {
				return at
			}

			return `"now"`
		})
		if c.Refused {
			if res.Code != 501 {
				t.Errorf("%s %s: %d %s\nwant 501, PHP %d %s", c.Method, c.Path, res.Code, body, c.Status, c.Body)
			}

			continue
		}
		if res.Code != c.Status || body != c.Body {
			t.Errorf("%s %s: %d %s\nwant %d %s", c.Method, c.Path, res.Code, body, c.Status, c.Body)
		}
	}
}
