package php

import (
	"context"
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
			watched := WatchRequest(ctx, c.again, false)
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
			"insert into far_rows values (1, '0000-06-01 00:00:00')",
		} {
			if _, err := db.Exec(ctx, sql); err != nil {
				t.Fatal(err)
			}
		}
		watched := WatchRequest(ctx, nil, untaken)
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
