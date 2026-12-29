package bootstrap_test

// The generated tenant-app's queued job against Laravel's and stancl/tenancy's own answers:
// crates/cognate-gen/tests/fixtures/tenant-jobs.json (tenant-jobs.php writes it) holds the notes of
// two tenants and of the central database after jobs sent in each of them, some of which fail.
// .github/scripts/go-tests.sh lays this file over tests/golden/tenant-app (overlay.json).

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"reflect"
	"regexp"
	"strconv"
	"strings"
	"testing"

	"github.com/brf-tech/cognate-laravel/go/bridge"
	laravel "go.laravel.com"
	"go.laravel.com/console"
	"go.laravel.com/db"
	"go.laravel.com/db/postgres"
	"go.laravel.com/queue"
	"go.laravel.com/redis"
	"go.laravel.com/web"

	"app/bootstrap"
	"app/bridgeapp"
	"app/handlers"
	"app/php"
)

const (
	fixtures = "../../../../../cognate-gen/tests/fixtures/"
	appKey   = "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="
	database = "cognate_tenant_jobs_go"
)

type rows struct{ Notes, Jobs, Failed string }

type tenantSetup struct {
	Create, Reset       []string
	Requests            []struct{ Tenant, Path string }
	Notes, Jobs, Failed string
}

type tenantCases struct {
	Requests []struct {
		Queue      string
		Statuses   []int
		Sent, Done rows
	}
	Undefined struct {
		Statuses []int
		Done     rows
	} `json:"undefined_redis"`
	Without []struct {
		Queue      string
		Sent, Done rows
	} `json:"without_bootstrapper"`
	Central []struct {
		Queue, End         string
		Inside, Sent, Done rows
	} `json:"central_transaction"`
	Before []struct {
		Queue, On, Transaction, End string
		Sent, Done                  rows
	} `json:"before_commit"`
	After []struct {
		Bootstrapper     bool
		Transaction, End string
		Inside, Done     rows
	} `json:"sync_after_commit"`
}

// tenantApp is the generated app over a database of its own, with the rows read on another connection.
type tenantApp struct {
	t     *testing.T
	app   *laravel.App
	rows  context.Context
	setup tenantSetup
	queue string
}

func read(t *testing.T, name string, into any) {
	t.Helper()
	text, err := os.ReadFile(fixtures + name)
	if err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal(text, into); err != nil {
		t.Fatal(err)
	}
}

func open(t *testing.T, address string) context.Context {
	t.Helper()
	conn, err := db.Open(db.Config{URL: address, MaxConnections: 2}, postgres.Driver)
	if err != nil {
		t.Fatal("open the test database")
	}
	t.Cleanup(func() { _ = conn.Close() })

	return conn.Context(t.Context())
}

// freshDatabase makes an empty database beside the one the tests are given, and its URL.
func freshDatabase(t *testing.T) string {
	t.Helper()
	given := os.Getenv("COGNATE_TEST_PG_URL")
	address, err := url.Parse(given)
	if given == "" || err != nil {
		t.Fatal("COGNATE_TEST_PG_URL must name a PostgreSQL database")
	}
	admin := open(t, given)
	drop := "DROP DATABASE IF EXISTS " + database + " WITH (FORCE)"
	for _, sql := range []string{drop, "CREATE DATABASE " + database} {
		if _, err := db.Exec(admin, sql); err != nil {
			t.Fatalf("%s: %v", sql, err)
		}
	}
	t.Cleanup(func() {
		conn, err := db.Open(db.Config{URL: given, MaxConnections: 1}, postgres.Driver)
		if err != nil {
			t.Error("open the test database to drop the test's own")
			return
		}
		defer conn.Close()
		if _, err := db.Exec(conn.Context(context.Background()), drop); err != nil {
			t.Error(err)
		}
	})
	address.Path = "/" + database

	return address.String()
}

