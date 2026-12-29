package php

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"time"

	"go.laravel.com/config"
	"go.laravel.com/console"
	"go.laravel.com/db"
)

// Program is how the app is started, for the messages that name a command of it.
func Program() string {
	return filepath.Base(os.Args[0])
}

// Command is the command that args run, as Laravel Go reads them: the options every command takes may come
// first (`-q cache:clear`), and without a command it serves.
func Command(args []string) string {
	for _, arg := range args {
		switch arg {
		case "-h", "-help", "--help":
			return "help"
		}
		if !strings.HasPrefix(arg, "-") {
			return arg
		}
		name, _, _ := strings.Cut(strings.TrimPrefix(strings.TrimPrefix(arg, "-"), "-"), "=")
		if !slices.Contains([]string{"q", "quiet", "v", "vv", "vvv", "verbose", "n", "no-interaction", "h", "help"}, name) {
			break
		}
	}

	return "serve"
}

// TablesThere tells whether the base schema's tables are there already, so that its migration has
// nothing to do: `migrate` leaves PHP's tables as they are. A part of them is neither PHP's database
// nor a new one: nothing is created then.
func TablesThere(ctx context.Context, tables []string) (bool, error) {
	var found, missing []string
	for _, table := range tables {
		there, err := db.From(ctx).Schema().HasTable(ctx, table)
		if err != nil {
			return false, err
		}
		if there {
			found = append(found, table)
		} else {
			missing = append(missing, table)
		}
	}
	switch {
	case len(found) == 0:
		return false, nil
	case len(missing) == 0:
		fmt.Fprintf(os.Stderr, "The base schema's tables (%d) are already there: none of them was changed, and the migration counts as run.\n", len(found))

		return true, nil
	}

	return false, fmt.Errorf("the database has a part of the base schema's tables, so nothing was created. There: %s. Missing: %s. If it is the PHP app's database, run PHP's own migrations first (`php artisan migrate`); if PHP no longer has these tables, generate this app again", strings.Join(found, ", "), strings.Join(missing, ", "))
}

// KeepTables makes a `migrate` wait for another generated app's, and stops `migrate:fresh` on a database that has
// something this app didn't make. The commands are Laravel Go's, and the second drops every table of the database
// whoever made it. own are the app's migrations, the base one first, tables that one's, and drivers the app's.
func KeepTables(app interface {
	Config() *config.Config
	Context(ctx context.Context) context.Context
}, own []db.Migration, tables []string, drivers ...db.Driver,
) {
	args := os.Args[1:]
	command := Command(args)
	if command != "migrate" && command != "migrate:fresh" || slices.ContainsFunc(args, asksHelp) {
		return
	}
	ctx := app.Context(context.Background())
	connection := app.Config().Database.Connection
	if name := databaseOption(args); name != "" {
		// Laravel Go itself refuses a name it doesn't know.
		var known bool
		if connection, known = app.Config().Database.Connections[name]; !known {
			return
		}
		ctx = db.Connection(ctx, name)
	}
	held, err := lockMigrate(ctx, command, app.Config().App.BasePath, connection, drivers)
	if err == nil && command == "migrate:fresh" {
		if err = foreignTables(ctx, own, tables); err == nil {
			// The last look before the command drops the tables.
			err = held()
		}
	}
	if err != nil {
		console.New(nil, os.Stdout, os.Stderr).Error(err.Error())
		os.Exit(1)
	}
}

func asksHelp(arg string) bool { return arg == "-h" || arg == "-help" || arg == "--help" }

