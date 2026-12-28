// Package e2etest runs cognate-connector end to end in front of Cognate's example PHP app
// (examples/medialibrary/php, under php artisan serve): the package prefixes reach PHP as they
// do today (Livewire and its CSRF check, uploads, a 32 MiB download, every Set-Cookie, 304,
// HEAD), PHP checks the routes the table names with its own router, and a route of a generated
// app goes to it. Without COGNATE_E2E_PHP_URL the tests skip.
//
// The environment the run script exports: COGNATE_E2E_PHP_URL (http://127.0.0.1:8000),
// COGNATE_E2E_TABLE (the signed table, which the PHP app loads too: COGNATE_CONNECTOR_TABLE),
// COGNATE_E2E_UPSTREAM (the address the table gives the generated app, served here by a stand-in)
// and APP_KEY (the example's public test key).
package e2etest

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"html"
	"io"
	"log/slog"
	"maps"
	"mime/multipart"
	"net"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/brf-tech/cognate-laravel/go/bridge"
	"github.com/brf-tech/cognate-laravel/go/connector"
)

type env struct {
	phpURL    string
	appKey    string
	connector *httptest.Server
	browser   *http.Client
	logs      *bytes.Buffer
}

func setup(t *testing.T) *env {
	t.Helper()
	phpURL := os.Getenv("COGNATE_E2E_PHP_URL")
	if phpURL == "" {
		t.Skip("COGNATE_E2E_PHP_URL isn't set: the run script starts the example PHP app")
	}
	appKey := os.Getenv("APP_KEY")
	if appKey == "" {
		t.Fatal("APP_KEY isn't set")
	}
	upstream := os.Getenv("COGNATE_E2E_UPSTREAM")
	listener, err := net.Listen("tcp", upstream)
	if err != nil {
		t.Fatalf("the generated app's stand-in on %s: %v", upstream, err)
	}
	standIn := &httptest.Server{Listener: listener, Config: &http.Server{Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/plain")
		io.WriteString(w, "the generated app answered "+r.RequestURI+" for "+r.Header.Get("X-Forwarded-For"))
	})}}
	standIn.Start()
	t.Cleanup(standIn.Close)

	t.Setenv("COGNATE_BRIDGE_FORWARD_RAW", "POST /panel/whoami")
	t.Setenv("COGNATE_BRIDGE_FORWARD_UPLOADS", "POST /panel/upload")
	logs := &bytes.Buffer{}
	c, err := connector.New(connector.Config{
		Table: os.Getenv("COGNATE_E2E_TABLE"), AppKey: appKey, AppEnv: "local",
		Timeout: 25 * time.Second, HealthInterval: time.Hour, DownAfter: 3,
		MaxBody: 8 << 20, ReplayMaxBody: 1 << 20, PHPConcurrency: 16, MaxInputVars: 1000,
		Logger: slog.New(slog.NewTextHandler(logs, &slog.HandlerOptions{Level: slog.LevelDebug})),
	})
	if err != nil {
		t.Fatal(err)
	}
	server := httptest.NewServer(c)
	t.Cleanup(server.Close)
	t.Cleanup(func() {
		if t.Failed() {
			t.Logf("the connector's log:\n%s", logs.String())
		}
	})

	return &env{
		phpURL: phpURL, appKey: appKey, connector: server, logs: logs,
		browser: &http.Client{Transport: &http.Transport{DisableCompression: true}, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }},
	}
}

type page struct {
	status  int
	header  http.Header
	body    []byte
	cookies map[string]string
}

func (p page) json(t *testing.T) map[string]any {
	t.Helper()
	var decoded map[string]any
	if err := json.Unmarshal(p.body, &decoded); err != nil {
		t.Fatalf("%d %s: %v", p.status, p.body, err)
	}

	return decoded
}

func (e *env) do(t *testing.T, method, path string, body io.Reader, cookies, header map[string]string) page {
	t.Helper()
	request, err := http.NewRequest(method, e.connector.URL+path, body)
	if err != nil {
		t.Fatal(err)
	}
	for name, value := range header {
		request.Header.Set(name, value)
	}
	if len(cookies) > 0 {
		var pairs []string
		for _, name := range slices.Sorted(maps.Keys(cookies)) {
			pairs = append(pairs, name+"="+cookies[name])
		}
		request.Header.Set("Cookie", strings.Join(pairs, "; "))
	}
	response, err := e.browser.Do(request)
	if err != nil {
		t.Fatal(err)
	}
	defer response.Body.Close()
	read, err := io.ReadAll(response.Body)
	if err != nil {
		t.Fatal(err)
	}
	set := map[string]string{}
	for _, value := range response.Header.Values("Set-Cookie") {
		pair, _, _ := strings.Cut(value, ";")
		if name, v, ok := strings.Cut(pair, "="); ok {
			set[strings.TrimSpace(name)] = strings.TrimSpace(v)
		}
	}

	return page{status: response.StatusCode, header: response.Header, body: read, cookies: set}
}