// tenantBridge stands in for the PHP app: it knows the two tenants, and signs its answers.
func tenantBridge(t *testing.T) string {
	key, err := bridge.DeriveKey(appKey)
	if err != nil {
		t.Fatal(err)
	}
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var asked map[string]string
		body, _ := io.ReadAll(r.Body)
		_ = json.Unmarshal(body, &asked)
		answer := `{"ok":true,"result":{"context":null}}`
		if id := asked["value"]; asked["by"] == "id" && (id == "north" || id == "south") {
			answer = `{"ok":true,"result":{"context":{"name":"tenant","id":"` + id + `","data":{"connection":"pgsql","schema":"tenant_` + id + `"}}}}`
		}
		w.Header().Set(bridge.HeaderSignature, key.Sign(bridge.ResponsePayload(r.Header.Get(bridge.HeaderNonce), http.StatusOK, []byte(answer))))
		_, _ = io.WriteString(w, answer)
	}))
	t.Cleanup(server.Close)

	return server.URL
}

// ownTables are the jobs tables a statement for PHP's names in the generated app.
func ownTables(sql string) string {
	return regexp.MustCompile(`\b(failed_)?jobs\b`).ReplaceAllString(sql, "cognate_go_${1}jobs")
}

// newTenantApp starts the app on a queue connection. on: the database connection of its jobs, which PHP
// needs, so that a tenant's jobs go to the central table.
func newTenantApp(t *testing.T, connection, on string) *tenantApp {
	t.Helper()
	a, err := startTenantApp(t, connection, on)
	if err != nil {
		t.Fatal(err)
	}
	if err := queue.CreateTables(a.app.Context(t.Context())); err != nil {
		t.Fatal(err)
	}

	return a
}

// startTenantApp is newTenantApp before its queue's tables, with the error that stops the start.
func startTenantApp(t *testing.T, connection, on string) (*tenantApp, error) {
	t.Helper()
	a := &tenantApp{t: t, queue: connection}
	read(t, "tenant-jobs-rows.json", &a.setup)
	address := freshDatabase(t)
	a.rows = open(t, address)
	a.run(a.setup.Create)
	for name, value := range map[string]string{
		"APP_ENV": "production", "APP_DEBUG": "false", "APP_BASE_PATH": t.TempDir(), "APP_KEY": appKey,
		"DATABASE_URL": address, "DB_CONNECTION": "pgsql", "CACHE_STORE": "memory", "SESSION_DRIVER": "memory",
		"QUEUE_CONNECTION": connection, "COGNATE_BRIDGE_URL": tenantBridge(t),
		"DB_QUEUE_CONNECTION": on,
		"REDIS_URL":           "", "REDIS_HOST": "127.0.0.1", "REDIS_PORT": redisPort(), "REDIS_PREFIX": "",
		"APP_NAME": "tenant jobs", "COGNATE_QUEUE_PREFIX": "",
	} {
		t.Setenv(name, value)
	}
	// PHP takes a blank one for no prefix, not for the app's name.
	if err := os.Unsetenv("REDIS_PREFIX"); err != nil {
		t.Fatal(err)
	}
	app, err := laravel.New(bootstrap.Options())
	if err != nil {
		return a, err
	}
	t.Cleanup(func() { _ = app.Close() })
	a.app = app

	return a, nil
}

// redisPort names a Redis server the redis cases may use.
func redisPort() string { return os.Getenv("COGNATE_TEST_REDIS_PORT") }

// redisJobs are the app's jobs waiting in Redis.
const redisJobs = "queues:{cognate_go_tenant_jobs-database_5b7653aca91a:notes}"

func (a *tenantApp) redis() (redis.Client, context.Context) {
	ctx := a.app.Context(a.t.Context())

	return redis.Connection(ctx, "cognate_queue_default"), ctx
}

