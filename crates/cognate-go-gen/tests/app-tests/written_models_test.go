package apptests

// The JSON of a model a create() or an update() wrote, which leaves out a column or a relation
// (`$hidden`, `$visible`): crates/cognate-gen/tests/fixtures/written-models.json holds Laravel's own
// answers to the fixture's controller, and the rows each request leaves (written-models.php writes
// them), over the rows of written-models-rows.json.

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
)

// writtenCase is a request, PHP's answer to it and the rows PHP leaves.
type writtenCase struct {
	Method, Path, Type, Sent, Body, Rows string
	Status                               int
}

// writtenCases sends the cases of <stem>.json to the generated app, each over the rows of
// <stem>-rows.json, and reports each one whose answer isn't right.
func writtenCases(t *testing.T, stem string, count int, right func(c writtenCase, status int, body, before, after string) bool) {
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
	file := filepath.Join(t.TempDir(), "written.sqlite")
	conn, err := db.Open(db.Config{
		URL: "sqlite:" + file, MaxConnections: 1,
		// The app's own journal mode: it can't leave WAL while another connection uses it.
		Init: []string{"PRAGMA journal_mode = DELETE"},
	}, sqlite.Driver)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = conn.Close() })
	ctx := conn.Context(t.Context())
	run := func(all []string) {
		t.Helper()
		for _, sql := range all {
			if _, err := db.Exec(ctx, sql); err != nil {
				t.Fatal(err)
			}
		}
	}
	var setup struct {
		Create, Reset []string
		Rows          string
	}
	read(stem+"-rows.json", &setup)
	rows := func() string {
		t.Helper()
		all, err := db.SelectOne[string](ctx, setup.Rows)
		if err != nil {
			t.Fatal(err)
		}

		return all
	}
	run(setup.Create)
	t.Setenv("DATABASE_URL", "")
	t.Setenv("DB_CONNECTION", "sqlite")
	t.Setenv("DB_DATABASE", file)
	app := routesApp(t)
	var cases []writtenCase
	read(stem+".json", &cases)
	if len(cases) != count {
		t.Fatalf("%d cases", len(cases))
	}
	for _, c := range cases {
		run(setup.Reset)
		before := rows()
		req := httptest.NewRequest(c.Method, c.Path, strings.NewReader(c.Sent))
		req.Header.Set("Accept", "application/json")
		req.Header.Set("Content-Type", c.Type)
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		after := rows()
		if !right(c, res.Code, res.Body.String(), before, after) {
			t.Errorf("%s %s %s: %d %s, rows %s\nPHP: %d %s, rows %s", c.Method, c.Path, c.Sent, res.Code, res.Body, after, c.Status, c.Body, c.Rows)
		}
	}
}

func TestAWrittenModelLeavesOutWhatPHPsJSONDoes(t *testing.T) {
	writtenCases(t, "written-models", 170, func(c writtenCase, status int, body, before, after string) bool {
		right := status == c.Status && body == c.Body && after == c.Rows
		// A relation the model hides is loaded on it: the generated app would show it, so the
		// handler answers 501 and writes nothing. What the rules refuse may be PHP's answer.
		hides := strings.HasSuffix(c.Path, "/carry") || strings.HasSuffix(c.Path, "/strap")
		// The integer sent as text: a created or updated model's JSON has it as sent, and a
		// resource that leaves it out shows nothing of it. A model with a loaded relation, and
		// text the column would change (`+1`), answer 501 before the write.
		text := strings.Contains(c.Sent, "&depot_id=") ||
			strings.Contains(c.Sent, `"depot_id":"`) && !strings.Contains(c.Sent, `"depot_id":""`)
		told := slices.Contains([]string{
			"/api/satchels", "/api/satchels/open", "/api/satchels/wear", "/api/satchels/1", "/api/panniers/1",
			"/api/satchels/tag", "/api/satchels/1/tag",
		}, c.Path)
		changed := strings.Contains(c.Sent, `"+1"`) || strings.Contains(c.Sent, `"-0"`)
		kept := text && (!told || changed) && c.Status != 422
		if kept || hides && (c.Status != 422 || !right) {
			right = status == 501 && after == before
		}

		return right
	})
}
