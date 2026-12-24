package apptests

// What Laravel Go's database drivers read and write, one value at a time, through a struct with the
// types the generator gives a column: a baseline of today's version, which a run on another one is
// compared with. crates/cognate-gen/tests/fixtures/driver-values.json has the columns and the values,
// driver-values.go.json the answers; COGNATE_BLESS=1 writes them. SQLite always runs; PostgreSQL runs
// on the database COGNATE_TEST_PG_URL names, which the test may write a table to.

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"reflect"
	"regexp"
	"strconv"
	"strings"
	"testing"
	"time"

	"go.laravel.com/db"
	"go.laravel.com/db/postgres"
	"go.laravel.com/db/sqlite"

	"app/php"
)

const driverValuesFile = "../../../cognate-gen/tests/fixtures/driver-values"

// driverValues has the types field_type() gives the columns on both drivers (cognate-go-gen's
// models.rs).
type driverValues struct {
	ID        int64      `db:"id"`
	DFloat    *float64   `db:"d_float"`
	DReal     *float64   `db:"d_real"`
	DNumeric  *string    `db:"d_numeric"`
	DDecimal  *string    `db:"d_decimal"`
	DInteger  *int64     `db:"d_integer"`
	DBool     *bool      `db:"d_bool"`
	DDate     *time.Time `db:"d_date"`
	DTime     *string    `db:"d_time"`
	DDatetime *time.Time `db:"d_datetime"`
}

// shown is a column's value as the answers show it.
func (v driverValues) shown(column string) string {
	row := reflect.ValueOf(v)
	for i := range row.NumField() {
		if row.Type().Field(i).Tag.Get("db") != column {
			continue
		}
		if row.Field(i).IsNil() {
			return "NULL"
		}
		switch value := row.Field(i).Elem().Interface().(type) {
		case time.Time:
			return value.Format(time.RFC3339Nano)
		case float64:
			return strconv.FormatFloat(value, 'g', -1, 64)
		default:
			return fmt.Sprint(value)
		}
	}
	panic("no column " + column)
}

// writtenValue is text as the type the generated app writes to a column.
func writtenValue(t *testing.T, column, text string) any {
	t.Helper()
	var value any = text
	var err error
	switch column {
	case "d_float", "d_real":
		value, err = strconv.ParseFloat(text, 64)
	case "d_integer":
		value, err = strconv.ParseInt(text, 10, 64)
	case "d_bool":
		value, err = strconv.ParseBool(text)
	case "d_date":
		value, err = time.Parse(time.DateOnly, text)
	case "d_datetime":
		var at time.Time
		at, err = time.Parse(time.RFC3339Nano, text)
		value = php.DBTime(at)
	}
	if err != nil {
		t.Fatal(err)
	}

	return value
}

// driverAnswers is way ("read" or "written") => column => value => answer.
type driverAnswers map[string]map[string]map[string]string

func (a driverAnswers) add(way, column, value, answer string) {
	if a[way] == nil {
		a[way] = map[string]map[string]string{}
	}
	if a[way][column] == nil {
		a[way][column] = map[string]string{}
	}
	a[way][column][value] = answer
}

func readDriverAnswers(t *testing.T, driver, url string, open db.Driver) driverAnswers {
	t.Helper()
	text, err := os.ReadFile(driverValuesFile + ".json")
	if err != nil {
		t.Fatal(err)
	}
	var cases struct {
		Columns map[string]map[string]string   `json:"columns"`
		Stored  map[string]map[string][]string `json:"stored"`
		Written map[string][]*string           `json:"written"`
	}
	if err := json.Unmarshal(text, &cases); err != nil {
		t.Fatal(err)
	}
	conn, err := db.Open(db.Config{URL: url}, open)
	if err != nil {
		if driver == "pgsql" {
			t.Fatal("Cannot open the PostgreSQL driver test database. Check COGNATE_TEST_PG_URL.")
		}
		t.Fatal(err)
	}
	defer func() { _ = conn.Close() }()
	ctx := conn.Context(context.Background())
	run := func(query string) {
		t.Helper()
		if _, err := db.Unprepared(ctx, query); err != nil {
			if driver == "pgsql" {
				t.Fatalf("PostgreSQL driver test statement failed (%T)", err)
			}
			t.Fatalf("%s: %v", query, err)
		}
	}

	var columns strings.Builder
	for column, kind := range cases.Columns[driver] {
		fmt.Fprintf(&columns, ", %s %s", column, kind)
	}
	id := "integer PRIMARY KEY AUTOINCREMENT"
	if driver == "pgsql" {
		id = "bigserial PRIMARY KEY"
	}
	// Write to the table and drop it only if this test created it.
	create := "CREATE TABLE driver_values (id " + id + columns.String() + ")"
	if _, err := db.Unprepared(ctx, create); err != nil {
		if driver == "pgsql" {
			t.Fatal("Cannot create driver_values. Existing tables are left untouched. Set " +
				"COGNATE_TEST_PG_URL to a writable test database without driver_values.")
		}
		t.Fatalf("%s: %v", create, err)
	}
	defer run("DROP TABLE driver_values")

	out := driverAnswers{}
	for column, stored := range cases.Stored[driver] {
		for _, literal := range stored {
			run("DELETE FROM driver_values")
			run("INSERT INTO driver_values (" + column + ") VALUES (" + literal + ")")
			row, err := db.SelectOne[driverValues](ctx, "SELECT * FROM driver_values")
			answer := "error"
			if err == nil {
				answer = php.FromDB(row).shown(column)
			}
			out.add("read", column, literal, answer)
		}
	}
	for column, values := range cases.Written {
		// SQLite keeps a type with each value: quote() is the value with all its digits.
		shown := "typeof(" + column + ") || ' ' || quote(" + column + ")"
		if driver == "pgsql" {
			shown = "coalesce(" + column + "::text, 'NULL')"
		}
		for _, value := range values {
			run("DELETE FROM driver_values")
			name, written := "NULL", any(nil)
			if value != nil {
				name, written = *value, writtenValue(t, column, *value)
			}
			_, failed := php.Create[driverValues](ctx, "driver_values", db.Values{column: written}, nil)
			// A write reads the row back, so it may fail with the row stored.
			stored, err := db.Select[string](ctx, "SELECT "+shown+" FROM driver_values")
			if err != nil {
				if driver == "pgsql" {
					t.Fatalf("PostgreSQL driver test read failed (%T)", err)
				}
				t.Fatal(err)
			}
			var answer string
			switch {
			case failed == nil && len(stored) == 1:
				answer = stored[0]
			case failed != nil && len(stored) == 1:
				answer = "error, stored " + stored[0]
			case failed != nil:
				answer = "error"
			default:
				t.Fatalf("%s %s: no row", column, name)
			}
			out.add("written", column, name, answer)
		}
	}

	return out
}