func between(t *testing.T, text, before, after string) string {
	t.Helper()
	_, rest, found := strings.Cut(text, before)
	if !found {
		t.Fatalf("%q not found in %.400s", before, text)
	}
	value, _, _ := strings.Cut(rest, after)

	return value
}

func pathOf(raw string) string {
	raw = html.UnescapeString(raw)
	if parsed, err := url.Parse(raw); err == nil && parsed.Host != "" {
		return parsed.RequestURI()
	}

	return raw
}

func TestPackagePrefixesWorkAsToday(t *testing.T) {
	e := setup(t)

	whoami := e.do(t, "GET", "/panel/whoami?q=hi", nil, nil, nil)
	answer := whoami.json(t)
	if whoami.status != 200 || answer["ip"] != "127.0.0.1" || answer["query"] != "hi" || answer["secure"] != false ||
		answer["host"] != strings.TrimPrefix(e.connector.URL, "http://") || answer["url"] != e.connector.URL+"/panel/whoami?q=hi" {
		t.Errorf("whoami %d %v", whoami.status, answer)
	}
	if whoami.header.Get(bridge.HeaderSignature) != "" || whoami.header.Get(connector.HeaderDirective) != "" {
		t.Error("a signature or a directive reached the browser")
	}

	redirect := e.do(t, "GET", "/panel/go", nil, nil, nil)
	if redirect.status != 302 || !strings.HasSuffix(redirect.header.Get("Location"), "/panel/counter") || len(redirect.header.Values("Set-Cookie")) != 3 {
		t.Errorf("redirect %d %q %q", redirect.status, redirect.header.Get("Location"), redirect.header.Values("Set-Cookie"))
	}
	if cached := e.do(t, "GET", "/panel/cached", nil, nil, map[string]string{"If-None-Match": `"v1"`}); cached.status != 304 || len(cached.body) != 0 {
		t.Errorf("304: %d %q", cached.status, cached.body)
	}
	if head := e.do(t, "HEAD", "/panel/counter", nil, nil, nil); head.status != 200 || len(head.body) != 0 {
		t.Errorf("HEAD %d", head.status)
	}
	if private := e.do(t, "GET", "/panel/private", nil, nil, nil); private.status != 302 || !strings.HasSuffix(private.header.Get("Location"), "/login") {
		t.Errorf("private %d %q", private.status, private.header.Get("Location"))
	}
	started := time.Now()
	download := e.do(t, "GET", "/panel/download", nil, nil, nil)
	if download.status != 200 || len(download.body) != 32<<20 || !bytes.HasPrefix(download.body, []byte("cognate-forward-cognate-forward-")) {
		t.Errorf("download %d, %d bytes", download.status, len(download.body))
	}
	t.Logf("E2E-TIMING download 32 MiB through the connector: %s", time.Since(started).Round(time.Millisecond))
	if large := e.do(t, "POST", "/panel/whoami", bytes.NewReader(bytes.Repeat([]byte("x"), 3<<20)), nil, map[string]string{"Content-Type": "application/octet-stream", "Accept": "application/json"}); large.status != 405 {
		t.Errorf("3 MiB: %d %.200s", large.status, large.body)
	}
	if tooLarge := e.do(t, "POST", "/panel/whoami", bytes.NewReader(make([]byte, 9<<20)), nil, map[string]string{"Content-Type": "application/octet-stream"}); tooLarge.status != 413 {
		t.Errorf("9 MiB: %d", tooLarge.status)
	}
	if dots := e.do(t, "GET", "/panel/%2e%2e/_cognate-bridge/health", nil, nil, nil); dots.status != 400 {
		t.Errorf("dot segments: %d", dots.status)
	}

	// Livewire, its script and 304, an update with the session's CSRF token, 419 without it.
	livewire := bridge.Livewire(e.appKey)
	counter := e.do(t, "GET", "/panel/counter", nil, nil, nil)
	if counter.status != 200 {
		t.Fatalf("counter %d", counter.status)
	}
	text := string(counter.body)
	token := between(t, text, `name="csrf-token" content="`, `"`)
	snapshot := html.UnescapeString(between(t, text, `wire:snapshot="`, `"`))
	scriptSrc := pathOf(between(t, text, `<script src="`, `"`))
	updateURI := pathOf(between(t, text, `data-update-uri="`, `"`))
	cookies := counter.cookies
	if !strings.HasPrefix(scriptSrc, livewire) || !strings.HasPrefix(updateURI, livewire) {
		t.Errorf("Livewire's prefix %s; script %s, update %s", livewire, scriptSrc, updateURI)
	}
	script := e.do(t, "GET", scriptSrc, nil, nil, nil)
	if script.status != 200 || len(script.body) < 10_000 {
		t.Errorf("script %d, %d bytes", script.status, len(script.body))
	}
	if modified := script.header.Get("Last-Modified"); modified != "" {
		if again := e.do(t, "GET", scriptSrc, nil, nil, map[string]string{"If-Modified-Since": modified}); again.status != 304 {
			t.Errorf("script 304: %d", again.status)
		}
	}
	update := func(tokenValue string) page {
		body, _ := json.Marshal(map[string]any{
			"_token": tokenValue,
			"components": []any{map[string]any{
				"snapshot": snapshot,
				"updates":  map[string]any{},
				"calls":    []any{map[string]any{"path": "", "method": "increment", "params": []any{}}},
			}},
		})

		return e.do(t, "POST", updateURI, bytes.NewReader(body), cookies, map[string]string{"Content-Type": "application/json", "Sec-Fetch-Site": "cross-site", "X-Livewire": "1"})
	}
	updated := update(token)
	var effects struct {
		Components []struct {
			Effects struct {
				HTML string `json:"html"`
			} `json:"effects"`
		} `json:"components"`
	}
	json.Unmarshal(updated.body, &effects)
	if updated.status != 200 || len(effects.Components) != 1 || !strings.Contains(effects.Components[0].Effects.HTML, `<span id="count">1</span>`) {
		t.Errorf("update %d %.300s", updated.status, updated.body)
	}
	if forged := update("forged"); forged.status != 419 {
		t.Errorf("forged token: %d", forged.status)
	}

	upload := func(withToken, chunked bool) page {
		var body bytes.Buffer
		form := multipart.NewWriter(&body)
		form.WriteField("field", "kept")
		file, _ := form.CreateFormFile("file", "photo.txt")
		file.Write([]byte("forwarded upload"))
		form.Close()
		header := map[string]string{"Content-Type": form.FormDataContentType(), "Sec-Fetch-Site": "cross-site"}
		if withToken {
			header["X-Csrf-Token"] = token
		}
		var reader io.Reader = bytes.NewReader(body.Bytes())
		if chunked {
			reader = io.MultiReader(bytes.NewReader(body.Bytes()[:100]), bytes.NewReader(body.Bytes()[100:]))
		}

		return e.do(t, "POST", "/panel/upload", reader, cookies, header)
	}
	sum := sha256.Sum256([]byte("forwarded upload"))
	for _, chunked := range []bool{false, true} {
		uploaded := upload(true, chunked)
		answer := uploaded.json(t)
		if uploaded.status != 200 || answer["name"] != "photo.txt" || answer["field"] != "kept" || answer["sha256"] != hex.EncodeToString(sum[:]) {
			t.Errorf("upload (chunked %v): %d %v", chunked, uploaded.status, answer)
		}
	}
	if refused := upload(false, false); refused.status != 419 {
		t.Errorf("upload without a token: %d", refused.status)
	}
}