// lockMigrate takes the lock every generated app's `migrate` takes on PostgreSQL and MySQL before it looks at the
// database. Laravel Go's own comes after it, inside the command. The process holds it until it ends, however that
// happens, on a connection that isn't the app's. SQLite has no lock that outlives a transaction: there Laravel Go
// looks at `migrations` again in each migration's.
//
// The function it returns tells whether the lock is still there. No server promises that for the moment after it.
func lockMigrate(ctx context.Context, command, basePath string, connection config.Connection, drivers []db.Driver) (func() error, error) {
	always := func() error { return nil }
	if connection.URL == "" && connection.WriteURL == "" {
		return always, nil
	}
	noLock := func(err error) error {
		return fmt.Errorf("`%s` can't take its lock, so it doesn't run: %w", command, err)
	}
	open := func(connections int) (*db.DB, error) {
		return db.Open(db.Config{
			URL: connection.URL, WriteURL: connection.WriteURL, BasePath: basePath, MaxConnections: connections,
			TimePrecision: connection.TimePrecision, Init: connection.Init, Password: connection.Password,
		}, drivers...)
	}
	conn, err := open(1)
	if err != nil {
		return nil, noLock(err)
	}
	lock := "select 1 from set_config('idle_in_transaction_session_timeout', '0', true), pg_advisory_xact_lock(27988512718550117)"
	switch conn.Dialect() {
	case db.Postgres:
	case db.MySQL, db.MariaDB:
		lock = "select get_lock(left(concat('cognate_migrate:', database()), 64), 86400)"
	default:
		return always, conn.Close()
	}
	var tx *db.DB
	err = inTime(connectionWait, func() (err error) {
		tx, err = conn.Begin(ctx)

		return err
	})
	if db.FailureOf(err) == db.MissingDatabase {
		// `migrate` makes it.
		return always, conn.Close()
	}
	if err != nil {
		return nil, noLock(err)
	}
	if got, err := tx.SelectOne[int64](ctx, lock); err != nil {
		return nil, noLock(err)
	} else if got != 1 {
		return nil, errors.New("another `migrate` held the lock for a day")
	}
	// Laravel Go's own lock and the migration's transaction are on two more. Without them the command would wait
	// for as long as a pool lets it.
	if err := inTime(connectionWait, func() error {
		spare, err := open(2)
		if err != nil {
			return err
		}
		defer func() { _ = spare.Close() }()
		for range 2 {
			tx, err := spare.Begin(ctx)
			if err != nil {
				return err
			}
			defer func() { _ = tx.Rollback(ctx) }()
		}

		return nil
	}); err != nil {
		return nil, fmt.Errorf("`%s` needs 3 connections to the database at once, one for its lock, one for Laravel Go's and one for the migration, and doesn't get them, so it doesn't run: %w", command, err)
	}
	var one sync.Mutex
	held := func() error {
		one.Lock()
		defer one.Unlock()
		asking, cancel := context.WithTimeout(ctx, 30*time.Second)
		defer cancel()
		if _, err := tx.SelectOne[int64](asking, "select 1"); err != nil {
			return fmt.Errorf("`%s` lost its lock, so it stops: %w. Look at `migrate:status`, then run it again", command, err)
		}

		return nil
	}
	// Without its connection the lock is another process's to take.
	go func() {
		for {
			time.Sleep(time.Second)
			if err := held(); err != nil {
				fmt.Fprintln(os.Stderr, err)
				os.Exit(1)
			}
		}
	}()

	return held, nil
}

// connectionWait is how long a `migrate` waits for a connection, where a pool between the app and the server has
// none to give.
const connectionWait = 30 * time.Second

// inTime is what do says, or an error after wait. do goes on then, and the process ends.
func inTime(wait time.Duration, do func() error) error {
	done := make(chan error, 1)
	go func() { done <- do() }()
	select {
	case err := <-done:
		return err
	case <-time.After(wait):
		return fmt.Errorf("no connection within %s", wait)
	}
}

// databaseOption is the value of `--database`, with one dash or two, or "".
func databaseOption(args []string) string {
	for at, arg := range args {
		name, value, joined := strings.Cut(strings.TrimPrefix(strings.TrimPrefix(arg, "-"), "-"), "=")
		if name != "database" || !strings.HasPrefix(arg, "-") {
			continue
		}
		if joined {
			return value
		}
		if at+1 < len(args) {
			return args[at+1]
		}
	}

	return ""
}

// foreignTables is the refusal of `migrate:fresh`: a row of `migrations` for a migration the app
// doesn't have, or the base schema's tables without the base migration. It reads from the writer: a replica may
// not have the other app's rows yet.
func foreignTables(ctx context.Context, own []db.Migration, tables []string) error {
	unread := func(err error) error {
		return fmt.Errorf("migrate:fresh drops every table of the database, and this app can't tell whether PHP's are among them (`migrate` makes a database that isn't there yet): %w", err)
	}
	ctx = db.Writer(ctx)
	schema := db.From(ctx).Schema()
	recorded, err := schema.HasTable(ctx, "migrations")
	if err != nil {
		return unread(err)
	}
	var ran []string
	if recorded {
		if ran, err = db.Select[string](ctx, "select migration from migrations order by id"); err != nil {
			return unread(err)
		}
	}
	var why []string
	others := slices.DeleteFunc(slices.Clone(ran), func(name string) bool {
		return slices.ContainsFunc(own, func(m db.Migration) bool { return m.Name == name })
	})
	if len(others) > 0 {
		why = append(why, fmt.Sprintf("`migrations` has %d this app doesn't have, such as `%s`", len(others), others[0]))
	}
	if len(own) > 0 && !slices.Contains(ran, own[0].Name) {
		for _, table := range tables {
			there, err := schema.HasTable(ctx, table)
			if err != nil {
				return unread(err)
			}
			if there {
				why = append(why, "the table `"+table+"` is there, and this app didn't make it")

				break
			}
		}
	}
	if len(why) == 0 {
		return nil
	}

	return fmt.Errorf("migrate:fresh would drop every table of this database, PHP's too, so it doesn't run: %s. `%s migrate --force` adds only the tables this app lacks", strings.Join(why, "; "), Program())
}
