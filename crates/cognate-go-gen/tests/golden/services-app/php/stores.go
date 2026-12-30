package php

import (
	"context"
	"errors"
	"fmt"
	"maps"
	"os"
	"slices"
	"strings"
	"sync"
	"sync/atomic"

	laravel "go.laravel.com"
	"go.laravel.com/cache"
	"go.laravel.com/config"
	"go.laravel.com/console"
	"go.laravel.com/middleware"
	"go.laravel.com/schema"
	"go.laravel.com/session"
)

// The tables of this app's own sessions and cache, beside PHP's `sessions`, `cache` and `cache_locks`.
const (
	sessionTable   = "cognate_go_sessions"
	cacheTable     = "cognate_go_cache"
	cacheLockTable = "cognate_go_cache_locks"
)

// Stores is what the app keeps in Laravel Go's own sessions and cache.
type Stores struct {
	// Sessions: the web routes have a session of this app's own. Where it is PHP's
	// (bridgeapp/websession.go), Laravel Go's lasts one request.
	Sessions bool
	// Queue: the workers keep their locks and signals in the cache.
	Queue bool
	// TextUsers: the key of the user model is text.
	TextUsers bool
}

// ownStores is the running app's, with what StartStores tells when it serves or works.
var ownStores struct {
	mu    sync.Mutex
	uses  Stores
	notes []string
}

// StoresConfigured points Laravel Go's own stores away from PHP's, whatever PHP's `.env` says. Laravel
// Go's `database` drivers use PHP's names (`sessions`, `cache`, `cache_locks`) for rows of another format:
// they hold times as timestamps where PHP has integers, so an insert fails or PHP can't read the row,
// and a clean-up may take PHP's rows for expired ones. SESSION_TABLE, SESSION_CONNECTION and the
// DB_CACHE_* settings are PHP's own, and aren't read here.
//
// A value this app has no driver for (PHP's `memcached`, `dynamodb`, `file` for the cache) doesn't stop
// the start: the sessions go to an encrypted cookie, and the cache to this app's own table. So does `redis`
// without a REDIS_URL: Laravel Go doesn't read PHP's REDIS_HOST, and would use another server. redis says
// that REDIS_URL names one.
func StoresConfigured(cfg *config.Config, redis bool, uses Stores) {
	var notes []string

	sessions := &cfg.Session
	sessions.Table = sessionTable
	kept := uses.Sessions
	switch driver := sessions.Driver; {
	case driver == "cookie" || driver == "memory":
		kept = true
	case driver == "database":
		sessions.Connection = ""
	case driver == "redis" && redis:
		// SESSION_CONNECTION may name one of PHP's, where Laravel Go refuses the start.
		if _, known := cfg.Redis.Connections[sessions.Connection]; !known {
			sessions.Connection = ""
		}
	case driver == "file":
	default:
		kept = false
		if uses.Sessions {
			notes = append(notes, "cognate: SESSION_DRIVER="+driver+" has no driver in this app, so it keeps its own sessions in an encrypted cookie. `database`, `file` and `cookie` have one, and `redis` with REDIS_URL set.")
		}
	}
	if !kept {
		sessions.Driver, sessions.Connection = "cookie", ""
	}

	store := &cfg.Cache
	store.Table, store.LockTable = cacheTable, cacheLockTable
	store.Connection, store.LockConnection = "", ""
	switch name := store.Store; {
	case name == "memory" || name == "discard":
	case name == "array":
		store.Store = "memory"
	case name == "null":
		store.Store = "discard"
	case !uses.Queue:
		// Nothing here uses Laravel Go's cache.
		store.Store = "memory"
	case name == "database" || name == "failover" || name == "redis" && redis:
	default:
		store.Store = "database"
		notes = append(notes, "cognate: CACHE_STORE="+name+" has no store in this app, so its queue keeps its locks and signals in `"+cacheTable+"`. `database` has one, and `redis` with REDIS_URL set. PHP's cache isn't changed.")
	}
	// Only the connections with names of this app's own stay (QueueConfigured). On another, `queue:work`
	// would take PHP's jobs, and `queue:clear` and `queue:flush` delete them.
	kinds := []string{"sync", "discard"}
	if uses.Queue {
		kinds = append(kinds, "database", "redis")
	}
	maps.DeleteFunc(cfg.Queue.Connections, func(_ string, conn config.QueueConnection) bool {
		return !slices.Contains(kinds, conn.Driver)
	})
	if !uses.Queue {
		// No job is sent, and Laravel Go refuses a default it doesn't know, such as PHP's `beanstalkd`.
		cfg.Queue.Default = "sync"
		cfg.Queue.Failed = config.FailedJobs{Discard: true, Table: "cognate_go_failed_jobs"}
		cfg.Queue.Batches = config.JobBatches{Table: "cognate_go_job_batches", JobsTable: "cognate_go_job_batch_jobs"}
	}

	ownStores.mu.Lock()
	defer ownStores.mu.Unlock()
	ownStores.uses, ownStores.notes = uses, append(ownStores.notes, notes...)
}

