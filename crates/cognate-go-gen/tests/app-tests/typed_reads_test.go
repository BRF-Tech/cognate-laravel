package apptests

// A validated value of another PHP type than the code reads it as, in a handler that writes a row
// before it reads the value: the 501 comes before the first write. The other answers, and the rows
// left after them, are Laravel's own (crates/cognate-gen/tests/fixtures/typed-reads.php writes
// typed-reads.json).

import (
	"context"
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

// otherValue is one the rules let through that the generated app doesn't write.
var otherValue = regexp.MustCompile(`depot=05|state=nope|tons=%2B|"tons":(7\.0|true)|"\+3"|2\.5|next\+friday|w{73}|name=gum`)

var typedTables = [6]string{"barges", "hampers", "parcels", "bands", "band_skill", "ports"}

func TestAValueOfAnotherTypeAnswersBeforeTheFirstWrite(t *testing.T) {
	file := filepath.Join(t.TempDir(), "typed.sqlite")
	conn, err := db.Open(db.Config{
		URL: "sqlite:" + file, MaxConnections: 1,
		// The app's own journal mode: it can't leave WAL while another connection uses it.
		Init: []string{"PRAGMA journal_mode = DELETE"},
	}, sqlite.Driver)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = conn.Close() })
	ctx := conn.Context(context.Background())
	for _, sql := range []string{
		"CREATE TABLE barges (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)",
		"CREATE TABLE hampers (id INTEGER PRIMARY KEY, barge_id INTEGER NOT NULL, tons INTEGER NOT NULL, created_at DATETIME, updated_at DATETIME)",
		"CREATE TABLE parcels (id INTEGER PRIMARY KEY, depot_id INTEGER, state VARCHAR NOT NULL, grams INTEGER NOT NULL, created_at DATETIME, updated_at DATETIME, deleted_at DATETIME)",
		"CREATE TABLE bands (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, formed_on DATE, created_at DATETIME, updated_at DATETIME)",
		"CREATE TABLE band_skill (band_id INTEGER NOT NULL, skill_id INTEGER NOT NULL)",
		"CREATE TABLE ports (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL)",
	} {
		if _, err := db.Exec(ctx, sql); err != nil {
			t.Fatal(err)
		}
	}
	t.Setenv("DATABASE_URL", "")
	t.Setenv("DB_CONNECTION", "sqlite")
	t.Setenv("DB_DATABASE", file)
	app := routesApp(t)
	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/typed-reads.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []struct {
		Path, Type, Sent, Body string
		Status                 int
		Rows                   [6]int
	}
	if err := json.Unmarshal(text, &cases); err != nil {
		t.Fatal(err)
	}
	if len(cases) != 25 {
		t.Fatalf("%d cases", len(cases))
	}
	count := func(table string) int {
		t.Helper()
		rows, err := db.SelectOne[int64](ctx, "SELECT count(*) FROM "+table)
		if err != nil {
			t.Fatal(err)
		}

		return int(rows)
	}
	for _, c := range cases {
		for _, table := range typedTables {
			if _, err := db.Exec(ctx, "DELETE FROM "+table); err != nil {
				t.Fatal(err)
			}
		}
		req := httptest.NewRequest("POST", c.Path, strings.NewReader(c.Sent))
		req.Header.Set("Accept", "application/json")
		req.Header.Set("Content-Type", c.Type)
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		var left [6]int
		for i, table := range typedTables {
			left[i] = count(table)
		}
		// PHP writes what the rule lets through: the generated app refuses text that isn't written as
		// a whole number, a float, a boolean, text that is no case of the enum, a date only
		// strtotime() reads and a text over 72 bytes to hash, and leaves nothing written. A second
		// validate() after a write isn't translated.
		right := res.Code == c.Status && res.Body.String() == c.Body && left == c.Rows
		if otherValue.MatchString(c.Sent) {
			right = res.Code == 501 && left == [6]int{}
		}
		if !right {
			t.Errorf("%s %s: %d %s, rows %v\nPHP: %d %s, rows %v", c.Path, c.Sent, res.Code, res.Body, left, c.Status, c.Body, c.Rows)
		}
	}
}
