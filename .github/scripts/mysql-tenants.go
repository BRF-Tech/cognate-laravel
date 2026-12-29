package bootstrap

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"slices"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/brf-tech/cognate-laravel/go/bridge"
	laravel "go.laravel.com"
	"go.laravel.com/console"
	"go.laravel.com/db"
	"go.laravel.com/web"

	"app/bridgeapp"
	"app/php"
)

// harborBridge stands in for PHP, which says where a tenant's data is.
func harborBridge(t *testing.T) string {
	key, err := bridge.DeriveKey(os.Getenv("APP_KEY"))
	if err != nil {
		t.Fatal("deriving the bridge's key")
	}
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var asked map[string]string
		body, _ := io.ReadAll(r.Body)
		send := func(answer string) {
			w.Header().Set(bridge.HeaderSignature, key.Sign(bridge.ResponsePayload(r.Header.Get(bridge.HeaderNonce), http.StatusOK, []byte(answer))))
			_, _ = io.WriteString(w, answer)
		}
		// A call answers the tenant it was made in.
		if strings.HasSuffix(r.URL.Path, "/call") {
			var call struct{ Context map[string]string }
			_ = json.Unmarshal(body, &call)
			send(`{"ok":true,"result":"` + call.Context["tenant"] + `"}`)

			return
		}
		_ = json.Unmarshal(body, &asked)
		id := asked["value"]
		data := `"database":"tenant_many_` + id + `","own_connection":false`
		switch id {
		case "1":
			data = `"database":"tenant_north","own_connection":false`
		case "2":
			data = `"database":"tenant-South1","own_connection":false`
		case "3":
			data = `"database":"tenant_gone","own_connection":false`
		case "4":
			data = `"database":"tenant_north","own_connection":true`
		case "5": // An older PHP package.
			data = `"database":"tenant_north"`
		}
		send(`{"ok":true,"result":{"context":{"name":"tenant","id":"` + id + `","data":{"driver":"mysql","connection":"mysql",` + data + `}}}}`)
	}))
	t.Cleanup(server.Close)

	return server.URL
}

