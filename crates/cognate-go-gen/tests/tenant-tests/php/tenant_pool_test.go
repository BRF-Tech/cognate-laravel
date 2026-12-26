package php_test

import (
	"context"
	"crypto/rand"
	"database/sql"
	"encoding/hex"
	"net/http"
	"net/http/httptest"
	"os"
	"testing"

	"app/bootstrap"
	"app/bridgeapp"
	"app/php"
	laravel "go.laravel.com"
	"go.laravel.com/config"
	"go.laravel.com/db"
	"go.laravel.com/db/postgres"
	"go.laravel.com/web"
)

// Use the middleware installed by the generated application. Supplying a
// callback in this test would miss a generator that forgot to wire it.
func installedReplay(t *testing.T) php.Replay {
	t.Helper()
	var stack laravel.Middleware
	bootstrap.Options().Middleware(&stack, &config.Config{})
	for _, item := range stack.Global {
		if replay, ok := item.(php.Replay); ok {
			return replay
		}
	}
	t.Fatal("no replay middleware in the generated stack")
	return php.Replay{}
}

func backend(t *testing.T, q interface {
	QueryRowContext(context.Context, string, ...any) *sql.Row
}, schema string) int {
	t.Helper()
	var name string
	var pid int
	err := q.QueryRowContext(t.Context(), "SELECT current_schema(), pg_backend_pid()").Scan(&name, &pid)
	if err != nil || name != schema || pid <= 0 {
		t.Fatalf("expected a live connection in %s", schema)
	}
	return pid
}

func poolState(t *testing.T, pool *sql.DB, idle, active int) {
	t.Helper()
	s := pool.Stats()
	if s.Idle != idle || s.InUse != active || s.MaxOpenConnections != 3 {
		t.Fatalf("pool has %d idle, %d active, limit %d; want %d, %d, 3", s.Idle, s.InUse, s.MaxOpenConnections, idle, active)
	}
}

