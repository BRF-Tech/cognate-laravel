package php

import (
	"slices"
	"strings"
	"testing"
	"time"

	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
	"go.laravel.com/model"
)

type datedRow struct {
	ID     int64  `db:"id"`
	SeenAt string `db:"seen_at"`
}

func (datedRow) TableName() string { return "dated_rows" }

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
		conn, err := db.Open(db.Config{URL: "sqlite::memory:", MaxConnections: 1}, Watched{Driver: sqlite.Driver})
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
		watched := WatchRequest(ctx, Reads{DatesUntaken: untaken})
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
	}{
		{`{"a":[1e999]}`, false},
		{deep, false},
		{`{"a":[1.5]}`, true},
		// Brackets in a JSON text nest nothing.
		{`{"a":"\"` + strings.Repeat("[", 400) + `"}`, true},
	} {
		// The column a route may use, another of the row's, and one of the same name elsewhere.
		for _, columns := range [][]string{nil, {"dated_rows.seen_at"}, {"dated_rows.id", "far_rows.seen_at"}} {
			first := slices.Contains(columns, "dated_rows.seen_at")
			conn, err := db.Open(db.Config{URL: "sqlite::memory:", MaxConnections: 1}, Watched{Driver: sqlite.Driver})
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
			watched := WatchRequest(ctx, Reads{JSONFirst: columns})
			if _, err := Find[datedRow](watched, int64(1)); (err == nil) != (c.fits || !first) {
				t.Errorf("%.20s, %v: %v before the first effect", c.text, columns, err)
			}
			if _, err := Pluck[datedRow](watched, model.Query[datedRow](), "seen_at"); (err == nil) != (c.fits || !first) {
				t.Errorf("%.20s, %v: pluck: %v before the first effect", c.text, columns, err)
			}
			if _, err := db.Exec(watched, "update dated_rows set id = 1"); err != nil {
				t.Fatal(err)
			}
			if _, err := Find[datedRow](watched, int64(1)); err != nil {
				t.Errorf("%.20s, %v: %v after it", c.text, columns, err)
			}
		}
	}
}

type defaultRow struct {
	ID      int64  `db:"id"`
	Payload string `db:"payload,default"`
}

func (defaultRow) TableName() string { return "default_rows" }

// A column with a DEFAULT has an option in its tag.
func TestJSONOfAColumnWithADefaultStopsBeforeTheFirstEffect(t *testing.T) {
	conn, err := db.Open(db.Config{URL: "sqlite::memory:", MaxConnections: 1}, Watched{Driver: sqlite.Driver})
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	ctx := conn.Context(t.Context())
	for _, sql := range []string{
		"create table default_rows (id integer primary key, payload text not null default '[]')",
		"insert into default_rows values (1, '[1e999]')",
	} {
		if _, err := db.Exec(ctx, sql); err != nil {
			t.Fatal(err)
		}
	}
	for _, first := range []bool{false, true} {
		reads := Reads{}
		if first {
			reads.JSONFirst = []string{"default_rows.payload"}
		}
		if _, err := Find[defaultRow](WatchRequest(ctx, reads), int64(1)); (err != nil) != first {
			t.Errorf("first %t: %v before the first effect", first, err)
		}
	}
}