func (a *tenantApp) reset() {
	a.t.Helper()
	a.run(a.setup.Reset)
	if a.queue == "redis" {
		client, ctx := a.redis()
		if err := client.Del(ctx, redisJobs).Err(); err != nil {
			a.t.Fatal(err)
		}
	}
}

func (a *tenantApp) run(all []string) {
	a.t.Helper()
	for _, sql := range all {
		if _, err := db.Exec(a.rows, ownTables(sql)); err != nil {
			a.t.Fatalf("%s: %v", sql, err)
		}
	}
}

func (a *tenantApp) seen() rows {
	a.t.Helper()
	text := func(sql string) string {
		value, err := db.SelectOne[string](a.rows, ownTables(sql))
		if err != nil {
			a.t.Fatalf("%s: %v", sql, err)
		}
		return value
	}

	jobs := text(a.setup.Jobs)
	if a.queue == "redis" {
		client, ctx := a.redis()
		waiting, err := client.LLen(ctx, redisJobs).Result()
		if err != nil || jobs != "0" {
			a.t.Fatalf("%s jobs in the table: %v", jobs, err)
		}
		jobs = strconv.FormatInt(waiting, 10)
	}

	return rows{text(a.setup.Notes), jobs, text(a.setup.Failed)}
}

// send sends the requests, and answers their statuses.
func (a *tenantApp) send() []int {
	var statuses []int
	for _, send := range a.setup.Requests {
		req := httptest.NewRequest(http.MethodPost, send.Path, nil)
		req.Header.Set("Accept", "application/json")
		if send.Tenant != "" {
			req.Header.Set("X-Access-Key", send.Tenant)
		}
		res := httptest.NewRecorder()
		a.app.ServeHTTP(res, req)
		statuses = append(statuses, res.Code)
	}

	return statuses
}

// work runs one worker until the queue is empty.
func (a *tenantApp) work() {
	a.t.Helper()
	var out strings.Builder
	err := a.app.Call(a.t.Context(), console.New(strings.NewReader(""), &out, &out), "queue:work", "--stop-when-empty", "--sleep=0")
	if err != nil {
		a.t.Fatalf("queue:work: %v\n%s", err, out.String())
	}
}

