package php

import (
	"context"
	"database/sql/driver"
	"reflect"
	"strings"
	"testing"
	"time"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
	"go.laravel.com/web"
)

type datedRow struct {
	ID     int64  `db:"id"`
	SeenAt string `db:"seen_at"`
}

func (datedRow) TableName() string { return "dated_rows" }

// A middleware two routes share dates a row, then the code stops where nothing foresaw it. PHP gets
// the request only on the route that doesn't read the date.
func TestOnlyARouteThatReadsNoDateGoesToPHPAfterTheWrite(t *testing.T) {
	const write = "Key: seen_at"
	for _, c := range []struct {
		name  string
		again []string
		also  string
		hands bool
	}{
		{"a route that doesn't read the date", []string{"User: seen_at", write}, "", true},
		{"a route that reads it", nil, "", false},
		{"a route that may date another row", []string{"User: seen_at"}, "", false},
		{"a table with a trigger", []string{write}, "create trigger dated after update on dated_rows begin select 1; end", false},
	} {
		t.Run(c.name, func(t *testing.T) {
			conn, err := db.Open(db.Config{URL: "sqlite::memory:", MaxConnections: 1}, Watched{Driver: sqlite.Driver, Default: true})
			if err != nil {
				t.Fatal(err)
			}
			defer conn.Close()
			ctx := conn.Context(t.Context())
			run := func(ctx context.Context, sql string) {
				t.Helper()
				if _, err := db.Exec(ctx, sql); err != nil {
					t.Fatal(err)
				}
			}
			run(ctx, "create table dated_rows (id integer primary key, seen_at text)")
			run(ctx, "insert into dated_rows values (1, 't0')")
			if c.also != "" {
				run(ctx, c.also)
			}
			watched := WatchRequest(ctx, c.again, Reads{})
			run(Unmarked(watched, write), "update dated_rows set seen_at = 't1' where id = 1")
			Stopped(watched)
			if got := HandsOver(watched, web.NoContent()); got != c.hands {
				t.Fatalf("PHP gets the request: %t, not %t", got, c.hands)
			}
			if !c.hands {
				return
			}
			// PHP's own write, as it answers: the row is as if it had answered alone.
			run(ctx, "update dated_rows set seen_at = 't2' where id = 1")
			row, err := Find[datedRow](ctx, int64(1))
			if err != nil || row == nil || row.SeenAt != "t2" {
				t.Errorf("%+v, %v", row, err)
			}
		})
	}
}

type farRow struct {
	ID     int64     `db:"id"`
	SeenAt time.Time `db:"seen_at"`
}

func (farRow) TableName() string { return "far_rows" }

// PHP parses a DATETIME of the year 0 as its text has it.
func TestTheYear0IsReadAsPHPReadsIt(t *testing.T) {
	defer func(zone *time.Location) { Zone = zone }(Zone)
	conn, err := db.Open(db.Config{URL: "sqlite::memory:", MaxConnections: 1}, Watched{Driver: sqlite.Driver})
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	ctx := conn.Context(t.Context())
	for _, sql := range []string{
		"create table far_rows (id integer primary key, seen_at datetime)",
		"insert into far_rows values (1, '0000-03-15 01:02:03')",
	} {
		if _, err := db.Exec(ctx, sql); err != nil {
			t.Fatal(err)
		}
	}
	for _, c := range []struct {
		zone *time.Location
		json string
	}{
		{time.UTC, "0000-03-15T01:02:03.000000Z"},
		{time.FixedZone("east", 3600), "0000-03-15T00:02:03.000000Z"},
		{time.FixedZone("west", -3600), "0000-03-15T02:02:03.000000Z"},
	} {
		Zone = c.zone
		row, err := Find[farRow](ctx, int64(1))
		if err != nil || row == nil || CarbonJSON(row.SeenAt) != c.json {
			t.Errorf("%s: %+v, %v", c.zone, row, err)
		}
	}
}

// PHP reads a date only when the code asks for it. Before its first effect PHP can still take the
// request over.
func TestADateNobodyLooksAtStopsNothingAfterTheWrite(t *testing.T) {
	defer func(zone *time.Location) { Zone = zone }(Zone)
	Zone = time.FixedZone("far", 3600)
	for _, untaken := range []bool{false, true} {
		conn, err := db.Open(db.Config{URL: "sqlite::memory:", MaxConnections: 1}, Watched{Driver: sqlite.Driver, Default: true})
		if err != nil {
			t.Fatal(err)
		}
		defer conn.Close()
		ctx := conn.Context(t.Context())
		for _, sql := range []string{
			"create table far_rows (id integer primary key, seen_at datetime)",
			"insert into far_rows values (1, '0000-01-01 00:00:00')",
		} {
			if _, err := db.Exec(ctx, sql); err != nil {
				t.Fatal(err)
			}
		}
		watched := WatchRequest(ctx, nil, Reads{DatesUntaken: untaken})
		if _, err := Find[farRow](watched, int64(1)); err == nil {
			t.Errorf("untaken %t: the date is read before the first effect", untaken)
		}
		if _, err := db.Exec(watched, "update far_rows set id = 1"); err != nil {
			t.Fatal(err)
		}
		if row, err := Find[farRow](watched, int64(1)); (err == nil) != untaken || untaken && row == nil {
			t.Errorf("untaken %t: %+v, %v after it", untaken, row, err)
		}
	}
}

