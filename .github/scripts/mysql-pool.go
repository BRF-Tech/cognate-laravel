package bootstrap

import (
	"context"
	"database/sql"
	"os"
	"testing"
	"time"

	"go.laravel.com/config"
	"go.laravel.com/db"
	"go.laravel.com/db/mysql"
)

func TestMySQLPoolAndReconnect(t *testing.T) {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	for _, tc := range []struct{ zone, expected string }{{"", "+03:00"}, {"-05:30", "-05:30"}} {
		vars := make(map[string]string)
		for _, name := range []string{"DB_HOST", "DB_PORT", "DB_USERNAME", "DB_DATABASE", "DB_PASSWORD", "DB_CONNECTION", "APP_KEY", "COGNATE_BRIDGE_URL"} {
			vars[name] = os.Getenv(name)
		}
		if tc.zone != "" {
			vars["DB_TIMEZONE"] = tc.zone
		}
		var cfg config.Config
		configure(&cfg, config.NewEnv(vars))
		pool, _, err := mysql.Driver.Open(db.Config{URL: cfg.Database.URL, Init: cfg.Database.Init})
		if err != nil {
			t.Fatal("opening MySQL")
		}
		defer pool.Close()
		pool.SetMaxIdleConns(0)
		seen := make(map[uint64]bool)
		for range 2 {
			var held []*sql.Conn
			for range 2 {
				c, err := pool.Conn(ctx)
				if err != nil {
					t.Fatal("MySQL connection failed")
				}
				held = append(held, c)
				var id uint64
				var zone string
				if err := c.QueryRowContext(ctx, "SELECT CONNECTION_ID(), @@session.time_zone").Scan(&id, &zone); err != nil {
					t.Fatal("reading MySQL session")
				}
				if seen[id] {
					t.Fatal("expected a new physical connection")
				}
				seen[id] = true
				if zone != tc.expected {
					t.Fatalf("session timezone %q, want %q", zone, tc.expected)
				}
			}
			for _, c := range held {
				_ = c.Close()
			}
		}
	}
}