// TestATenantsQueriesStayInItsDatabase has two tenants with a database each beside the central one,
// on a real server. Every database has barges with its own names, so a query in the wrong one shows.
func TestATenantsQueriesStayInItsDatabase(t *testing.T) {
	t.Setenv("COGNATE_BRIDGE_URL", harborBridge(t))
	t.Setenv("APP_BASE_PATH", t.TempDir())
	app, err := laravel.New(Options())
	if err != nil {
		t.Fatal(err)
	}
	defer app.Close()
	names := func(r *web.Request) (string, error) {
		return db.SelectOne[string](r, "SELECT CONCAT(DATABASE(), ':', GROUP_CONCAT(name ORDER BY id)) FROM barges")
	}
	backend := func(r *web.Request) (string, error) {
		return db.SelectOne[string](r, "SELECT CAST(CONNECTION_ID() AS CHAR)")
	}
	reads := func(r *web.Request, want string) {
		t.Helper()
		if got, err := names(r); err != nil || got != want {
			t.Errorf("read %q, %v; want %q", got, err, want)
		}
	}
	write := func(name string) func(*web.Request) (struct{}, error) {
		return func(r *web.Request) (struct{}, error) {
			_, err := db.Exec(r, "INSERT INTO barges (name) VALUES (?)", name)

			return struct{}{}, err
		}
	}
	r := web.NewRequest(httptest.NewRequest(http.MethodPost, "/", nil)).WithContext(app.Context(t.Context()))
	before := os.Getenv("DB_DATABASE") + ":north,south,gone"
	reads(r, before)
	// A tenant's connection has the central one's session, which isn't the framework's own.
	session := func(r *web.Request) (string, error) {
		return db.SelectOne[string](r, "SELECT CONCAT_WS(' ', @@SESSION.sql_mode, @@SESSION.collation_connection, @@SESSION.time_zone)")
	}
	central, err := session(r)
	if err != nil || !strings.HasSuffix(central, " utf8mb4_unicode_ci +03:00") || !strings.Contains(central, "STRICT_TRANS_TABLES") {
		t.Errorf("the central session is %q, %v", central, err)
	}
	if tenant, err := bridgeapp.RunIn(r, "1", session); err != nil || tenant != central {
		t.Errorf("a tenant's session is %q, %v; want %q", tenant, err, central)
	}
	stop := errors.New("stop")
	_, err = bridgeapp.RunIn(r, "1", func(r *web.Request) (struct{}, error) {
		reads(r, "tenant_north:n1")
		_, err := bridgeapp.RunIn(r, "2", func(r *web.Request) (struct{}, error) {
			reads(r, "tenant-South1:s1")
			_, err := write("s2")(r)
			if central, e := php.OnCentral(r, names); e != nil || central != before {
				t.Errorf("central() read %q, %v", central, e)
			}
			reads(r, "tenant-South1:s1,s2")

			return struct{}{}, err
		})
		if err != nil {
			return struct{}{}, err
		}
		if _, err := write("n2")(r); err != nil {
			return struct{}{}, err
		}
		reads(r, "tenant_north:n1,n2")
		// The inner tenant fails and the outer one goes on.
		_, err = bridgeapp.RunIn(r, "2", func(r *web.Request) (struct{}, error) {
			if _, err := write("s3")(r); err != nil {
				return struct{}{}, err
			}

			return struct{}{}, stop
		})
		if err != stop {
			t.Errorf("the inner tenant's error is %v", err)
		}
		if _, err := write("n3")(r); err != nil {
			return struct{}{}, err
		}
		reads(r, "tenant_north:n1,n2,n3")
		// So does a statement that fails.
		if _, err := bridgeapp.RunIn(r, "2", func(r *web.Request) (string, error) {
			return db.SelectOne[string](r, "SELECT nothing FROM barges")
		}); err == nil {
			t.Error("a statement on a missing column ran")
		}
		reads(r, "tenant_north:n1,n2,n3")

		return struct{}{}, nil
	})
	if err != nil {
		t.Fatal(err)
	}
	reads(r, before)

	// A database that isn't there: the write fails, and isn't made in the central one.
	for _, key := range []string{"3", "4", "5"} {
		_, err := bridgeapp.RunIn(r, key, write("lost"))
		if err == nil || key != "3" && !strings.Contains(err.Error(), "own_connection") {
			t.Errorf("tenant %s was written, or refused for another reason: %v", key, err)
		}
	}
	reads(r, before)

	// New physical connections go to the same places.
	where := map[string]string{"1": "tenant_north:n1,n2,n3", "2": "tenant-South1:s1,s2,s3"}
	old := map[string]string{}
	for key := range where {
		if old[key], err = bridgeapp.RunIn(r, key, backend); err != nil {
			t.Fatal(err)
		}
	}
	bridgeapp.ReconnectTenants()
	for key, want := range where {
		if id, err := bridgeapp.RunIn(r, key, backend); err != nil || id == old[key] {
			t.Errorf("tenant %s has the connection %q again, %v", key, id, err)
		}
		if got, err := bridgeapp.RunIn(r, key, names); err != nil || got != want {
			t.Errorf("tenant %s read %q, %v", key, got, err)
		}
	}

	// More tenants, one after another, than the server takes connections.
	_, err = bridgeapp.RunIn(r, "1", func(r *web.Request) (struct{}, error) {
		for id := 101; id <= 160; id++ {
			key := strconv.Itoa(id)
			if got, err := bridgeapp.RunIn(r, key, names); err != nil || got != "tenant_many_"+key+":m"+key {
				return struct{}{}, fmt.Errorf("tenant %s read %q: %w", key, got, err)
			}
		}
		reads(r, "tenant_north:n1,n2,n3")

		return struct{}{}, nil
	})
	if err != nil {
		t.Fatal(err)
	}

	// A tenant in use keeps its connection while others come and go in its transaction. Another
	// tenant's write there isn't part of the transaction, and the way back is.
	_, err = bridgeapp.RunIn(r, "1", func(r *web.Request) (struct{}, error) {
		own, err := backend(r)
		if err != nil {
			return struct{}{}, err
		}
		_, err = php.TransactionValue(r, func(ctx context.Context) (struct{}, error) {
			r := r.WithContext(ctx)
			if _, err := write("open")(r); err != nil {
				return struct{}{}, err
			}
			for id := 101; id <= 110; id++ {
				key := strconv.Itoa(id)
				if got, err := bridgeapp.RunIn(r, key, names); err != nil || got != "tenant_many_"+key+":m"+key {
					return struct{}{}, fmt.Errorf("tenant %s read %q: %w", key, got, err)
				}
			}
			_, err := bridgeapp.RunIn(r, "2", func(r *web.Request) (struct{}, error) {
				reads(r, "tenant-South1:s1,s2,s3")

				return write("apart")(r)
			})
			if err != nil {
				return struct{}{}, err
			}
			if central, err := php.OnCentral(r, names); err != nil || central != before {
				t.Errorf("central() read %q, %v", central, err)
			}
			if id, err := backend(r); err != nil || id != own {
				t.Errorf("the transaction went from the connection %s to %s, %v", own, id, err)
			}
			reads(r, "tenant_north:n1,n2,n3,open")

			return struct{}{}, stop
		})
		if !errors.Is(err, stop) {
			t.Errorf("the transaction's error is %v", err)
		}
		reads(r, "tenant_north:n1,n2,n3")

		return struct{}{}, nil
	})
	if err != nil {
		t.Fatal(err)
	}
	_, err = bridgeapp.RunIn(r, "2", func(r *web.Request) (struct{}, error) {
		reads(r, "tenant-South1:s1,s2,s3,apart")
		_, err := db.Exec(r, "DELETE FROM barges WHERE name = 'apart'")

		return struct{}{}, err
	})
	if err != nil {
		t.Fatal(err)
	}

	// central() leaves the tenant: its key, its database and the context of a bridge call. It is back
	// afterwards, also when the callback fails, and so is the one around another tenant's run().
	is := func(r *web.Request, key, place string) {
		t.Helper()
		got := ""
		if current := bridgeapp.CurrentTenantKey(r); current != nil {
			got = *current
		}
		if got != key || bridgeapp.TenancyInitialized(r) != (key != "") {
			t.Errorf("the tenant is %q, %t; want %q", got, bridgeapp.TenancyInitialized(r), key)
		}
		if called, err := bridgeapp.Client.Call(r, "Harbor", "tenant", nil, nil); err != nil || string(called) != `"`+key+`"` {
			t.Errorf("a bridge call was made in %s, %v; want %q", called, err, key)
		}
		reads(r, place)
	}
	const north, south = "tenant_north:n1,n2,n3", "tenant-South1:s1,s2,s3"
	is(r, "", before)
	_, err = bridgeapp.RunIn(r, "1", func(r *web.Request) (struct{}, error) {
		is(r, "1", north)
		for _, end := range []error{nil, stop} {
			_, err := bridgeapp.Central(r, func(r *web.Request) (struct{}, error) {
				is(r, "", before)
				_, err := bridgeapp.RunIn(r, "2", func(r *web.Request) (struct{}, error) {
					is(r, "2", south)

					return bridgeapp.Central(r, func(r *web.Request) (struct{}, error) {
						is(r, "", before)

						return struct{}{}, end
					})
				})
				is(r, "", before)

				return struct{}{}, err
			})
			if err != end {
				t.Errorf("central() ended with %v; want %v", err, end)
			}
			is(r, "1", north)
			if _, err := bridgeapp.RunIn(r, "2", func(r *web.Request) (struct{}, error) {
				is(r, "2", south)

				return struct{}{}, end
			}); err != end {
				t.Errorf("run() ended with %v; want %v", err, end)
			}
			is(r, "1", north)
		}

		return struct{}{}, nil
	})
	if err != nil {
		t.Fatal(err)
	}
	is(r, "", before)

	// In central() a transaction holds the central connection, and another tenant's code in it uses
	// that one for a central model.
	_, err = bridgeapp.RunIn(r, "1", func(r *web.Request) (struct{}, error) {
		return bridgeapp.Central(r, func(r *web.Request) (struct{}, error) {
			return php.TransactionValue(r, func(ctx context.Context) (struct{}, error) {
				if _, err := write("open")(r.WithContext(ctx)); err != nil {
					return struct{}{}, err
				}
				_, err := bridgeapp.RunIn(r.WithContext(ctx), "2", func(r *web.Request) (struct{}, error) {
					if got, err := php.OnCentral(r, names); err != nil || got != before+",open" {
						t.Errorf("another tenant in a central transaction read %q, %v; want %q", got, err, before+",open")
					}
					reads(r, "tenant-South1:s1,s2,s3")

					return php.OnCentral(r, write("lost"))
				})
				if err == nil {
					err = stop
				}

				return struct{}{}, err
			})
		})
	})
	if !errors.Is(err, stop) {
		t.Errorf("the central transaction's error is %v", err)
	}
	reads(r, before)
	if _, err := db.Exec(r, "DELETE FROM barges WHERE name = 'lost'"); err != nil {
		t.Fatal(err)
	}

	// Twice as many tenants at once as keep unused connections: queries with a pause between them,
	// a transaction that commits, and one that rolls back.
	var all sync.WaitGroup
	for id := 151; id <= 158; id++ {
		key := strconv.Itoa(id)
		place := "tenant_many_" + key + ":m" + key
		home := func(r *web.Request) error {
			got, err := db.SelectOne[string](r, "SELECT CONCAT(DATABASE(), ':', name) FROM barges WHERE id = 1")
			if err == nil && got != place {
				err = errors.New("read " + got)
			}

			return err
		}
		request := func(worker, round int) error {
			_, err := bridgeapp.RunIn(r, key, func(r *web.Request) (struct{}, error) {
				if err := home(r); err != nil {
					return struct{}{}, err
				}
				time.Sleep(time.Duration(round%4) * time.Millisecond)
				_, err := php.TransactionValue(r, func(ctx context.Context) (struct{}, error) {
					r := r.WithContext(ctx)
					if _, err := db.Exec(r, "INSERT INTO barges (id, name) VALUES (?, CONCAT('row of ', DATABASE()))", 10+worker*1000+round); err != nil {
						return struct{}{}, err
					}
					time.Sleep(3 * time.Millisecond)
					if err := home(r); err != nil {
						return struct{}{}, err
					}
					if round%2 == 1 {
						return struct{}{}, stop
					}

					return struct{}{}, nil
				})
				if err != nil && (round%2 == 0 || !errors.Is(err, stop)) {
					return struct{}{}, err
				}
				time.Sleep(time.Millisecond)

				return struct{}{}, home(r)
			})

			return err
		}
		for worker := range 2 {
			all.Go(func() {
				for round := range 20 {
					if err := request(worker, round); err != nil {
						t.Errorf("tenant %s: %v", key, err)
					}
				}
			})
		}
	}
	all.Wait()
	for id := 151; id <= 158; id++ {
		key := strconv.Itoa(id)
		rows, err := bridgeapp.RunIn(r, key, func(r *web.Request) (string, error) {
			rows, err := db.SelectOne[string](r, "SELECT CONCAT(COUNT(*), ' ', COUNT(DISTINCT name), ' ', MIN(name)) FROM barges WHERE id > 1")
			if err == nil {
				_, err = db.Exec(r, "DELETE FROM barges WHERE id > 1")
			}

			return rows, err
		})
		if want := "20 1 row of tenant_many_" + key; err != nil || rows != want {
			t.Errorf("tenant %s has %q, %v; want %q", key, rows, err, want)
		}
	}

	// Both tenants and the central database at once.
	for _, key := range []string{"1", "2", "", "2", "1"} {
		all.Go(func() {
			for range 40 {
				got, err := names(r)
				want := before
				if key != "" {
					got, err = bridgeapp.RunIn(r, key, names)
					want = where[key]
				}
				if err != nil || got != want {
					t.Errorf("tenant %q read %q, %v", key, got, err)
				}
			}
		})
	}
	all.Wait()

	// A middleware's tenant holds for its request alone.
	for _, want := range []struct {
		route  string
		harbor string
		status int
		names  []string
	}{
		{"harbor", "north", 200, []string{"n1", "n2", "n3"}},
		// A model on the central connection reads there, though the tenant has the table.
		{"quays", "north", 200, []string{"north", "south", "gone"}},
		{"quays", "south", 200, []string{"north", "south", "gone"}},
		{"quays", "", 401, nil},
		{"quayon", "north", 200, []string{"south"}},
		{"quayonwhere", "north", 200, []string{"south"}},
		{"harbor", "gone", 500, nil},
		{"harbor", "south", 200, []string{"s1", "s2", "s3"}},
		{"harbor", "nobody", 404, nil},
		{"harbor", "", 401, nil},
		{"harbor", "north", 200, []string{"n1", "n2", "n3"}},
	} {
		req := httptest.NewRequest(http.MethodPost, "/api/check/"+want.route, strings.NewReader(""))
		req.Header.Set("Accept", "application/json")
		if want.harbor != "" {
			req.Header.Set("X-Harbor", want.harbor)
		}
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		var rows []struct{ Name string }
		if res.Code == http.StatusOK {
			if err := json.Unmarshal(res.Body.Bytes(), &rows); err != nil {
				t.Fatal(err)
			}
		}
		var got []string
		for _, row := range rows {
			got = append(got, row.Name)
		}
		if res.Code != want.status || !slices.Equal(got, want.names) {
			t.Errorf("%s for %q answered %d %v; want %d %v", want.route, want.harbor, res.Code, got, want.status, want.names)
		}
	}

	// A write of a model on the central connection is made there, and stays when the tenant's
	// transaction is undone. One this app doesn't translate writes nowhere. Without a tenant both
	// are one connection, so its transaction takes both back.
	unchanged, tenant := "north,south,gone", "tenant_north:n1,n2,n3"
	for _, want := range []struct {
		route   string
		status  int
		central string
	}{
		// PHP reads the tenant's rows for the value of a central query: here they would be read
		// in the central database too.
		{"quaycount", 501, unchanged},
		{"quaygiven", 501, unchanged},
		{"quaynamed", 501, unchanged},
		{"quayset", 200, "north,set,gone"},
		{"quaydrop", 200, "north,gone"},
		{"quayfirst", 204, "north,south,gone,first"},
		{"quayupsert", 204, "north,renamed,gone"},
		{"quaygone", 204, "north,gone"},
		{"quayundone", 500, "north,kept,gone,too"},
		{"centralundone", 500, unchanged},
		{"quaymade", 501, unchanged},
		{"quayfilled", 501, unchanged},
		{"quaysaved", 501, unchanged},
		{"quayforced", 501, unchanged},
		{"quaydraft", 501, unchanged},
		{"quayread", 501, unchanged},
		// A write that names the central connection for a model that has none of its own.
		{"quaybarge", 204, unchanged + ",named"},
		{"quaybargenew", 204, unchanged + ",named"},
		{"quaybargeold", 204, unchanged},
		// No tenant is current in central().
		{"quayoutside", 204, unchanged},
		// PHP is still in no tenant in the catch, where it writes the central database.
		{"quaylost", 501, unchanged},
		{"quaylostnew", 501, unchanged},
		{"quaylostsave", 501, unchanged},
		{"quaylostdrop", 501, unchanged},
		{"quaycaught", 418, unchanged},
	} {
		req := httptest.NewRequest(http.MethodPost, "/api/check/"+want.route, strings.NewReader(""))
		req.Header.Set("Accept", "application/json")
		req.Header.Set("X-Harbor", "north")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		here, err := names(r)
		if err != nil {
			t.Fatal(err)
		}
		there, err := bridgeapp.RunIn(r, "1", names)
		if err != nil {
			t.Fatal(err)
		}
		if res.Code != want.status || here != os.Getenv("DB_DATABASE")+":"+want.central || there != tenant {
			t.Errorf("%s answered %d, with %q and %q; want %d, %q and %q", want.route, res.Code, here, there, want.status, want.central, tenant)
		}
		for _, query := range []string{"DELETE FROM barges", "INSERT INTO barges (id, name) VALUES (1, 'north'), (2, 'south'), (3, 'gone')"} {
			if _, err := db.Exec(r, query); err != nil {
				t.Fatal(err)
			}
		}
	}

	// The observer of such a model writes a row that names no connection: it is in the database that
	// was current, the tenant's here, and its transaction is the tenant's. Without a tenant, and in
	// central(), both are one database.
	observed := func(ctx context.Context, route, harbor string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(http.MethodPost, "/api/check/"+route, strings.NewReader("")).WithContext(ctx)
		req.Header.Set("Accept", "application/json")
		if harbor != "" {
			req.Header.Set("X-Harbor", harbor)
		}
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)

		return res
	}
	landed := func(route string, res *httptest.ResponseRecorder, status int, central, own string) {
		t.Helper()
		here, err := names(r)
		if err != nil {
			t.Fatal(err)
		}
		there, err := bridgeapp.RunIn(r, "1", names)
		if err != nil {
			t.Fatal(err)
		}
		if res.Code != status || here != os.Getenv("DB_DATABASE")+":"+central || there != tenant+own {
			t.Errorf("%s answered %d, with %q and %q; want %d, %q and %q: %s", route, res.Code, here, there, status, central, tenant+own, res.Body)
		}
		_, err = bridgeapp.RunIn(r, "1", func(r *web.Request) (struct{}, error) {
			_, err := db.Exec(r, "DELETE FROM barges WHERE name NOT IN ('n1', 'n2', 'n3')")

			return struct{}{}, err
		})
		if err != nil {
			t.Fatal(err)
		}
		for _, query := range []string{"DELETE FROM barges", "INSERT INTO barges (id, name) VALUES (1, 'north'), (2, 'south'), (3, 'gone')"} {
			if _, err := db.Exec(r, query); err != nil {
				t.Fatal(err)
			}
		}
	}
	// With a unique name the observer's own insert can fail as createOrFirst() expects its model's to:
	// PHP reads the model's row again, and has it unless a transaction took it back.
	unique := func(query string) {
		t.Helper()
		exec := func(r *web.Request) (struct{}, error) {
			_, err := db.Exec(r, query)

			return struct{}{}, err
		}
		_, own := bridgeapp.RunIn(r, "1", exec)
		if _, err := exec(r); err != nil || own != nil {
			t.Fatal(err, own)
		}
	}
	unique("ALTER TABLE barges ADD UNIQUE barges_name (name)")
	for _, want := range []struct {
		route, harbor string
		status        int
		// central is what the central database has, own what the tenant's has more.
		central, own string
	}{
		{"berthmade", "north", 204, unchanged + ",made", ",opened made"},
		{"berthchanged", "north", 204, "north,renamed,gone", ",changed renamed"},
		{"berthdouble", "north", 204, unchanged + ",double,beside", ",opened double"},
		{"berthclash", "north", 204, unchanged + ",clash", ""},
		{"berthrefused", "north", 500, unchanged + ",refused", ""},
		{"berthundone", "north", 500, unchanged + ",kept", ""},
		{"berthcentral", "north", 500, unchanged, ""},
		// This target has no save() of a model firstOrNew() gave.
		{"berthnew", "north", 501, unchanged, ""},
		{"berthsaved", "north", 501, unchanged, ""},
		{"homemade", "", 204, unchanged + ",made,opened made", ""},
		{"homechanged", "", 204, "north,renamed,gone,changed renamed", ""},
		{"homeundone", "", 500, unchanged, ""},
		{"homeclash", "", 204, unchanged + ",homeclash", ""},
		{"homeclashed", "", 500, unchanged, ""},
		{"homesaved", "", 501, unchanged, ""},
	} {
		landed(want.route, observed(t.Context(), want.route, want.harbor), want.status, want.central, want.own)
	}
	// The central database's transaction takes back the model's row and not the tenant's.
	for _, want := range []struct {
		route  string
		status int
		own    string
	}{
		{"berthmade", 204, ",opened made"},
		{"berthdouble", 204, ",opened double"},
		{"berthclash", 500, ""},
	} {
		var res *httptest.ResponseRecorder
		if err := php.Transaction(r, func(ctx context.Context) error {
			res = observed(ctx, want.route, "north")

			return stop
		}); !errors.Is(err, stop) {
			t.Errorf("%s: the central transaction's error is %v", want.route, err)
		}
		landed(want.route+" in a central transaction", res, want.status, unchanged, want.own)
	}
	unique("ALTER TABLE barges DROP INDEX barges_name")

	// A model that names the connection `mysql` stays in the central database: PHP's answers and the
	// rows of the three databases (mysql-own-connection/answers.json). What this target doesn't
	// translate with tenants answers 501 and writes nowhere, and so does `undone`, tenants or not:
	// its firstOrCreate() gives nothing beyond what it looks for.
	type buoys struct{ Central, North, South string }
	var recorded struct {
		Answers []struct {
			Harbor, Action, Body string
			Status               int
			Rows                 buoys
		}
	}
	text, err := os.ReadFile(os.Getenv("MYSQL_BUOYS"))
	if err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal(text, &recorded); err != nil || len(recorded.Answers) != 51 {
		t.Fatal(len(recorded.Answers), "recorded answers", err)
	}
	float := func(rows string) func(*web.Request) (string, error) {
		return func(r *web.Request) (string, error) {
			if _, err := db.Exec(r, "TRUNCATE buoys"); err != nil {
				return "", err
			}
			_, err := db.Exec(r, "INSERT INTO buoys VALUES "+rows)

			return "", err
		}
	}
	floating := func(r *web.Request) (string, error) {
		return db.SelectOne[string](r, "SELECT GROUP_CONCAT(CONCAT_WS(' ', id, name, buoy_id) ORDER BY id) FROM buoys")
	}
	each := func(central, north, south func(*web.Request) (string, error)) (rows buoys) {
		t.Helper()
		var errs [3]error
		rows.Central, errs[0] = central(r)
		rows.North, errs[1] = bridgeapp.RunIn(r, "1", north)
		rows.South, errs[2] = bridgeapp.RunIn(r, "2", south)
		if err := errors.Join(errs[:]...); err != nil {
			t.Fatal(err)
		}

		return rows
	}
	seed := buoys{"1 north,2 south 1,3 gone 1", "1 n1,2 n2 1", "1 s1"}
	for _, php := range recorded.Answers {
		each(float("(1, 'north', NULL), (2, 'south', 1), (3, 'gone', 1)"), float("(1, 'n1', NULL), (2, 'n2', 1)"), float("(1, 's1', NULL)"))
		place := "harbor"
		if php.Harbor == "" {
			place = "open"
		}
		req := httptest.NewRequest(http.MethodPost, "/api/buoys/"+place+"/"+php.Action, strings.NewReader(""))
		req.Header.Set("Accept", "application/json")
		if php.Harbor != "" {
			req.Header.Set("X-Harbor", php.Harbor)
		}
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		rows := each(floating, floating, floating)
		// The text of an error is another check's.
		same := res.Code == php.Status && rows == php.Rows && (res.Code != http.StatusOK || res.Body.String() == php.Body)
		if slices.Contains([]string{"made", "saved", "changed", "crossed", "undone"}, php.Action) {
			same = res.Code == http.StatusNotImplemented && rows == seed
		}
		if !same {
			t.Errorf("buoys %s for %q answered %d %s with %v; PHP: %d %s with %v", php.Action, php.Harbor, res.Code, res.Body, rows, php.Status, php.Body, php.Rows)
		}
	}

	// One worker: a tenant's job that fails, a central one, another tenant's, then one that a tenant's
	// request sent in central() and one it sent after that.
	for _, send := range []struct{ path, harbor string }{{"movefirst", "north"}, {"movethird", ""}, {"movesecond", "south"}, {"quaymove", "north"}} {
		req := httptest.NewRequest(http.MethodPost, "/api/check/"+send.path, strings.NewReader(""))
		req.Header.Set("Accept", "application/json")
		if send.harbor != "" {
			req.Header.Set("X-Harbor", send.harbor)
		}
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		if res.Code != http.StatusNoContent {
			t.Fatalf("%s answered %d %s", send.path, res.Code, res.Body)
		}
	}
	queued := func(want string) {
		t.Helper()
		got, err := db.SelectOne[string](r, "SELECT CONCAT((SELECT COUNT(*) FROM cognate_go_jobs), ' ', (SELECT COUNT(*) FROM cognate_go_failed_jobs))")
		if err != nil || got != want {
			t.Errorf("%q jobs wait and failed, %v; want %q", got, err, want)
		}
	}
	in := func(key, want string) {
		t.Helper()
		if got, err := bridgeapp.RunIn(r, key, names); err != nil || got != want {
			t.Errorf("tenant %s read %q, %v; want %q", key, got, err, want)
		}
	}
	queued("5 0")
	reads(r, before)
	in("1", "tenant_north:n1,n2,n3")
	in("2", "tenant-South1:s1,s2,s3")
	var out strings.Builder
	if err := app.Call(t.Context(), console.New(strings.NewReader(""), &out, &out), "queue:work", "--stop-when-empty", "--sleep=0"); err != nil {
		t.Fatalf("queue:work: %v\n%s", err, out.String())
	}
	queued("0 1")
	reads(r, os.Getenv("DB_DATABASE")+":north,moved,moved")
	in("1", "tenant_north:moved,stuck,moved")
	in("2", "tenant-South1:s1,moved,s3")
}