func TestQueuedJobsRunInTheirTenant(t *testing.T) {
	var cases tenantCases
	read(t, "tenant-jobs.json", &cases)
	if len(cases.Requests) != 3 || len(cases.Central) != 6 || len(cases.Before) != 27 {
		t.Fatalf("%d, %d and %d cases", len(cases.Requests), len(cases.Central), len(cases.Before))
	}
	for _, want := range cases.Requests {
		if want.Queue == "redis" && redisPort() == "" {
			t.Log("not checked on redis: no COGNATE_TEST_REDIS_PORT")
			continue
		}
		t.Run(want.Queue, func(t *testing.T) {
			a := newTenantApp(t, want.Queue, "pgsql")
			a.reset()
			statuses := a.send()
			if !reflect.DeepEqual(statuses, want.Statuses) {
				t.Errorf("statuses %v, PHP's %v", statuses, want.Statuses)
			}
			if got := a.seen(); got != want.Sent {
				t.Errorf("after the requests\ngot  %+v\nPHP  %+v", got, want.Sent)
			}
			if want.Queue != "sync" {
				a.work()
			}
			if got := a.seen(); got != want.Done {
				t.Errorf("after the worker\ngot  %+v\nPHP  %+v", got, want.Done)
			}
		})
	}
	// The app starts with a Redis connection PHP hasn't got; sending is the error.
	t.Run("an undefined Redis connection", func(t *testing.T) {
		t.Setenv("REDIS_QUEUE_CONNECTION", "nowhere")
		a := newTenantApp(t, "redis", "pgsql")
		// No server is asked for its jobs.
		a.queue = ""
		a.reset()
		if statuses := a.send(); !reflect.DeepEqual(statuses, cases.Undefined.Statuses) {
			t.Errorf("statuses %v, PHP's %v", statuses, cases.Undefined.Statuses)
		}
		if got := a.seen(); got != cases.Undefined.Done {
			t.Errorf("got  %+v\nPHP  %+v", got, cases.Undefined.Done)
		}
	})
	// An app without stancl's queue bootstrapper has jobs that name no tenant.
	if len(cases.Without) != 3 {
		t.Fatalf("%d cases without the bootstrapper", len(cases.Without))
	}
	for _, want := range cases.Without {
		if want.Queue == "redis" && redisPort() == "" {
			t.Log("not checked on redis: no COGNATE_TEST_REDIS_PORT")
			continue
		}
		t.Run("without the bootstrapper, "+want.Queue, func(t *testing.T) {
			a := newTenantApp(t, want.Queue, "pgsql")
			a.reset()
			r := web.NewRequest(httptest.NewRequest(http.MethodPost, "/", nil)).WithContext(a.app.Context(t.Context()))
			_, err := bridgeapp.RunIn(r, "south", func(r *web.Request) (struct{}, error) {
				return struct{}{}, php.Dispatch(r, handlers.JobMarkNoteSeen{NoteId: 1}, php.JobSend{At: "here"})
			})
			if err != nil {
				t.Fatal(err)
			}
			sent := a.seen()
			if want.Queue != "sync" {
				a.work()
			}
			if done := a.seen(); sent != want.Sent || done != want.Done {
				t.Errorf("got  %+v %+v\nPHP  %+v %+v", sent, done, want.Sent, want.Done)
			}
		})
	}
	for _, want := range cases.Central {
		if want.Queue == "redis" && redisPort() == "" {
			t.Log("not checked on redis: no COGNATE_TEST_REDIS_PORT")
			continue
		}
		t.Run("a central transaction, "+want.Queue+", "+want.End, func(t *testing.T) {
			a := newTenantApp(t, want.Queue, "pgsql")
			a.reset()
			stop := errors.New("rollback")
			ctx := a.app.Context(t.Context())
			r := web.NewRequest(httptest.NewRequest(http.MethodPost, "/", nil)).WithContext(ctx)
			var inside rows
			_, err := php.TransactionValue(r, func(ctx context.Context) (struct{}, error) {
				_, err := bridgeapp.RunIn(r.WithContext(ctx), "south", func(r *web.Request) (struct{}, error) {
					job := handlers.JobMarkNoteSeen{NoteId: 1, CognateTenant: bridgeapp.CurrentTenantKey(r)}

					return struct{}{}, php.Dispatch(r, job, php.JobSend{At: "here"})
				})
				inside = a.seen()
				if err == nil && want.End == "rollback" {
					err = stop
				}

				return struct{}{}, err
			})
			if err != nil && err != stop {
				t.Fatal(err)
			}
			sent := a.seen()
			if want.Queue != "sync" {
				a.work()
			}
			if done := a.seen(); inside != want.Inside || sent != want.Sent || done != want.Done {
				t.Errorf("got  %+v %+v %+v\nPHP  %+v %+v %+v", inside, sent, done, want.Inside, want.Sent, want.Done)
			}
		})
	}
}

// TestAQueryInsideACentralOneIsNotMovedThere: the value of a query on the central connection is
// read where PHP reads it. With one note in the tenant and two in the central database, `counted`
// is the central note 1 in PHP; a read this app would make in the central database too is a 501.
func TestAQueryInsideACentralOneIsNotMovedThere(t *testing.T) {
	a := newTenantApp(t, "sync", "pgsql")
	a.reset()
	a.run([]string{"DELETE FROM tenant_south.notes WHERE id = 2", "UPDATE public.notes SET title = 'central ' || id"})
	for _, want := range []struct {
		path   string
		status int
		title  string
	}{
		{"note-counts", http.StatusNotImplemented, ""},
		{"note-counts/apart", http.StatusNotImplemented, ""},
		{"notes/1/following", http.StatusOK, "central 2"},
	} {
		req := httptest.NewRequest(http.MethodGet, "/api/v1/"+want.path, nil)
		req.Header.Set("Accept", "application/json")
		req.Header.Set("X-Access-Key", "south")
		res := httptest.NewRecorder()
		a.app.ServeHTTP(res, req)
		var note struct{ Title string }
		_ = json.Unmarshal(res.Body.Bytes(), &note)
		if res.Code != want.status || note.Title != want.title {
			t.Errorf("%s answered %d with %q, want %d with %q", want.path, res.Code, note.Title, want.status, want.title)
		}
	}
}

