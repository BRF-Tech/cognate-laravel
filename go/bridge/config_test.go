package bridge

import (
	"reflect"
	"testing"
	"time"

	"go.laravel.com/config"
)

func TestTheEnvironmentOverridesTheDefaults(t *testing.T) {
	if got := ConfigFrom(config.NewEnv(map[string]string{})); !reflect.DeepEqual(got, DefaultConfig("")) {
		t.Errorf("an empty environment: %+v", got)
	}

	cfg := ConfigFrom(config.NewEnv(map[string]string{
		"COGNATE_BRIDGE_URL":                     "http://127.0.0.1:8000",
		"COGNATE_BRIDGE_PREFIX":                  "/bridge/",
		"COGNATE_BRIDGE_HOST":                    "php.internal",
		"COGNATE_BRIDGE_TIMEOUT":                 "2.5",
		"COGNATE_BRIDGE_QUEUE_TIMEOUT":           "nonsense",
		"COGNATE_BRIDGE_MAX_CONCURRENCY":         "0",
		"COGNATE_BRIDGE_RETRIES":                 "0",
		"COGNATE_BRIDGE_MAX_RESPONSE":            "1024",
		"COGNATE_BRIDGE_SESSION_COOKIE":          "php_session",
		"COGNATE_BRIDGE_GUARD":                   "admin",
		"COGNATE_BRIDGE_POOL":                    "false",
		"COGNATE_BRIDGE_POOL_IDLE_TIMEOUT":       "3",
		"COGNATE_BRIDGE_FORWARD":                 "/admin/, livewire,,/a/../b, /$, /x{y}",
		"COGNATE_BRIDGE_FORWARD_MAX_BODY":        "4096",
		"COGNATE_BRIDGE_FORWARD_MAX_CONCURRENCY": "4",
	}))

	want := Config{
		URL:                   "http://127.0.0.1:8000",
		Prefix:                "bridge",
		Host:                  "php.internal",
		Timeout:               2500 * time.Millisecond,
		QueueTimeout:          5 * time.Second,
		MaxConcurrency:        8,
		Retries:               0,
		MaxResponse:           1024,
		SessionCookie:         "php_session",
		Guard:                 "admin",
		Pool:                  false,
		PoolIdleTimeout:       3 * time.Second,
		Forward:               []string{"/admin", "/livewire", "/$"},
		ForwardMaxBody:        4096,
		ForwardMaxConcurrency: 4,
	}
	if !reflect.DeepEqual(cfg, want) {
		t.Errorf("got  %+v\nwant %+v", cfg, want)
	}
}

func TestTheLivewireTokenIsExpandedWithTheAppKey(t *testing.T) {
	cfg := ConfigFrom(config.NewEnv(map[string]string{
		"APP_KEY":                testAppKey,
		"COGNATE_BRIDGE_FORWARD": "/panel,{livewire}",
	}))

	want := []string{"/panel", Livewire(testAppKey)}
	if !reflect.DeepEqual(cfg.Forward, want) {
		t.Errorf("forward %v, want %v", cfg.Forward, want)
	}
	prefix := Livewire(testAppKey)
	if len(prefix) != len("/livewire-")+8 || prefix == Livewire(otherAppKey) {
		t.Errorf("Livewire prefix %s", prefix)
	}
}

func TestForwardedPrefixesMatchWholeSegments(t *testing.T) {
	cfg := DefaultConfig("")
	cfg.Forward = ParsePrefixes("/admin, /livewire/", "")

	for path, want := range map[string]bool{
		"/admin":           true,
		"/admin/users/1":   true,
		"/livewire/update": true,
		"/administrator":   false,
		"/":                false,
		"/adm":             false,
	} {
		if got := cfg.Forwards(path); got != want {
			t.Errorf("%s: %v", path, got)
		}
	}
	if (Config{}).Forwards("/admin") {
		t.Error("nothing is forwarded by default")
	}

	everything := Config{Forward: []string{"/"}}
	if !everything.Forwards("/anything") || !everything.Forwards("/") {
		t.Error("/ forwards every path")
	}

	exact := Config{Forward: ParsePrefixes("/$, /home$", "")}
	for path, want := range map[string]bool{"/": true, "/home": true, "/home/x": false, "/anything": false, "/homepage": false} {
		if got := exact.Forwards(path); got != want {
			t.Errorf("exact %s: %v", path, got)
		}
	}
}

func TestForwardingAddsToTheSetting(t *testing.T) {
	set := make([]string, 1, 4)
	set[0] = "/admin"
	cfg := Config{Forward: set}
	got := cfg.Forwarding(testAppKey, "{livewire}", "/legacy/posts$", "/admin")
	if want := []string{"/admin", Livewire(testAppKey), "/legacy/posts$", "/admin"}; !reflect.DeepEqual(got.Forward, want) {
		t.Errorf("forward %v, want %v", got.Forward, want)
	}
	if other := cfg.Forwarding(testAppKey, "/other"); !got.Forwards("/legacy/posts") || other.Forwards("/legacy/posts") || len(cfg.Forward) != 1 {
		t.Errorf("one call changed another's: %v, %v, %v", cfg.Forward, got.Forward, other.Forward)
	}
	if none := (Config{}).Forwarding(testAppKey); len(none.Forward) != 0 {
		t.Errorf("no prefixes: %v", none.Forward)
	}
}

func TestForwardPatterns(t *testing.T) {
	got := ForwardPatterns([]string{"/admin", "/admin", "/home$", "/", "/admin$"})
	want := []string{"/admin", "/admin/{path...}", "/home", "/{path...}"}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("patterns %v, want %v", got, want)
	}
}

func TestURLs(t *testing.T) {
	for url, want := range map[string]endpoint{
		"unix:///run/php/app.sock": {socket: "/run/php/app.sock", host: "localhost"},
		"unix://./app.sock":        {socket: "./app.sock", host: "localhost"},
		"http://127.0.0.1:8000":    {address: "127.0.0.1:8000", host: "127.0.0.1:8000"},
		"http://php.internal/app/": {address: "php.internal:80", host: "php.internal", base: "/app"},
		"http://[::1]:9000":        {address: "[::1]:9000", host: "[::1]:9000"},
		"http://[::1]":             {address: "[::1]:80", host: "[::1]"},
	} {
		got, err := parseEndpoint(url, "localhost")
		if err != nil || got != want {
			t.Errorf("%s: %+v, %v", url, got, err)
		}
	}
	for _, bad := range []string{"", "https://example.com", "ftp://example.com", "unix://relative.sock", "http://:80", "http://host:port", "http://[::1", "http://host:0", "http://host:70000"} {
		if _, err := parseEndpoint(bad, "localhost"); err == nil {
			t.Errorf("%q: no error", bad)
		}
	}
	if _, err := New(DefaultConfig("https://php"), testAppKey); err == nil {
		t.Error("https is refused")
	}
	if _, err := New(DefaultConfig("http://127.0.0.1:1"), ""); err == nil {
		t.Error("an empty APP_KEY is refused")
	}
}
