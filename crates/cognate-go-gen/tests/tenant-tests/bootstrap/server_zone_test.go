package bootstrap_test

import (
	"fmt"
	"net/url"
	"strconv"
	"strings"
	"testing"

	laravel "go.laravel.com"
	"go.laravel.com/db"

	"app/bootstrap"
	"app/bridgeapp"
)

// TestAnotherZoneOfTheServerStopsTheApp: PHP's PostgreSQL session keeps the zone of the server, the
// database or the role when config/database.php names none, and the generated app's is in UTC.
func TestAnotherZoneOfTheServerStopsTheApp(t *testing.T) {
	address, err := url.Parse(freshDatabase(t))
	if err != nil {
		t.Fatal(err)
	}
	rows := open(t, address.String())
	for name, value := range map[string]string{
		"APP_ENV": "production", "APP_DEBUG": "false", "APP_BASE_PATH": t.TempDir(), "APP_KEY": appKey,
		"DB_CONNECTION": "pgsql", "CACHE_STORE": "memory", "SESSION_DRIVER": "memory",
		"QUEUE_CONNECTION": "sync", "COGNATE_BRIDGE_URL": tenantBridge(t),
		"DB_QUEUE_CONNECTION": "pgsql", "REDIS_URL": "", "COGNATE_QUEUE_PREFIX": "",
	} {
		t.Setenv(name, value)
	}
	// A process asks each address once, so every start here has its own.
	starts := 0
	named := func() string {
		starts++
		own, query := *address, address.Query()
		query.Set("application_name", "start"+strconv.Itoa(starts))
		own.RawQuery = query.Encode()

		return own.String()
	}
	start := func(at string) (app *laravel.App, stopped error) {
		t.Helper()
		t.Setenv("DATABASE_URL", at)
		defer func() {
			if why := recover(); why != nil {
				stopped = fmt.Errorf("%v", why)
			}
		}()

		return laravel.New(bootstrap.Options())
	}
	onDatabase := "ALTER DATABASE " + database
	onRole := "ALTER ROLE CURRENT_USER IN DATABASE " + database
	set := func(of, zone string) {
		t.Helper()
		if _, err := db.Exec(rows, of+" SET timezone TO '"+zone+"'"); err != nil {
			t.Fatal(err)
		}
	}
	for _, c := range []struct {
		of, zone string
		stops    bool
	}{
		{onDatabase, "Europe/Istanbul", true},
		{onDatabase, "UTC", false},
		{onDatabase, "GMT", false},
		{onRole, "Asia/Tokyo", true},
		{onRole, "Etc/UTC", false},
	} {
		set(c.of, c.zone)
		app, err := start(named())
		if c.stops {
			if err == nil || !strings.Contains(err.Error(), c.zone) || !strings.Contains(err.Error(), "'timezone' => 'UTC'") {
				t.Errorf("%s, %s: the app started, or said %v", c.of, c.zone, err)
			}
			if app != nil {
				_ = app.Close()
			}
			continue
		}
		if err != nil {
			t.Fatalf("%s, %s: %v", c.of, c.zone, err)
		}
		if zone, err := db.SelectOne[string](app.Context(t.Context()), "SELECT current_setting('TimeZone')"); err != nil || zone != "UTC" {
			t.Errorf("%s, %s: the session is in %q, %v", c.of, c.zone, zone, err)
		}
		_ = app.Close()
	}

	// A connection to a server the start didn't reach asks first, and so does a tenant's.
	away, err := start("postgresql://nobody@127.0.0.1:1/none?sslmode=disable")
	if err != nil {
		t.Fatalf("a server that is away stopped the start: %v", err)
	}
	_ = away.Close()
	set(onRole, "Europe/Istanbul")
	tenant, err := bridgeapp.TenantPoolsForTest(t, named())("tenant_north")
	if err != nil {
		t.Fatal(err)
	}
	if err := tenant.Pool().PingContext(t.Context()); err == nil || !strings.Contains(err.Error(), "Europe/Istanbul") {
		t.Errorf("a tenant's connection opened, or said %v", err)
	}
}
