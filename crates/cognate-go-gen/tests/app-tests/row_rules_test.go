package apptests

// The `exists` and `unique` rules: crates/cognate-gen/tests/fixtures/row-rules.json is what Laravel's
// answer over a table's rows on SQLite and PostgreSQL (row-rules.php writes it).

import (
	"encoding/json"
	"errors"
	"os"
	"testing"

	"app/php"

	"go.laravel.com/db"
	"go.laravel.com/db/postgres"
	"go.laravel.com/db/sqlite"
)

// arrayInUnique counts the cases of `unique` with an array for a value, a 501.
const arrayInUnique = 18 * 11

// missingColumn counts the cases of a column the table doesn't have. PHP's SQLite reads its quoted
// name as text; the app answers a 501. PostgreSQL refuses the query on both sides.
const missingColumn = 32

func checkRowRules(t *testing.T, column int, url string, driver db.Driver, want501 int) {
	t.Helper()
	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/row-rules.json")
	if err != nil {
		t.Fatal(err)
	}
	var table struct {
		Setup []string
		Cases [][4]json.RawMessage
	}
	if err := json.Unmarshal(text, &table); err != nil {
		t.Fatal(err)
	}
	if len(table.Cases) == 0 {
		t.Fatal("an empty table")
	}
	conn, err := db.Open(db.Config{URL: url, MaxConnections: 1}, driver)
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	ctx := conn.Context(t.Context())
	for _, sql := range table.Setup {
		if _, err := db.Exec(ctx, sql); err != nil {
			t.Fatal(err)
		}
	}
	defer func() {
		if _, err := db.Exec(ctx, "drop table barges"); err != nil {
			t.Error(err)
		}
	}()
	stops := 0
	for _, c := range table.Cases {
		var rule string
		var want any
		if err := errors.Join(json.Unmarshal(c[0], &rule), json.Unmarshal(c[column], &want)); err != nil {
			t.Fatal(err)
		}
		sent, err := php.DecodeJSON(`{"id":` + string(c[1]) + `}`)
		if err != nil {
			t.Fatal(err)
		}
		_, err = php.RuleSet{Fields: []php.RuleField{{Key: "id", Rules: []string{rule}}}}.Check(ctx, sent.(php.Object))
		var got any = "error"
		raised, isPHP := errors.AsType[*php.Exception](err)
		switch {
		case err == nil:
			got = true
		case isPHP && raised.InstanceOf(php.NotTranslatedClass):
			stops++
			continue
		case isPHP && raised.InstanceOf(`Illuminate\Validation\ValidationException`):
			got = false
		}
		if got != want {
			t.Errorf("%s of %s: %v (%v), PHP %v", rule, c[1], got, err, want)
		}
	}
	if stops != want501 {
		t.Errorf("%d cases answer 501, want %d", stops, want501)
	}
}

func TestRowRulesOnSQLite(t *testing.T) {
	checkRowRules(t, 2, "sqlite::memory:", sqlite.Driver, arrayInUnique+missingColumn)
}

func TestRowRulesOnPostgreSQL(t *testing.T) {
	url := os.Getenv("COGNATE_TEST_PG_URL")
	if url == "" {
		t.Skip("COGNATE_TEST_PG_URL isn't set")
	}
	if !explicitDatabase(url) {
		t.Fatal("COGNATE_TEST_PG_URL must be a PostgreSQL URL with an explicit host and database")
	}
	checkRowRules(t, 3, url, postgres.Driver, arrayInUnique)
}

// current_password: the hash is PHP's (password_hash()), the message Laravel's own.
func TestCurrentPassword(t *testing.T) {
	const hash = "$2y$04$sYPRp0L75v7aI0Hay8/04./sYjhpyZKFAaT3gJ.nKqoep0PsXlnJe"
	set := php.RuleSet{Fields: []php.RuleField{{
		Key: "password", Rules: []string{"required", "current_password"}, Ignoring: map[int]php.RuleIgnoring{1: {}},
	}}}
	for _, c := range []struct{ hash, sent, want string }{
		{hash, "correct horse", ""},
		{hash, "Correct horse", `Illuminate\Validation\ValidationException`},
		// Nobody is logged in.
		{"", "correct horse", `Illuminate\Validation\ValidationException`},
		{"$2a$" + hash[4:], "correct horse", php.NotTranslatedClass},
	} {
		_, err := set.Check(t.Context(), php.Object{{Key: "password", Value: c.sent}}, c.hash)
		raised, isPHP := errors.AsType[*php.Exception](err)
		if c.want == "" && err != nil || c.want != "" && (!isPHP || !raised.InstanceOf(c.want)) {
			t.Errorf("%q of %q: %v, want %q", c.sent, c.hash, err, c.want)
		}
	}
}