// TestAJobThatCantBeSentStopsBeforeTheMiddlewareWrites: the route's middleware keeps the access key's
// last use, so the 501 of a queue without its table comes before it. A database connection the app
// hasn't got stops its start.
func TestAJobThatCantBeSentStopsBeforeTheMiddlewareWrites(t *testing.T) {
	a, err := startTenantApp(t, "database", "nowhere")
	if err == nil || !strings.Contains(err.Error(), "DB_QUEUE_CONNECTION") || !strings.Contains(err.Error(), `"nowhere"`) {
		t.Errorf("on an unknown connection the start gave: %v", err)
	}
	keysUsed := func() string {
		used, err := db.SelectOne[string](a.rows, "SELECT count(last_used_at)::text FROM tenant_south.access_keys")
		if err != nil {
			t.Fatal(err)
		}

		return used
	}
	if used := keysUsed(); used != "0" {
		t.Errorf("on an unknown connection: %s keys used", used)
	}
	send := func() (int, string) {
		req := httptest.NewRequest(http.MethodPost, "/api/v1/notes/1/seen", nil)
		req.Header.Set("Accept", "application/json")
		req.Header.Set("X-Access-Key", "south")
		res := httptest.NewRecorder()
		a.app.ServeHTTP(res, req)

		return res.Code, keysUsed()
	}
	a = newTenantApp(t, "database", "pgsql")
	a.reset()
	a.run([]string{"ALTER TABLE public.jobs RENAME TO jobs_away"})
	if status, used := send(); status != http.StatusNotImplemented || used != "0" {
		t.Errorf("without the table: status %d, %s keys used", status, used)
	}
	a.run([]string{"ALTER TABLE public.jobs_away RENAME TO cognate_go_jobs"})
	if status, used := send(); status != http.StatusNoContent || used != "1" {
		t.Errorf("with the table: status %d, %s keys used", status, used)
	}
}

// TestASyncJobWaitsForTheCommit of a transaction in its tenant, or of a central one around the tenant,
// which has ended by then.
func TestASyncJobWaitsForTheCommit(t *testing.T) {
	var cases tenantCases
	read(t, "tenant-jobs.json", &cases)
	if len(cases.After) != 8 {
		t.Fatalf("%d cases", len(cases.After))
	}
	stop := errors.New("rollback")
	for _, want := range cases.After {
		t.Run(fmt.Sprintf("bootstrapper %t, %s, %s", want.Bootstrapper, want.Transaction, want.End), func(t *testing.T) {
			a := newTenantApp(t, "sync", "pgsql")
			a.reset()
			send := func(r *web.Request) (struct{}, error) {
				job := handlers.JobMarkNoteSeen{NoteId: 1}
				if want.Bootstrapper {
					job.CognateTenant = bridgeapp.CurrentTenantKey(r)
				}

				return struct{}{}, php.Dispatch(r, job, php.JobSend{At: "here", AfterCommit: php.Ptr(true)})
			}
			around := want.Transaction == "around"
			var inside rows
			ended := func(r *web.Request) (struct{}, error) {
				return php.TransactionValue(r, func(ctx context.Context) (struct{}, error) {
					var err error
					if around {
						_, err = bridgeapp.RunIn(r.WithContext(ctx), "south", send)
					} else {
						_, err = send(r.WithContext(ctx))
					}
					inside = a.seen()
					if err == nil && want.End == "rollback" {
						err = stop
					}

					return struct{}{}, err
				})
			}
			r := web.NewRequest(httptest.NewRequest(http.MethodPost, "/", nil)).WithContext(a.app.Context(t.Context()))
			var err error
			if around {
				_, err = ended(r)
			} else {
				_, err = bridgeapp.RunIn(r, "south", ended)
			}
			if err != nil && err != stop {
				t.Fatal(err)
			}
			done := a.seen()
			if inside != want.Inside || done != want.Done {
				t.Errorf("got  %+v %+v\nPHP  %+v %+v", inside, done, want.Inside, want.Done)
			}
		})
	}
}