// PHPsCookie is the name of PHP's session cookie, as PHP said it when the app started or with the last session the
// bridge touched.
var PHPsCookie atomic.Pointer[string]

// CookieApart reports whether PHP has said that its session cookie has another name than this one. Until then this
// app sends none of its own, which would replace PHP's in the browser if that is the name.
func CookieApart(name string) bool {
	phps := PHPsCookie.Load()

	return phps != nil && *phps != name
}

// OwnSessionCookie is the name of this app's session cookie: COGNATE_SESSION_COOKIE as it is, or SESSION_COOKIE
// where it isn't PHP's name, which PHP's `.env` may set. A browser sends every app of a host all of its
// cookies, and the last answer replaces the one of a name. phps is `config('session.cookie')`, "" where
// php-facts doesn't have it. PHP makes its own name of APP_NAME, and that may be this app's too.
//
// now is the name PHP's cookie has now, "" where it isn't known (bridgeapp.PHPSessionCookie). It counts before phps.
func OwnSessionCookie(env *config.Env, phps, now string) string {
	PHPsCookie.Store(nil)
	if now != "" {
		PHPsCookie.Store(&now)
	}
	if name := env.String("COGNATE_SESSION_COOKIE", ""); name != "" {
		if name == now {
			env.Value("COGNATE_SESSION_COOKIE", "", func(string) (string, error) {
				return "", errors.New("is the name of PHP's session cookie too, and a browser keeps one cookie of a name")
			})
		}

		return name
	}
	set, appName := env.String("SESSION_COOKIE", ""), env.String("APP_NAME", "")+"session"
	choose := func(now string) string {
		if set != "" && set != phps && set != now {
			return set
		}
		own := "app_go_session"
		for likeName(phps, own) || likeName(appName, own) || likeName(now, own) {
			own += "_cognate"
		}

		return own
	}
	name, own := choose(""), choose(now)
	if name == own {
		return name
	}
	ownStores.mu.Lock()
	defer ownStores.mu.Unlock()
	ownStores.notes = append(ownStores.notes, "cognate: PHP's session cookie is `"+now+"` now, which is like this app's `"+name+"`, so this app's is `"+own+"`. php-facts read another name: run it again and generate again.")

	return own
}

// likeName: Laravel's versions write `App Go` in several ways, `app_go_session` and `app-go-session`.
func likeName(a, b string) bool {
	letters := func(name string) string {
		return strings.Map(func(r rune) rune {
			if r >= 'a' && r <= 'z' || r >= '0' && r <= '9' {
				return r
			}

			return -1
		}, strings.ToLower(name))
	}

	return letters(a) == letters(b)
}

// OwnSessionFiles keeps the sessions of SESSION_DRIVER=file in storage/framework/cognate_go_sessions: Laravel
// Go has PHP's directory for them, and deletes what it takes for expired there.
func OwnSessionFiles(m *laravel.Middleware, cfg *config.Config) {
	if cfg.Session.Driver != "file" {
		return
	}
	dir := cfg.App.StoragePath("framework", sessionTable)
	m.Replace(middleware.StartSession{Store: session.NewFileStore(dir, cfg.Session.Lifetime)})
}

