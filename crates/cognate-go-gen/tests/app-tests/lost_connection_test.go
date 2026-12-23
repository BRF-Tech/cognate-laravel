package apptests

// What the app does with a query whose PostgreSQL connection the server closed: outside a
// transaction it runs once more on a new connection, as PHP's does, and inside one it fails. A
// transaction whose BEGIN met the closed connection starts on a new one (app/php).
// It runs when COGNATE_TEST_PG_URL names a database the test may write a table to.

import (
	"context"
	"os"
	"testing"

	"go.laravel.com/db"
	"go.laravel.com/db/postgres"

	"app/php"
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
	openPool := func(connections int) context.Context {
		conn, err := db.Open(db.Config{URL: url, MaxConnections: connections}, postgres.Driver)
		if err != nil {
			t.Fatal("Cannot open the PostgreSQL test database. Check COGNATE_TEST_PG_URL.")
		}
		t.Cleanup(func() { _ = conn.Close() })

		return conn.Context(context.Background())
	}
	ctx, admin := openPool(1), openPool(1)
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

	calls := 0
	err := php.Transaction(ctx, func(ctx context.Context) error {
		calls++
		run(ctx, "INSERT INTO lost_connections (n) VALUES (?)", 2)
		lose(ctx)
		_, err := db.Exec(ctx, "INSERT INTO lost_connections (n) VALUES (?)", 3)

		return err
	})
	if err == nil {
		t.Error("a transaction on a lost connection committed")
	}
	if calls != 1 {
		t.Errorf("the body of the failed transaction ran %d times", calls)
	}
	if rows := one(admin, "SELECT count(*) FROM lost_connections WHERE n > 1"); rows != 0 {
		t.Errorf("the failed transaction stored %d rows", rows)
	}

	// The pool holds two connections, and the server closes both.
	pool := openPool(2)
	twoLost := func() {
		t.Helper()
		var pids [2]int64
		err := db.Transaction(pool, func(tx context.Context) error {
			pids[0] = one(tx, "SELECT pg_backend_pid()::bigint")
			pids[1] = one(pool, "SELECT pg_backend_pid()::bigint")

			return nil
		})
		if err != nil || pids[0] == pids[1] {
			t.Fatalf("the pool didn't open two connections (%T)", err)
		}
		for _, pid := range pids {
			run(admin, "SELECT pg_terminate_backend(?::int, 5000)", pid)
		}
	}
	for name, begin := range map[string]func(){
		"one": func() { lose(ctx) },
		"two": twoLost,
	} {
		on := ctx
		if name == "two" {
			on = pool
		}
		begin()
		calls = 0
		err = php.Transaction(on, func(ctx context.Context) error {
			calls++
			_, err := db.Exec(ctx, "INSERT INTO lost_connections (n) VALUES (?)", 4)

			return err
		})
		if err != nil || calls != 1 {
			t.Errorf("%s lost: a transaction ran its body %d times (%T)", name, calls, err)
		}
		begin()
		value, err := php.TransactionValue(on, func(ctx context.Context) (int64, error) {
			_, err := db.Exec(ctx, "INSERT INTO lost_connections (n) VALUES (?)", 5)

			return 5, err
		})
		if err != nil || value != 5 {
			t.Errorf("%s lost: a transaction gave %d (%T)", name, value, err)
		}
		if rows := one(admin, "SELECT count(*) FROM lost_connections WHERE n > 3"); rows != 2 {
			t.Errorf("%s lost: two transactions stored %d rows", name, rows)
		}
		run(admin, "DELETE FROM lost_connections WHERE n > 3")
	}

	// A savepoint is inside a transaction: the connection took both with it.
	outer, inner := 0, 0
	err = php.Transaction(ctx, func(ctx context.Context) error {
		outer++
		lose(ctx)

		return php.Transaction(ctx, func(context.Context) error {
			inner++

			return nil
		})
	})
	if err == nil || outer != 1 || inner != 0 {
		t.Errorf("a lost savepoint: the outer body ran %d times, the inner %d (%T)", outer, inner, err)
	}

	// A context that has ended starts nothing.
	lose(ctx)
	ended, cancel := context.WithCancel(ctx)
	cancel()
	err = php.Transaction(ended, func(context.Context) error {
		t.Error("a transaction ran after its context ended")

		return nil
	})
	if err == nil {
		t.Error("a transaction started after its context ended")
	}
}

// Without a server the first BEGIN's error comes back, and the body never runs.
func TestATransactionFailsWithoutAServer(t *testing.T) {
	conn, err := db.Open(db.Config{URL: "postgresql://nobody@127.0.0.1:1/none?sslmode=disable"}, postgres.Driver)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = conn.Close() }()
	err = php.Transaction(conn.Context(context.Background()), func(context.Context) error {
		t.Error("the body ran without a connection")

		return nil
	})
	if db.FailureOf(err) != db.ConnectionFailure {
		t.Errorf("%v (%T)", db.FailureOf(err), err)
	}
}
