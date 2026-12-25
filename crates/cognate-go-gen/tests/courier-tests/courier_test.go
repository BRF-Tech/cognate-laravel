package bootstrap_test

// The generated courier-app's queued jobs against Laravel's own answers:
// crates/cognate-gen/tests/fixtures/courier-jobs-guzzle-7.json (courier-jobs.php writes it; -8 with
// Guzzle 8, whose client the environment's COURIER_GUZZLE says was built) holds, for each
// request on the `sync` queue and on the `database` queue with a worker after it, the answer and
// the rows the request and its jobs leave. .github/scripts/go-tests.sh lays this file over
// tests/golden/courier-app (overlay.json).

import (
	"bytes"
	"cmp"
	"compress/flate"
	"compress/gzip"
	"compress/zlib"
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"testing"

	"go.laravel.com"
	"go.laravel.com/console"
	"go.laravel.com/db"
	"go.laravel.com/db/sqlite"
	"go.laravel.com/queue"

	"app/bootstrap"
)

const fixtures = "../../../../../cognate-gen/tests/fixtures/"

type courierSetup struct {
	Create, PHP, Reset, Paths    []string
	Parcels, Marks, Jobs, Failed string
}

type courierCase struct {
	Queue, Path, Body, Sent, Parcels, Marks, Left string
	Status, Failed                                int
}

// courier is the generated app over its own database, with the rows read on another connection.
type courier struct {
	t     *testing.T
	app   *laravel.App
	rows  context.Context
	setup courierSetup
	url   string
}

func readFixture(t *testing.T, name string, into any) {
	t.Helper()
	text, err := os.ReadFile(fixtures + name)
	if err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal(text, into); err != nil {
		t.Fatal(err)
	}
}

// ownTables are the jobs tables a statement for PHP's names in the generated app, which has its own.
func ownTables(sql string) string {
	return regexp.MustCompile(`\b(failed_)?jobs\b`).ReplaceAllString(sql, "cognate_${1}jobs")
}

// newCourier starts the app on a queue connection. PHP's jobs tables are always there. tables: whose
// tables have the names of the app's own ("go", "php" or none).
func newCourier(t *testing.T, connection, tables string) *courier {
	t.Helper()
	c := &courier{t: t}
	readFixture(t, "courier-jobs-rows.json", &c.setup)
	partner := httptest.NewServer(http.HandlerFunc(partnerAnswers))
	t.Cleanup(partner.Close)
	c.url = strings.TrimPrefix(partner.URL, "http://")
	file := filepath.Join(t.TempDir(), "courier.sqlite")
	conn, err := db.Open(db.Config{
		URL: "sqlite:" + file, MaxConnections: 1,
		Init: []string{"PRAGMA journal_mode = DELETE"},
	}, sqlite.Driver)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = conn.Close() })
	c.rows = conn.Context(t.Context())
	c.run(c.setup.Create)
	for _, sql := range c.setup.PHP {
		if _, err := db.Exec(c.rows, sql); err != nil {
			t.Fatal(err)
		}
	}
	if tables == "php" {
		c.run(c.setup.PHP)
	}
	for name, value := range map[string]string{
		"APP_ENV": "production", "APP_DEBUG": "false", "APP_BASE_PATH": t.TempDir(),
		"APP_KEY":      "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
		"DATABASE_URL": "", "DB_CONNECTION": "sqlite", "DB_DATABASE": file,
		"CACHE_STORE": "memory", "SESSION_DRIVER": "memory", "QUEUE_CONNECTION": connection,
		// PHP's own setting, which the generated app leaves alone.
		"DB_QUEUE_TABLE": "jobs",
	} {
		t.Setenv(name, value)
	}
	app, err := laravel.New(bootstrap.Options())
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = app.Close() })
	c.app = app
	if tables == "go" {
		if err := queue.CreateTables(app.Context(t.Context())); err != nil {
			t.Fatal(err)
		}
	}

	return c
}

func (c *courier) run(all []string) {
	c.t.Helper()
	for _, sql := range all {
		if _, err := db.Exec(c.rows, ownTables(strings.ReplaceAll(sql, "{server}", c.url))); err != nil {
			c.t.Fatalf("%s: %v", sql, err)
		}
	}
}

