// Package apptests holds tests of the golden routes-app as a whole (see go.mod).
package apptests

import (
	"testing"

	laravel "go.laravel.com"

	"app/bootstrap"
)

// routesApp is the golden routes-app as its main builds it, with APP_DEBUG off.
func routesApp(t *testing.T) *laravel.App {
	t.Helper()
	for name, value := range map[string]string{
		"APP_KEY":          "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
		"APP_DEBUG":        "false",
		"APP_BASE_PATH":    t.TempDir(),
		"QUEUE_CONNECTION": "sync",
		"CACHE_STORE":      "memory",
		"SESSION_DRIVER":   "memory",
	} {
		t.Setenv(name, value)
	}
	app, err := laravel.New(bootstrap.Options())
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = app.Close() })

	return app
}