// Use built-in PostgreSQL schemas so the test needs no DDL or application data.
func TestTenantReplayReconnect(t *testing.T) {
	url := os.Getenv("COGNATE_TEST_PG_URL")
	if url == "" {
		t.Fatal("a direct PostgreSQL test connection is required")
	}
	t.Setenv("APP_ENV", "testing")
	t.Setenv("COGNATE_DIFF_REPLAY", "0")
	central, err := db.Open(db.Config{
		URL: url, MaxConnections: 3, Init: []string{"SET search_path TO public"},
	}, postgres.Driver)
	if err != nil {
		t.Fatal("open central pool")
	}
	defer central.Close()
	open := bridgeapp.TenantPoolsForTest(t, url)
	pools := map[string]*sql.DB{"public": central.Pool()}
	for _, schema := range []string{"pg_catalog", "information_schema"} {
		conn, err := open(schema)
		if err != nil {
			t.Fatal("open tenant pool")
		}
		pools[schema] = conn.Pool()
	}
	pids := map[string]int{}
	for schema, pool := range pools {
		pids[schema] = backend(t, pool, schema)
		poolState(t, pool, 1, 0)
	}

	var raw [32]byte
	rand.Read(raw[:])
	token := hex.EncodeToString(raw[:])
	request := func(value, mark string) *web.Request {
		h := httptest.NewRequest(http.MethodGet, "/", nil)
		h.RemoteAddr = "127.0.0.1:1234"
		h.Header.Set("X-Cognate-Replay-Token", value)
		if mark != "" {
			h.Header.Set("X-Cognate-Replay-Reconnect", mark)
		}
		return web.NewRequest(h).WithContext(central.Context(t.Context()))
	}
	dispatch := func(m php.Replay, r *web.Request, want int, check func()) {
		t.Helper()
		calls := 0
		response := m.Handle(r, func(*web.Request) *web.Response {
			calls++
			check()
			return &web.Response{Status: http.StatusNoContent}
		})
		if response.Status != want || (want == http.StatusNoContent && calls != 1) || (want == http.StatusForbidden && calls != 0) {
			t.Fatalf("replay returned %d and called next %d times", response.Status, calls)
		}
	}
	unchanged := func() {
		t.Helper()
		for schema, pool := range pools {
			poolState(t, pool, 1, 0)
			if backend(t, pool, schema) != pids[schema] {
				t.Fatalf("unexpected reconnect in %s", schema)
			}
		}
	}

	dispatch(installedReplay(t), request(token, "1"), http.StatusNoContent, unchanged)
	t.Setenv("COGNATE_DIFF_REPLAY", "1")
	php.EnableReplayForPoolTest(t, token)
	replay := installedReplay(t)
	dispatch(replay, request(token, ""), http.StatusNoContent, unchanged)
	dispatch(replay, request(token, "0"), http.StatusNoContent, unchanged)
	raw[0] ^= 1
	dispatch(replay, request(hex.EncodeToString(raw[:]), "1"), http.StatusForbidden, unchanged)
	unchanged()
	forwarded := request(token, "1")
	forwarded.Header.Set("X-Forwarded-For", "192.0.2.1")
	dispatch(replay, forwarded, http.StatusForbidden, unchanged)
	unchanged()

	// Observe the drain before the first downstream query. The same pool
	// handles must now open fresh sessions in the original schemas.
	dispatch(replay, request(token, "1"), http.StatusNoContent, func() {
		for schema, pool := range pools {
			poolState(t, pool, 0, 0)
			if schema != "public" {
				conn, err := open(schema)
				if err != nil || conn.Pool() != pool {
					t.Fatal("replaced a cached tenant pool")
				}
			}
			pid := backend(t, pool, schema)
			if pid == pids[schema] {
				t.Fatalf("reused a stale backend in %s", schema)
			}
			pids[schema] = pid
		}
	})
	unchanged()

	// Hold one connection while a second becomes idle in the same pool.
	// Only the idle connection can be discarded. After release all three
	// slots must be reusable at the tenant's configured idle limit.
	pool := pools["pg_catalog"]
	held, err := pool.Conn(t.Context())
	if err != nil {
		t.Fatal("reserve tenant connection")
	}
	defer func() {
		if held != nil {
			held.Close()
		}
	}()
	active := backend(t, held, "pg_catalog")
	idle := backend(t, pool, "pg_catalog")
	poolState(t, pool, 1, 1)
	dispatch(replay, request(token, "1"), http.StatusNoContent, func() {
		poolState(t, pool, 0, 1)
		if backend(t, held, "pg_catalog") != active || backend(t, pool, "pg_catalog") == idle {
			t.Fatal("unexpected session after reconnect")
		}
	})
	if held.Close() != nil {
		t.Fatal("release tenant connection")
	}
	held = nil
	poolState(t, pool, 2, 0)
	func() {
		for range 3 {
			conn, err := pool.Conn(t.Context())
			if err != nil {
				t.Fatal("reserve all tenant connections")
			}
			defer conn.Close()
		}
		poolState(t, pool, 0, 3)
	}()
	poolState(t, pool, 3, 0)

	// A third tenant's first lookup races the traversal of the cache.
	// The central writer uses public but is not in the tenant map.
	start := make(chan struct{})
	opened := make(chan *db.DB, 1)
	done := make(chan struct{})
	go func() {
		defer close(done)
		<-start
		conn, err := open("public")
		if err != nil {
			t.Error("concurrent tenant lookup failed")
		}
		opened <- conn
	}()
	close(start)
	defer func() { <-done }()
	dispatch(replay, request(token, "1"), http.StatusNoContent, func() {
		poolState(t, pool, 0, 0)
	})
	third := <-opened
	if third == nil || third.Pool() == central.Pool() {
		t.Fatal("expected a separate tenant pool")
	}
	backend(t, third.Pool(), "public")
	dispatch(replay, request(token, "1"), http.StatusNoContent, func() {
		poolState(t, third.Pool(), 0, 0)
	})
}

// TestOnlyRecentTenantsKeepConnections: the server's limit counts every tenant's connections. The
// path of a new connection may name a schema that isn't there.
func TestOnlyRecentTenantsKeepConnections(t *testing.T) {
	url := os.Getenv("COGNATE_TEST_PG_URL")
	if url == "" {
		t.Fatal("a direct PostgreSQL test connection is required")
	}
	open := bridgeapp.TenantPoolsForTest(t, url)
	query := func(schema string) *sql.DB {
		t.Helper()
		conn, err := open(schema)
		if err != nil {
			t.Fatal("open tenant pool")
		}
		if err := conn.Pool().PingContext(t.Context()); err != nil {
			t.Fatal("connect a tenant")
		}
		return conn.Pool()
	}
	busy := query("tenant_busy")
	held, err := busy.Conn(t.Context())
	if err != nil {
		t.Fatal("hold a connection")
	}
	var pools []*sql.DB
	for _, schema := range []string{"tenant_a", "tenant_b", "tenant_c", "tenant_d", "tenant_e"} {
		pools = append(pools, query(schema))
	}
	for i, idle := range []int{0, 1, 1, 1, 1} {
		poolState(t, pools[i], idle, 0)
	}
	// A connection in use stays, and the tenant opens others when it is asked for again.
	poolState(t, busy, 0, 1)
	if err := held.PingContext(t.Context()); err != nil {
		t.Fatal("the busy tenant lost its connection")
	}
	held.Close()
	query("tenant_a")
	poolState(t, pools[0], 1, 0)
	poolState(t, pools[1], 0, 0)
}