// reset puts the rows of each case back; jobs: the jobs tables are there.
func (c *courier) reset(jobs bool) {
	c.t.Helper()
	for _, sql := range c.setup.Reset {
		if jobs || !strings.HasSuffix(sql, "jobs") {
			c.run([]string{sql})
		}
	}
}

func (c *courier) text(sql string) string {
	c.t.Helper()
	text, err := db.SelectOne[string](c.rows, ownTables(sql))
	if err != nil {
		c.t.Fatalf("%s: %v", sql, err)
	}

	return text
}

func (c *courier) failed() int {
	c.t.Helper()
	n, err := db.SelectOne[int](c.rows, ownTables(c.setup.Failed))
	if err != nil {
		c.t.Fatal(err)
	}
	php, err := db.SelectOne[int](c.rows, "SELECT (SELECT count(*) FROM jobs) + (SELECT count(*) FROM failed_jobs)")
	if err != nil || php != 0 {
		c.t.Fatalf("%d rows in PHP's jobs tables: %v", php, err)
	}

	return n
}

func (c *courier) post(path string) *httptest.ResponseRecorder {
	req := httptest.NewRequest(http.MethodPost, path, nil)
	req.Header.Set("Accept", "application/json")
	res := httptest.NewRecorder()
	c.app.ServeHTTP(res, req)

	return res
}

// partnerAnswers is courier-partner.php: it answers with the request it got.
func partnerAnswers(w http.ResponseWriter, r *http.Request) {
	if location, ok := map[string]string{
		"/moved": "/ok", "/kept": "/ok", "/loop": "/loop", "/away": "ftp://files.test/a list",
		"/astray": "http:///nowhere", "/self": "", "/moved-relative": "there/../ok?from=here#part",
	}[r.URL.Path]; ok {
		w.Header()["Location"] = []string{location}
		w.WriteHeader(map[bool]int{true: 307, false: 302}[r.URL.Path == "/kept"])

		return
	}
	if body, ok := map[string]string{
		"/gzip": packed("gzip"), "/deflate": packed("zlib"), "/raw-deflate": packed("flate"),
		"/broken-gzip": "not packed", "/odd": "packed", "/odd-busy": "packed", "/odd-empty": "",
	}[r.URL.Path]; ok {
		encoding := map[string]string{"/gzip": "gzip", "/broken-gzip": "gzip", "/deflate": "deflate", "/raw-deflate": "deflate"}[r.URL.Path]
		if encoding == "" {
			encoding = "odd"
		}
		w.Header().Set("Content-Type", "text/plain;charset=UTF-8")
		w.Header().Set("Content-Encoding", encoding)
		w.Header().Set("Content-Length", strconv.Itoa(len(body)))
		if r.URL.Path == "/odd-busy" {
			w.WriteHeader(http.StatusServiceUnavailable)
		}
		_, _ = io.WriteString(w, body)

		return
	}
	var headers []string
	for name, values := range r.Header {
		headers = append(headers, strings.ToLower(name)+": "+strings.Join(values, ", "))
	}
	if r.ContentLength > 0 || r.Header.Get("Content-Length") != "" {
		headers = slices.DeleteFunc(headers, func(h string) bool { return strings.HasPrefix(h, "content-length: ") })
		headers = append(headers, "content-length: "+r.Header.Get("Content-Length"))
	}
	slices.Sort(headers)
	body, _ := io.ReadAll(r.Body)
	w.Header().Set("Content-Type", "text/plain;charset=UTF-8")
	switch r.URL.Path {
	case "/created":
		w.WriteHeader(http.StatusCreated)
	case "/busy":
		w.WriteHeader(http.StatusServiceUnavailable)
	}
	_, _ = io.WriteString(w, r.Method+" "+r.RequestURI+"\n"+strings.Join(headers, "\n")+"\n\n"+string(body))
}

