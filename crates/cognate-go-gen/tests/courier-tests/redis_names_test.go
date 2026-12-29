package php

import (
	"encoding/json"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"go.laravel.com/config"
)

// TestQueuedJobsKeepTheirRedisNamesApart reads redis-names.json (redis-names.php writes it): jobs PHP keeps
// under two keys have two names here, also where the prefix and the queue meet.
func TestQueuedJobsKeepTheirRedisNamesApart(t *testing.T) {
	text, err := os.ReadFile("../../../../../cognate-gen/tests/fixtures/redis-names.json")
	if err != nil {
		t.Fatal(err)
	}
	var php struct {
		Keys        []struct{ Prefix, Queue, Key string }
		Environment []struct {
			Set, Value *string
			From       string
		}
		Settings []struct {
			Name       string
			Value, Key *string
		}
	}
	if err := json.Unmarshal(text, &php); err != nil {
		t.Fatal(err)
	}
	t.Setenv("COGNATE_QUEUE_PREFIX", "")
	names := map[string]string{}
	for _, c := range php.Keys {
		name := redisNamespace(c.Prefix, c.Prefix) + c.Queue
		if other, ok := names[name]; ok && other != c.Key {
			t.Errorf("%q is PHP's %q and %q", name, other, c.Key)
		}
		names[name] = c.Key
	}
	if len(php.Keys) < 8 || len(php.Environment) != 7 || len(php.Settings) != 14 {
		t.Fatalf("%d keys, %d environments", len(php.Keys), len(php.Environment))
	}
	t.Setenv("APP_NAME", "My Shop")
	seen := map[string]bool{}
	for _, c := range php.Environment {
		t.Setenv("REDIS_PREFIX", "")
		if err := os.Unsetenv("REDIS_PREFIX"); err != nil {
			t.Fatal(err)
		}
		want := "cognate_go_My_Shop-database_"
		dir := t.TempDir()
		if c.Set != nil {
			if c.From == ".env" {
				if err := os.WriteFile(filepath.Join(dir, ".env"), []byte("REDIS_PREFIX="+*c.Set+"\n"), 0o600); err != nil {
					t.Fatal(err)
				}
			} else {
				t.Setenv("REDIS_PREFIX", *c.Set)
			}
			prefix := ""
			if c.Value != nil {
				prefix = *c.Value
			}
			want = redisNamespace(prefix, prefix)
		}
		env := config.ReadEnv(dir)
		if err := env.Export(); err != nil {
			t.Fatal(err)
		}
		name, unread := redisNames(env)
		if unread != "" || !strings.HasPrefix(name, want) {
			t.Errorf("%+v: %q %q, want %q", c, name, unread, want)
		}
		seen[name] = true
	}
	// A blank variable and `null` are one prefix, none.
	if len(seen) != 3 {
		t.Errorf("names %v", seen)
	}
	// A blank setting that PHP's client doesn't connect with is refused.
	for _, c := range php.Settings {
		t.Setenv("COGNATE_TEST_SETTING", "null")
		if c.Value != nil {
			t.Setenv("COGNATE_TEST_SETTING", *c.Value)
		}
		server := redisServer{host: redisSetting{text: "127.0.0.1"}, port: redisSetting{text: "6379"}, database: redisSetting{text: "0"}}
		*map[string]*redisSetting{
			"url": &server.url, "scheme": &server.scheme, "host": &server.host, "port": &server.port,
			"username": &server.username, "password": &server.password, "database": &server.database,
		}[c.Name] = redisSetting{env: "COGNATE_TEST_SETTING", text: "a default"}
		_, _, err := server.address(config.ReadEnv(t.TempDir()))
		// PHP has no scheme where it is null; here that is refused too.
		if refused := err != nil; refused != (c.Key == nil) && !(c.Name == "scheme" && c.Value == nil) {
			t.Errorf("%s: %v, PHP's %v", c.Name, err, c.Key)
		}
	}
}

// The Rust target gives the same names without the `go` (src/queue_redis.rs of a generated app), so that
// the two apps in front of one PHP app never take each other's jobs.
func TestQueuedJobsHaveRedisNamesOfTheirOwn(t *testing.T) {
	for prefix, want := range map[string]string{
		"shop/a_": "cognate_go_shop_a_0674ac9660c8:", "shop_a_": "cognate_go_shop_a_e4b82886e123:",
		"a_": "cognate_go_a_571fb0e30b4d:", "a_b_": "cognate_go_a_b_0d95fb310c00:",
		"ma\u011faza_": "cognate_go_ma_aza_444eadf3542a:", "magaza_": "cognate_go_magaza_f4fc17ad8c14:",
		"": "cognate_go__e3b0c44298fc:",
	} {
		if got := redisNamespace(prefix, prefix); got != want {
			t.Errorf("%q: %q, want %q", prefix, got, want)
		}
	}
	for own, plain := range map[string]bool{"shop:": true, "shop/": false, "{shop}": false, "a,b": false, "ma\u011faza_": false} {
		name, unread := redisNames(config.NewEnv(map[string]string{"COGNATE_QUEUE_PREFIX": own}))
		if plain && (name != own+"go:" || unread != "") || !plain && (name != "" || !strings.HasPrefix(unread, "COGNATE_QUEUE_PREFIX")) {
			t.Errorf("%q: %q, %q", own, name, unread)
		}
	}
}

// TestQueuedJobsHaveTablesOfAnyPrefix: the prefix as the Redis keys have it, with a character a table's name can't.
func TestQueuedJobsHaveTablesOfAnyPrefix(t *testing.T) {
	t.Setenv("COGNATE_QUEUE_PREFIX", "acme.shop:")
	env := config.ReadEnv(t.TempDir())
	cfg := config.FromEnv(env)
	QueueConfigured(cfg, env, "sqlite")
	got := []string{cfg.Queue.Connections["database"].Table, cfg.Queue.Failed.Table, cfg.Queue.Batches.Table, cfg.Queue.Batches.JobsTable}
	want := []string{"acme_shop_go_jobs", "acme_shop_go_failed_jobs", "acme_shop_go_job_batches", "acme_shop_go_job_batch_jobs"}
	if !slices.Equal(got, want) {
		t.Errorf("the tables are %q", got)
	}
	if name, unread := redisNames(env); name != "acme.shop:go:" || unread != "" {
		t.Errorf("the Redis keys start with %q, %q", name, unread)
	}
}
