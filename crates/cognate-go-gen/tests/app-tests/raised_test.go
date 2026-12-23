package apptests

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// A test of the generated app: the catch of its `try` block sees PHP's exception, never a 501.
const raisedProgram = `package main

import (
	"net/http"
	"net/http/httptest"
	"testing"

	laravel "go.laravel.com"

	"app/bootstrap"
	"app/php"
)

func TestRaisedInATryBlock(t *testing.T) {
	t.Setenv("APP_KEY", "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")
	t.Setenv("APP_DEBUG", "false")
	app, err := laravel.New(bootstrap.Options())
	if err != nil {
		t.Fatal(err)
	}
	defer app.Close()
	for _, c := range []struct {
		versions []int
		status   int
		body     string
	}{
		{[]int{85, 86}, 404, "{\"caught\":\"throwable\",\"message\":\"The float 1.0E+30 is not representable as an int, cast occurred\"}"},
		{[]int{83, 85}, 501, ""},
	} {
		php.Versions = c.versions
		res := httptest.NewRecorder()
		app.ServeHTTP(res, httptest.NewRequest(http.MethodGet, "/api/try/anything/1", nil))
		if res.Code != c.status || c.body != "" && res.Body.String() != c.body {
			t.Errorf("%v: %d %s, want %d %s", c.versions, res.Code, res.Body, c.status, c.body)
		}
	}
}
`

// TestATryBlockCatchesWhatAnExpressionRaises runs the golden granary-app with a cast PHP 8.5 throws for
// in the `try` block of one handler, in place of the route's own key.
func TestATryBlockCatchesWhatAnExpressionRaises(t *testing.T) {
	dir := t.TempDir()
	if err := os.CopyFS(dir, os.DirFS("../golden/granary-app")); err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(dir, "handlers", "try_controller.go")
	code, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	before, handler, ok := strings.Cut(string(code), "func TryControllerAnything(")
	const key, cast = "\t\tcognate_go2 := id\n", "\t\tcognate_go2 := php.FloatToInt(1e30)\n"
	if !ok || !strings.Contains(handler, key) {
		t.Fatal("the golden handler changed")
	}
	handler = strings.Replace(handler, key, cast, 1)
	if err := os.WriteFile(path, []byte(before+"func TryControllerAnything("+handler), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "raised_test.go"), []byte(raisedProgram), 0o600); err != nil {
		t.Fatal(err)
	}
	run := exec.CommandContext(t.Context(), "go", "test", "-count=1", "-run", "^TestRaisedInATryBlock$", ".")
	run.Dir = dir
	if out, err := run.CombinedOutput(); err != nil {
		t.Fatalf("%v: %.4000s", err, out)
	}
}