// packed is "packed", compressed.
func packed(how string) string {
	var b bytes.Buffer
	var w io.WriteCloser
	switch how {
	case "gzip":
		w = gzip.NewWriter(&b)
	case "zlib":
		w = zlib.NewWriter(&b)
	default:
		w, _ = flate.NewWriter(&b, flate.DefaultCompression)
	}
	_, _ = io.WriteString(w, "packed")
	_ = w.Close()

	return b.String()
}

var courierServer = regexp.MustCompile(`127\.0\.0\.1:\d+`)

// oneServer takes the partner's port out of a text: it is another one each time.
func oneServer(text string) string { return courierServer.ReplaceAllString(text, "SERVER") }

// refused reports whether the generated app answers 501 where PHP goes on: a job it doesn't
// translate, and one PHP pushes to the table before the transaction it is sent in commits.
func refused(c courierCase) bool {
	return strings.HasSuffix(c.Path, "/seal") ||
		c.Queue == "database" && (strings.HasSuffix(c.Path, "/sort") || strings.HasSuffix(c.Path, "/drop"))
}

func TestQueuedJobsRunAsPHP(t *testing.T) {
	var cases []courierCase
	readFixture(t, "courier-jobs-guzzle-"+cmp.Or(os.Getenv("COURIER_GUZZLE"), "7")+".json", &cases)
	for _, on := range []string{"sync", "database"} {
		t.Run(on, func(t *testing.T) {
			c := newCourier(t, on, "go")
			ran := 0
			for _, want := range cases {
				if want.Queue != on {
					continue
				}
				ran++
				c.reset(true)
				before := c.text(c.setup.Parcels)
				res := c.post(want.Path)
				got := courierCase{Queue: on, Path: want.Path, Status: res.Code, Body: res.Body.String()}
				if on == "database" {
					got.Sent = c.text(c.setup.Jobs)
					var out strings.Builder
					err := c.app.Call(t.Context(), console.New(strings.NewReader(""), &out, &out), "queue:work", "--stop-when-empty", "--sleep=0")
					if err != nil {
						t.Fatalf("queue:work: %v\n%s", err, out.String())
					}
				}
				got.Parcels, got.Marks = c.text(c.setup.Parcels), oneServer(c.text(c.setup.Marks))
				got.Left, got.Failed = c.text(c.setup.Jobs), c.failed()
				if refused(want) {
					want = courierCase{Queue: on, Path: want.Path, Status: 501, Body: got.Body, Parcels: before}
				}
				want.Marks = oneServer(want.Marks)
				if got != want {
					t.Errorf("%s %s\ngot  %+v\nPHP  %+v", on, want.Path, got, want)
				}
			}
			if ran != len(c.setup.Paths) {
				t.Errorf("%d cases, want %d", ran, len(c.setup.Paths))
			}
		})
	}
}

// A queue this app can't send to answers 501 before anything is written, and the app starts.
func TestQueuedJobsThatCannotBeSentWriteNothing(t *testing.T) {
	for _, on := range []struct{ connection, tables string }{
		{"redis", "go"}, {"database", ""}, {"database", "php"}, {"null", "go"},
	} {
		t.Run(on.connection+"-"+on.tables, func(t *testing.T) {
			c := newCourier(t, on.connection, on.tables)
			for _, path := range c.setup.Paths {
				c.reset(on.tables != "")
				before := c.text(c.setup.Parcels)
				res := c.post(path)
				if after := c.text(c.setup.Parcels); res.Code != 501 || after != before || c.text(c.setup.Marks) != "" {
					t.Errorf("%s: %d %s, parcels %s", path, res.Code, res.Body, after)
				}
				if on.tables != "" && c.text(c.setup.Jobs) != "" {
					t.Errorf("%s left a job", path)
				}
			}
		})
	}
}

// A connection config/queue.php doesn't have is PHP's own exception, where the job is sent.
func TestQueuedJobsOnAnUnknownConnectionFailAsPHP(t *testing.T) {
	c := newCourier(t, "nowhere", "go")
	c.reset(true)
	if res := c.post("/api/parcels/1/send"); res.Code != 500 {
		t.Errorf("%d %s", res.Code, res.Body)
	}
}