// LogChannel gives Laravel Go a LOG_CHANNEL it has where PHP's `.env` names another: a new Laravel
// application's is `stack`, which stops the start. The process's environment counts before .env.
func LogChannel() {
	named := config.ReadEnv(config.Root()).String("LOG_CHANNEL")
	var known []string
	all := 0
	for name := range strings.SplitSeq(named, ",") {
		if name = strings.ToLower(strings.TrimSpace(name)); name == "" {
			continue
		}
		all++
		if slices.Contains([]string{"stderr", "stdout", "daily", "laravel-cloud-socket"}, name) {
			known = append(known, name)
		}
	}
	if len(known) == all {
		return
	}
	if len(known) == 0 {
		known = []string{"stderr"}
	}
	channels := strings.Join(known, ",")
	if err := os.Setenv("LOG_CHANNEL", channels); err != nil {
		return
	}
	ownStores.mu.Lock()
	defer ownStores.mu.Unlock()
	ownStores.notes = append(ownStores.notes, "cognate: LOG_CHANNEL="+named+" names a channel this app doesn't have, so it logs to "+channels+". It has `stderr`, `stdout` and `daily`.")
}

// StartStores stops the start where a table of this app's own that it would use isn't there, and a
// `cache:clear` that would take PHP's keys.
func StartStores(app interface {
	Config() *config.Config
	Context(ctx context.Context) context.Context
},
) {
	args := os.Args[1:]
	// `go test` runs its own program, whose flags start so.
	if len(args) > 0 && strings.HasPrefix(args[0], "-test.") {
		return
	}
	if err := storesReady(app.Context(context.Background()), app.Config(), args); err != nil {
		console.New(nil, os.Stdout, os.Stderr).Error(err.Error())
		os.Exit(1)
	}
}

func storesReady(ctx context.Context, cfg *config.Config, args []string) error {
	command := Command(args)
	if command == "cache:clear" {
		named := slices.DeleteFunc(slices.Clone(args), func(arg string) bool {
			return strings.HasPrefix(arg, "-") || arg == command
		})
		if len(named) == 0 {
			named = []string{cfg.Cache.Store}
		}
		for _, name := range named {
			if err := clears(cfg, name); err != nil {
				return err
			}
		}

		return nil
	}
	signals := slices.Contains([]string{"queue:work", "queue:restart", "queue:pause", "queue:continue"}, command)
	if command != "serve" && !signals {
		return nil
	}
	ownStores.mu.Lock()
	uses, notes := ownStores.uses, ownStores.notes
	ownStores.notes = nil
	ownStores.mu.Unlock()
	for _, note := range notes {
		fmt.Fprintln(os.Stderr, note)
	}
	what, table := "", ""
	switch {
	case signals && uses.Queue && inDatabase(cfg):
		what, table = "the queue's locks and signals (CACHE_STORE)", cacheTable
	case !signals && uses.Sessions && cfg.Session.Driver == "database":
		what, table = "its sessions (SESSION_DRIVER)", sessionTable
	default:
		return nil
	}
	there, err := schema.HasTable(ctx, table)
	if err != nil {
		return err
	}
	if there {
		return nil
	}

	return fmt.Errorf("this app keeps %s in a table of its own, `%s`, which isn't there. `%s migrate --force` makes it, and leaves PHP's tables as they are", what, table, Program())
}

// inDatabase reports whether the cache is in this app's own tables.
func inDatabase(cfg *config.Config) bool {
	return cfg.Cache.Store == "database" ||
		cfg.Cache.Store == "failover" && slices.Contains(cfg.Cache.FailoverStores, "database")
}

// clears refuses a `cache:clear` in Redis: Laravel Go empties that store with FLUSHDB, which has no idea
// whose keys those are.
func clears(cfg *config.Config, name string) error {
	if name != "redis" && (name != "failover" || !slices.Contains(cfg.Cache.FailoverStores, "redis")) {
		return nil
	}

	return fmt.Errorf("cache:clear would empty the whole Redis database of the cache store `%s`, PHP's keys and the queues in it too, so it doesn't run. This app's own cache keys start with `%s`: delete those", name, cfg.Cache.Prefix)
}

// CreateCacheTables is the migration of the cache's two tables, which StoresConfigured names.
func CreateCacheTables(ctx context.Context) error { return cache.CreateTables(ctx) }

// CreateSessionsTable is the migration of the sessions' table.
func CreateSessionsTable(ctx context.Context) error {
	ownStores.mu.Lock()
	text := ownStores.uses.TextUsers
	ownStores.mu.Unlock()
	if !text {
		return session.CreateTable(ctx)
	}

	return schema.Create(ctx, sessionTable, func(table *schema.Blueprint) {
		table.String("id").Primary()
		table.String("user_id").Nullable().Index()
		table.String("ip_address").Length(45).Nullable()
		table.Text("user_agent").Nullable()
		table.LongText("payload")
		table.Timestamp("last_activity").Index()
	})
}