func checkDriverValues(t *testing.T, driver, url string, open db.Driver) {
	t.Helper()
	got := readDriverAnswers(t, driver, url, open)
	file := map[string]driverAnswers{}
	if text, err := os.ReadFile(driverValuesFile + ".go.json"); err == nil {
		if err := json.Unmarshal(text, &file); err != nil {
			t.Fatal(err)
		}
	}
	if os.Getenv("COGNATE_BLESS") != "" {
		file[driver] = got
		var text strings.Builder
		encoder := json.NewEncoder(&text)
		encoder.SetEscapeHTML(false)
		encoder.SetIndent("", "  ")
		if err := encoder.Encode(file); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(driverValuesFile+".go.json", []byte(text.String()), 0o644); err != nil {
			t.Fatal(err)
		}

		return
	}
	for way, columns := range got {
		for column, values := range columns {
			for value, answer := range values {
				if want := file[driver][way][column][value]; answer != want {
					t.Errorf("%s %s %s %s: %q, was %q", driver, way, column, value, answer, want)
				}
			}
		}
	}
	if !t.Failed() && !reflect.DeepEqual(got, file[driver]) {
		t.Errorf("%s: the file has other cases", driver)
	}
}

func TestValuesOnSQLite(t *testing.T) {
	checkDriverValues(t, "sqlite", "sqlite::memory:", sqlite.Driver)
}

// postgresURL is the PostgreSQL database a test runs on. Without one the test fails: a skipped test
// looks like one that passed. COGNATE_SKIP_PG_TESTS=1 leaves PostgreSQL out on a machine that has
// none.
func postgresURL(t *testing.T) string {
	t.Helper()
	url := os.Getenv("COGNATE_TEST_PG_URL")
	if url == "" {
		if os.Getenv("COGNATE_SKIP_PG_TESTS") == "1" {
			t.Skip("COGNATE_SKIP_PG_TESTS leaves PostgreSQL out")
		}
		t.Fatal("COGNATE_TEST_PG_URL isn't set. COGNATE_SKIP_PG_TESTS=1 leaves PostgreSQL out.")
	}
	if !explicitDatabase(url) {
		t.Fatal("COGNATE_TEST_PG_URL must be a PostgreSQL URL with an explicit host and database")
	}

	return url
}

func TestValuesOnPostgreSQL(t *testing.T) {
	url := postgresURL(t)
	// pgx reads these during connection setup. Keep this test serial.
	for _, name := range []string{
		"PGHOST", "PGPORT", "PGDATABASE", "PGUSER", "PGSERVICE", "PGSERVICEFILE", "PGOPTIONS", "PGTARGETSESSIONATTRS",
	} {
		t.Setenv(name, "")
	}
	checkDriverValues(t, "pgsql", url, postgres.Driver)
}

// Match the input before the driver fills in any missing fields. Never print the URL.
func explicitDatabase(raw string) bool {
	allowed := regexp.MustCompile(`^postgres(ql)?://` +
		`(([^@/?#[:space:]]+@)?` +
		`([A-Za-z0-9_-]+([.][A-Za-z0-9_-]+)*|\[[0-9a-fA-F:]+\])(:[0-9]{1,5})?` +
		`/[A-Za-z0-9_-]+(\?sslmode=(disable|allow|prefer|require|verify-ca|verify-full))?` +
		`|/[A-Za-z0-9_-]+\?host=(/[A-Za-z0-9_.-]+)+` +
		`(&user=[A-Za-z0-9_-]+)?(&port=[0-9]{1,5})?` +
		`(&sslmode=(disable|allow|prefer|require|verify-ca|verify-full))?)$`)
	return allowed.MatchString(raw)
}

func TestPostgresRequiresAnExplicitTarget(t *testing.T) {
	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/driver-targets.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases map[string][]string
	if err := json.Unmarshal(text, &cases); err != nil {
		t.Fatal(err)
	}
	for group, expected := range map[string]bool{"accept": true, "reject": false} {
		if len(cases[group]) == 0 {
			t.Fatalf("missing %s cases", group)
		}
		for i, raw := range cases[group] {
			if explicitDatabase(raw) != expected {
				t.Errorf("%s case %d", group, i)
			}
		}
	}
}
