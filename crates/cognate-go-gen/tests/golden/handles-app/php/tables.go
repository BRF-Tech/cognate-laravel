package php

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"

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

// KeepTables stops `migrate:fresh` on a database that has something this app didn't make. The command
// is Laravel Go's, and drops every table of the database whoever made it. own are the app's
// migrations, the base one first, and tables that one's.
func KeepTables(app interface {
	Config() *config.Config
	Context(ctx context.Context) context.Context
}, own []db.Migration, tables []string,
) {
	args := os.Args[1:]
	if !slices.Contains(args, "migrate:fresh") {
		return
	}
	ctx := app.Context(context.Background())
	if name := databaseOption(args); name != "" {
		// Laravel Go itself refuses a name it doesn't know.
		if _, known := app.Config().Database.Connections[name]; !known {
			return
		}
		ctx = db.Connection(ctx, name)
	}
	if err := foreignTables(ctx, own, tables); err != nil {
		console.New(nil, os.Stdout, os.Stderr).Error(err.Error())
		os.Exit(1)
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
