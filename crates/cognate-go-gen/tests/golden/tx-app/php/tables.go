package php

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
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
	err := lockMigrate(ctx, command, app.Config().App.BasePath, connection, drivers)
	if err == nil && command == "migrate:fresh" {
		err = foreignTables(ctx, own, tables)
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
func lockMigrate(ctx context.Context, command, basePath string, connection config.Connection, drivers []db.Driver) error {
	if connection.URL == "" && connection.WriteURL == "" {
		return nil
	}
	noLock := func(err error) error {
		return fmt.Errorf("`%s` can't take its lock, so it doesn't run: %w", command, err)
	}
	conn, err := db.Open(db.Config{
		URL: connection.URL, WriteURL: connection.WriteURL, BasePath: basePath, MaxConnections: 1,
		TimePrecision: connection.TimePrecision, Init: connection.Init, Password: connection.Password,
	}, drivers...)
	if err != nil {
		return noLock(err)
	}
	lock := "select 1 from set_config('idle_in_transaction_session_timeout', '0', true), pg_advisory_xact_lock(27988512718550117)"
	switch conn.Dialect() {
	case db.Postgres:
	case db.MySQL, db.MariaDB:
		lock = "select get_lock(left(concat('cognate_migrate:', database()), 64), 86400)"
	default:
		return conn.Close()
	}
	tx, err := conn.Begin(ctx)
	if db.FailureOf(err) == db.MissingDatabase {
		// `migrate` makes it.
		return conn.Close()
	}
	if err != nil {
		return noLock(err)
	}
	if got, err := tx.SelectOne[int64](ctx, lock); err != nil {
		return noLock(err)
	} else if got != 1 {
		return errors.New("another `migrate` held the lock for a day")
	}
	// Without its connection the lock is another process's to take.
	go func() {
		for {
			time.Sleep(time.Second)
			asking, cancel := context.WithTimeout(ctx, 30*time.Second)
			_, err := tx.SelectOne[int64](asking, "select 1")
			cancel()
			if err != nil {
				fmt.Fprintf(os.Stderr, "`%s` lost its lock, so it stops: %v. Look at `migrate:status`, then run it again\n", command, err)
				os.Exit(1)
			}
		}
	}()

	return nil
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
// doesn't have, or the base schema's tables without the base migration.
func foreignTables(ctx context.Context, own []db.Migration, tables []string) error {
	unread := func(err error) error {
		return fmt.Errorf("migrate:fresh drops every table of the database, and this app can't tell whether PHP's are among them (`migrate` makes a database that isn't there yet): %w", err)
	}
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