// TestJobsSentBeforeTheCommit sends the job in a transaction of the tenant, of the central database,
// and in a tenant around which the central one is open.
func TestJobsSentBeforeTheCommit(t *testing.T) {
	var cases tenantCases
	read(t, "tenant-jobs.json", &cases)
	stop := errors.New("rollback")
	// Before Laravel 13.30 a tenant's jobs without a connection of their own are on the central one,
	// which the generator then names (tests/generate.rs).
	var old tenantCases
	read(t, "tenant-jobs-12.json", &old)
	for _, want := range old.Before {
		if want.On == "" {
			want.On, want.Transaction = "pgsql", want.Transaction+" before 13.30"
			cases.Before = append(cases.Before, want)
		}
	}
	if len(cases.Before) != 36 {
		t.Fatalf("%d cases", len(cases.Before))
	}
	for _, want := range cases.Before {
		if want.Queue == "redis" && redisPort() == "" {
			t.Log("not checked on redis: no COGNATE_TEST_REDIS_PORT")
			continue
		}
		t.Run(strings.Join([]string{want.Queue, "on " + want.On, want.Transaction, want.End}, ", "), func(t *testing.T) {
			a := newTenantApp(t, want.Queue, want.On)
			a.reset()
			send := func(r *web.Request) (struct{}, error) {
				job := handlers.JobMarkNoteSeen{NoteId: 1, CognateTenant: bridgeapp.CurrentTenantKey(r)}

				return struct{}{}, php.Dispatch(r, job, php.JobSend{At: "here", AfterCommit: php.Ptr(false)})
			}
			body := send
			where, _, _ := strings.Cut(want.Transaction, " ")
			if where == "around" {
				body = func(r *web.Request) (struct{}, error) { return bridgeapp.RunIn(r, "south", send) }
			}
			ended := func(r *web.Request) (struct{}, error) {
				value, err := php.TransactionValue(r, func(ctx context.Context) (struct{}, error) {
					if want.End != "savepoint" {
						_, err := body(r.WithContext(ctx))
						if err == nil && want.End == "rollback" {
							err = stop
						}

						return struct{}{}, err
					}
					_, err := php.TransactionValue(ctx, func(ctx context.Context) (struct{}, error) {
						if _, err := body(r.WithContext(ctx)); err != nil {
							return struct{}{}, err
						}

						return struct{}{}, stop
					})
					if err == stop {
						err = nil
					}

					return struct{}{}, err
				})
				if err == stop {
					err = nil
				}

				return value, err
			}
			r := web.NewRequest(httptest.NewRequest(http.MethodPost, "/", nil)).WithContext(a.app.Context(t.Context()))
			var err error
			if where == "tenant" {
				_, err = bridgeapp.RunIn(r, "south", ended)
			} else {
				_, err = ended(r)
			}
			if err != nil {
				t.Fatal(err)
			}
			sent := a.seen()
			a.work()
			if done := a.seen(); sent != want.Sent || done != want.Done {
				t.Errorf("got  %+v %+v\nPHP  %+v %+v", sent, done, want.Sent, want.Done)
			}
		})
	}
}
