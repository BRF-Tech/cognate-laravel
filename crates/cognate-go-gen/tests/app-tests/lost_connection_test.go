package apptests

// What Laravel Go does with a query whose PostgreSQL connection the server closed: outside a
// transaction it runs once more on a new connection, as PHP's does, and inside one it fails.
// It runs when COGNATE_TEST_PG_URL names a database the test may write a table to.

import (
	"context"
	"os"
	"testing"

	"go.laravel.com/db"
	"go.laravel.com/db/postgres"
)

func TestALostConnectionRetriesOutsideATransaction(t *testing.T) {
	url := os.Getenv("COGNATE_TEST_PG_URL")
	if url == "" {
		t.Skip("COGNATE_TEST_PG_URL isn't set")
	}
	if !explicitDatabase(url) {
		t.Fatal("COGNATE_TEST_PG_URL must be a PostgreSQL URL with an explicit host and database")
	}
	// pgx reads these during connection setup. Keep this test serial.
	for _, name := range []string{
		"PGHOST", "PGPORT", "PGDATABASE", "PGUSER", "PGSERVICE", "PGSERVICEFILE", "PGOPTIONS", "PGTARGETSESSIONATTRS",
	} {
		t.Setenv(name, "")
	}
	open := func() context.Context {
		conn, err := db.Open(db.Config{URL: url, MaxConnections: 1}, postgres.Driver)
		if err != nil {
			t.Fatal("Cannot open the PostgreSQL test database. Check COGNATE_TEST_PG_URL.")
		}
		t.Cleanup(func() { _ = conn.Close() })

		return conn.Context(context.Background())
	}
	ctx, admin := open(), open()
	run := func(ctx context.Context, query string, args ...any) {
		t.Helper()
		if _, err := db.Exec(ctx, query, args...); err != nil {
			t.Fatalf("%s failed (%T)", query, err)
		}
	}
	one := func(ctx context.Context, query string, args ...any) int64 {
		t.Helper()
		values, err := db.Select[int64](ctx, query, args...)
		if err != nil || len(values) != 1 {
			t.Fatalf("%s: %d rows (%T)", query, len(values), err)
		}

		return values[0]
	}
	// lose closes the server side of ctx's connection and returns its process ID.
	lose := func(ctx context.Context) int64 {
		t.Helper()
		pid := one(ctx, "SELECT pg_backend_pid()::bigint")
		run(admin, "SELECT pg_terminate_backend(?::int, 5000)", pid)

		return pid
	}
	// Write to the table and drop it only if this test created it.
	if _, err := db.Exec(admin, "CREATE TABLE lost_connections (n bigint)"); err != nil {
		t.Fatal("Cannot create lost_connections. Existing tables are left untouched. Set " +
			"COGNATE_TEST_PG_URL to a writable test database without lost_connections.")
	}
	defer run(admin, "DROP TABLE lost_connections")

	lost := lose(ctx)
	if now := one(ctx, "SELECT pg_backend_pid()::bigint"); now == lost {
		t.Error("the read ran on the closed connection")
	}

	lose(ctx)
	run(ctx, "INSERT INTO lost_connections (n) VALUES (?)", 1)
	if rows := one(admin, "SELECT count(*) FROM lost_connections WHERE n = 1"); rows != 1 {
		t.Errorf("the write stored %d rows", rows)
	}

	err := db.Transaction(ctx, func(ctx context.Context) error {
		run(ctx, "INSERT INTO lost_connections (n) VALUES (?)", 2)
		lose(ctx)
		_, err := db.Exec(ctx, "INSERT INTO lost_connections (n) VALUES (?)", 3)

		return err
	})
	if err == nil {
		t.Error("a transaction on a lost connection committed")
	}
	if rows := one(admin, "SELECT count(*) FROM lost_connections WHERE n > 1"); rows != 0 {
		t.Errorf("the failed transaction stored %d rows", rows)
	}
}
