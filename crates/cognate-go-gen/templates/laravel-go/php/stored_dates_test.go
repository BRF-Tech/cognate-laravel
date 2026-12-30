package php

import (
	"database/sql/driver"
	"reflect"
	"testing"
	"time"

	"go.laravel.com/db"
)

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