// TestAConnectionWithoutANameIsTheTenants asks the application without a setting that names the
// central connection (test-mysql.sh): PHP reads the current connection then, the tenant's
// (kept-columns/connections.php).
func TestAConnectionWithoutANameIsTheTenants(t *testing.T) {
	if os.Getenv("CLOCK_UNNAMED") == "" {
		t.Skip("asks the application of those settings")
	}
	t.Setenv("COGNATE_BRIDGE_URL", harborBridge(t))
	t.Setenv("APP_BASE_PATH", t.TempDir())
	app, err := laravel.New(Options())
	if err != nil {
		t.Fatal(err)
	}
	defer app.Close()
	for _, route := range []string{"quays", "quayset"} {
		req := httptest.NewRequest(http.MethodPost, "/api/check/"+route, strings.NewReader(""))
		req.Header.Set("Accept", "application/json")
		req.Header.Set("X-Harbor", "north")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		var rows []struct{ Name string }
		_ = json.Unmarshal(res.Body.Bytes(), &rows)
		tenants := route == "quays" && res.Code == http.StatusOK && len(rows) == 1 && rows[0].Name == "n1"
		if res.Code != http.StatusNotImplemented && !tenants {
			t.Errorf("%s answered %d %.600s", route, res.Code, res.Body)
		}
	}
	names := func(r *web.Request) (string, error) {
		return db.SelectOne[string](r, "SELECT CONCAT(DATABASE(), ':', GROUP_CONCAT(name ORDER BY id)) FROM barges")
	}
	r := web.NewRequest(httptest.NewRequest(http.MethodPost, "/", nil)).WithContext(app.Context(t.Context()))
	if got, err := names(r); err != nil || got != os.Getenv("DB_DATABASE")+":north,south,gone" {
		t.Errorf("the central database has %q, %v", got, err)
	}
	if got, err := bridgeapp.RunIn(r, "1", names); err != nil || got != "tenant_north:n1" {
		t.Errorf("the tenant has %q, %v", got, err)
	}
}