// PHP reads INF for a number past a float's range and throws once it is in an answer. The app finds
// it as it reads the row, before the route's first effect.
func TestJSONTheAppCannotUseStopsBeforeTheFirstEffect(t *testing.T) {
	deep := strings.Repeat("[", 400) + strings.Repeat("]", 400)
	for _, c := range []struct {
		text string
		fits bool
	}{{`{"a":[1e999]}`, false}, {deep, false}, {`{"a":[1.5]}`, true}, {"[a note]", true}} {
		for _, first := range []bool{false, true} {
			conn, err := db.Open(db.Config{URL: "sqlite::memory:", MaxConnections: 1}, Watched{Driver: sqlite.Driver, Default: true})
			if err != nil {
				t.Fatal(err)
			}
			defer conn.Close()
			ctx := conn.Context(t.Context())
			for _, sql := range []string{
				"create table dated_rows (id integer primary key, seen_at text)",
				"insert into dated_rows values (1, '" + c.text + "')",
			} {
				if _, err := db.Exec(ctx, sql); err != nil {
					t.Fatal(err)
				}
			}
			watched := WatchRequest(ctx, nil, Reads{JSONFirst: first})
			if _, err := Find[datedRow](watched, int64(1)); (err == nil) != (c.fits || !first) {
				t.Errorf("%.20s, first %t: %v before the first effect", c.text, first, err)
			}
			if _, err := db.Exec(watched, "update dated_rows set id = 1"); err != nil {
				t.Fatal(err)
			}
			if _, err := Find[datedRow](watched, int64(1)); err != nil {
				t.Errorf("%.20s, first %t: %v after it", c.text, first, err)
			}
		}
	}
}

// infiniteRows are rows as pgx gives them.
type infiniteRows struct {
	typedRows
	kinds  []string
	values []driver.Value
}

func (r infiniteRows) ColumnTypeDatabaseTypeName(i int) string { return r.kinds[i] }

func (r infiniteRows) Next(dest []driver.Value) error {
	copy(dest, r.values)

	return nil
}

// PHP can't parse a year of five digits, one before firstYear or PostgreSQL's infinity, in UTC
// neither.
func TestAStoredDatePHPCannotParseStopsInEveryZone(t *testing.T) {
	zone := Zone
	defer func() { Zone = zone }()
	under := infiniteRows{
		kinds:  []string{"TIMESTAMP", "TIMESTAMPTZ", "DATE", "TEXT", "TIMESTAMP"},
		values: []driver.Value{"infinity", "-infinity", "infinity", "infinity", nil},
	}
	rows := make([]driver.Value, len(under.values))
	if err := (&watchedConnector{dialect: db.Postgres}).timed(under).Next(rows); err != nil {
		t.Fatal(err)
	}
	if rows[3] != "infinity" || rows[4] != nil {
		t.Errorf("not times: %v", rows[3:])
	}
	for _, name := range []string{"UTC", "Europe/Istanbul", "America/New_York"} {
		at, err := time.LoadLocation(name)
		if err != nil {
			t.Fatal(err)
		}
		Zone = at
		stored := []any{rows[0], rows[1], rows[2]}
		for _, in := range []*time.Location{time.UTC, time.Local} {
			for _, year := range []int{12000, 10000, firstYear - 1, -43} {
				stored = append(stored, time.Date(year, 3, 15, 1, 2, 3, 0, in))
			}
			for _, year := range []int{firstYear, 1, 2, 9998, 9999} {
				if _, err := readDBTime(time.Date(year, 6, 1, 0, 0, 0, 0, in)); err != nil {
					t.Errorf("%s: the year %d: %v", name, year, err)
				}
			}
		}
		for _, v := range stored {
			// A row that was read, as a model holds it: refused, but not when nothing looks at it.
			row := struct {
				At *time.Time `db:"at"`
			}{new(v.(time.Time))}
			if _, err := ReadDB(row); err == nil || !Of(nil, err).InstanceOf(NotTranslatedClass) {
				t.Errorf("%s: %v is read: %v", name, v, err)
			}
			if err := fromDB(reflect.ValueOf(&row).Elem(), true, Reads{DatesUntaken: true}); err != nil {
				t.Errorf("%s: %v that nobody looks at: %v", name, v, err)
			}
		}
	}
}