func TestPHPChecksTheRoutesTheTableNames(t *testing.T) {
	e := setup(t)

	// A route the table gives PHP, named in the envelope: PHP's router matches the same one.
	if login := e.do(t, "GET", "/login", nil, nil, nil); login.status != 200 || !strings.Contains(string(login.body), `name="_token"`) {
		t.Errorf("a PHP route: %d %.200s", login.status, login.body)
	}
	// A route the table gives the generated app.
	if generated := e.do(t, "GET", "/connector-e2e/generated", nil, nil, nil); generated.status != 200 || string(generated.body) != "the generated app answered /connector-e2e/generated for 127.0.0.1" {
		t.Errorf("a generated app's route: %d %q", generated.status, generated.body)
	}
	// No route at all: PHP's own 404.
	if missing := e.do(t, "GET", "/connector-e2e/nowhere", nil, nil, map[string]string{"Accept": "application/json"}); missing.status != 404 {
		t.Errorf("unmatched: %d", missing.status)
	}
	// The table names a PHP route PHP's router doesn't match (the table is wrong on purpose):
	// PHP refuses before any handler runs, and the connector answers 502.
	if mismatch := e.do(t, "GET", "/connector-e2e/mismatch", nil, nil, nil); mismatch.status != 502 {
		t.Errorf("a route PHP matches differently: %d %.200s", mismatch.status, mismatch.body)
	}
	if !strings.Contains(e.logs.String(), "route_mismatch") {
		t.Errorf("the connector didn't log the mismatch:\n%s", e.logs.String())
	}
}
