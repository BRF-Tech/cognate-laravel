package apptests

// Coupons a service prints in loops, and one used under a row lock:
// crates/cognate-gen/tests/fixtures/coupon-rolls.json holds Laravel's own answers to the fixture's
// `CouponController`, and the rows each request leaves (coupon-rolls.php writes them), over the rows
// of coupon-rolls-rows.json.

import (
	"context"
	"crypto/rand"
	"encoding/json"
	"fmt"
	"net/http/httptest"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	laravel "go.laravel.com"
	"go.laravel.com/config"
	"go.laravel.com/db"
	"go.laravel.com/db/postgres"
	"go.laravel.com/db/sqlite"
)

// A code's random part, masked as the recorder masks it.
var randomCode = regexp.MustCompile(`[0-9A-F]{10}"`)

// A whole number sent as text in JSON where it isn't followed.
var textInteger = regexp.MustCompile(`"(quantity|gift_id)":"|:"\+`)

func TestCouponsArePrintedAndUsedAsPHP(t *testing.T) {
	writtenCases(t, "coupon-rolls", 73, func(c writtenCase, status int, body, before, after string) bool {
		// Text only strtotime() reads, a gift's number sent as text (the model a service gets keeps
		// it as text), text a column would change (`+1`) and an update whose observer reads
		// getChanges(): the request answers 501 and writes nothing. Any other number sent as text is
		// written as the number, and logged and answered as the text.
		date := strings.Contains(c.Sent, "tomorrow") || strings.Contains(c.Sent, "+1 day")
		text := strings.Contains(c.Sent, "&gift_id=") || textInteger.MatchString(c.Sent)
		changes := strings.HasPrefix(c.Path, "/api/coupons/rolls/")
		if status == 501 && (changes || date || c.Status != 422 && text) {
			return after == before
		}

		return status == c.Status && after == c.Rows && (status == 500 || randomCode.ReplaceAllString(body, `<10>"`) == c.Body)
	})
}

// couponApp is the generated app over the rows of coupon-rolls-rows.json in the database at url.
func couponApp(t *testing.T, url string, driver db.Driver) *laravel.App {
	t.Helper()
	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/coupon-rolls-rows.json")
	if err != nil {
		t.Fatal(err)
	}
	var setup struct{ Create, Reset, Pgsql []string }
	if err := json.Unmarshal(text, &setup); err != nil {
		t.Fatal(err)
	}
	// SQLite's file must have no other connection when the app opens it.
	run := func(all ...string) {
		t.Helper()
		conn, err := db.Open(db.Config{URL: url, MaxConnections: 1}, driver)
		if err != nil {
			t.Fatalf("Cannot open the test database (%T)", err)
		}
		defer conn.Close()
		for _, sql := range all {
			// t.Context() is over when a cleanup runs.
			if _, err := db.Exec(conn.Context(context.Background()), sql); err != nil {
				t.Fatal(err)
			}
		}
	}
	onPostgres := strings.HasPrefix(url, "postgres")
	if onPostgres {
		const drop = "DROP TABLE IF EXISTS pools, fairs, gifts, rolls, coupons, loglines"
		run(append([]string{drop}, setup.Pgsql...)...)
		t.Cleanup(func() { run(drop) })
	} else {
		run(append(setup.Create, setup.Reset...)...)
	}
	t.Setenv("DB_CONNECTION", "sqlite")
	t.Setenv("DATABASE_URL", url)

	return routesAppWith(t, func(opt *laravel.Options) {
		configure := opt.Configure
		opt.Drivers = []db.Driver{driver}
		opt.Configure = func(cfg *config.Config, env *config.Env) {
			configure(cfg, env)
			if onPostgres {
				// The generated app's own database is SQLite.
				cfg.Database.Init = nil
				cfg.Database.MaxConnections = 8
			}
		}
	})
}

// couponPostgres is couponApp on PostgreSQL, and a connection of the test's own.
func couponPostgres(t *testing.T) (*laravel.App, *db.DB) {
	t.Helper()
	url := postgresURL(t)
	app := couponApp(t, url, postgres.Driver)
	conn, err := db.Open(db.Config{URL: url, MaxConnections: 2}, postgres.Driver)
	if err != nil {
		t.Fatalf("Cannot open the test database (%T)", err)
	}
	t.Cleanup(func() { _ = conn.Close() })

	return app, conn
}

type couponAnswer struct {
	Status int
	Left   *int64
	RollID int64    `json:"roll_id"`
	Codes  []string `json:"coupons"`
	Body   string
}

func askCoupons(app *laravel.App, path, sent string) couponAnswer {
	req := httptest.NewRequest("POST", "/api/coupons/"+path, strings.NewReader(sent))
	req.Header.Set("Accept", "application/json")
	req.Header.Set("Content-Type", "application/json")
	res := httptest.NewRecorder()
	app.ServeHTTP(res, req)
	var a couponAnswer
	_ = json.Unmarshal(res.Body.Bytes(), &a)
	a.Status, a.Body = res.Code, res.Body.String()

	return a
}

// atOnce sends n requests that start together.
func atOnce(app *laravel.App, n int, path, sent string) []couponAnswer {
	answers := make([]couponAnswer, n)
	start := make(chan struct{})
	var all sync.WaitGroup
	for i := range answers {
		all.Add(1)
		go func() {
			defer all.Done()
			<-start
			answers[i] = askCoupons(app, path, sent)
		}()
	}
	close(start)
	all.Wait()

	return answers
}

func couponValue[T any](t *testing.T, conn *db.DB, sql string) T {
	t.Helper()
	v, err := db.SelectOne[T](conn.Context(t.Context()), sql)
	if err != nil {
		t.Fatal(err)
	}

	return v
}

func TestACouponIsNotUsedTwiceOnPostgreSQL(t *testing.T) {
	app, conn := couponPostgres(t)

	// Three uses are left, 24 requests want one.
	var left []int64
	for _, a := range atOnce(app, 24, "punch", `{"code":"many"}`) {
		switch {
		case a.Status == 200 && a.Left != nil:
			left = append(left, *a.Left)
		case a.Status != 409 || a.Body != `{"message":"Used."}`:
			t.Errorf("%d %s", a.Status, a.Body)
		}
	}
	slices.Sort(left)
	if !slices.Equal(left, []int64{0, 1, 2}) {
		t.Errorf("uses left: %v", left)
	}
	if uses := couponValue[int64](t, conn, "SELECT uses FROM coupons WHERE code = 'many'"); uses != 3 {
		t.Errorf("%d uses", uses)
	}

	// The request waits for the row another transaction holds, and reads what that one wrote.
	tx, err := conn.Pool().BeginTx(t.Context(), nil)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = tx.Rollback() }()
	if _, err := tx.ExecContext(t.Context(), "SELECT id FROM coupons WHERE code = 'free' FOR UPDATE"); err != nil {
		t.Fatal(err)
	}
	answer := make(chan couponAnswer, 1)
	go func() { answer <- askCoupons(app, "punch", `{"code":"free"}`) }()
	select {
	case a := <-answer:
		t.Fatalf("the locked row didn't hold the request: %d %s", a.Status, a.Body)
	case <-time.After(500 * time.Millisecond):
	}
	if _, err := tx.ExecContext(t.Context(), "UPDATE coupons SET uses = max_uses WHERE code = 'free'"); err != nil {
		t.Fatal(err)
	}
	if err := tx.Commit(); err != nil {
		t.Fatal(err)
	}
	select {
	case a := <-answer:
		if a.Status != 409 {
			t.Errorf("after the other use: %d %s", a.Status, a.Body)
		}
	case <-time.After(20 * time.Second):
		t.Fatal("no answer after the lock was released")
	}
}

func TestCouponsPrintedAtOnceAreDistinctOnPostgreSQL(t *testing.T) {
	app, conn := couponPostgres(t)
	seen := map[string]bool{}
	for _, a := range atOnce(app, 12, "issue", `{"fair_id":1,"count":5,"stem":"st"}`) {
		if a.Status != 201 || len(a.Codes) != 5 {
			t.Errorf("%d %s", a.Status, a.Body)
		}
		for _, code := range a.Codes {
			if seen[code] {
				t.Errorf("%s twice", code)
			}
			seen[code] = true
			own := fmt.Sprintf("SELECT count(*) FROM coupons WHERE code = '%s' AND roll_id = %d", code, a.RollID)
			if n := couponValue[int64](t, conn, own); n != 1 {
				t.Errorf("%s: %d rows in its roll", code, n)
			}
		}
	}
	if n := couponValue[int64](t, conn, "SELECT count(*) FROM coupons WHERE roll_id <> 90"); n != 60 {
		t.Errorf("%d coupons", n)
	}

	// Counted codes meet between the look and the insert: the unique index refuses the second one,
	// which is Laravel's 500, and an answer that names a code has written it.
	made := int64(0)
	for _, a := range atOnce(app, 10, "number", `{"count":1,"stem":"race"}`) {
		switch {
		case a.Status == 201 && len(a.Codes) == 1:
			made++
		case a.Status != 500:
			t.Errorf("%d %s", a.Status, a.Body)
		}
	}
	if n := couponValue[int64](t, conn, "SELECT count(*) FROM coupons WHERE code LIKE 'race-%'"); n != made || n == 0 || n > 4 {
		t.Errorf("%d answers, %d coupons", made, n)
	}
}

// randomBytes is a crypto/rand reader that writes what it is told.
type randomBytes func(b []byte)

func (f randomBytes) Read(b []byte) (int, error) {
	f(b)

	return len(b), nil
}

// A code that is taken is made again, up to three times; then comes the long one.
func TestATakenCouponCodeIsMadeAgain(t *testing.T) {
	app := couponApp(t, "sqlite:"+filepath.Join(t.TempDir(), "coupons.sqlite"), sqlite.Driver)
	// The rows hold AAAAAAAAAA.
	taken, free := 0, byte(0xb0)
	before := rand.Reader
	defer func() { rand.Reader = before }()
	rand.Reader = randomBytes(func(b []byte) {
		fill := free
		// Only a code's own five bytes, not what else the request reads.
		if len(b) == 5 && taken > 0 {
			taken--
			fill = 0xaa
		}
		for i := range b {
			b[i] = fill
		}
	})
	for _, c := range []struct {
		taken int
		code  string
	}{{0, "B0B0B0B0B0"}, {1, "B1B1B1B1B1"}, {2, "B2B2B2B2B2"}, {3, "B3B3B3B3B3B3B3B3"}} {
		taken = c.taken
		if a := askCoupons(app, "issue", `{"fair_id":1}`); a.Status != 201 || !slices.Equal(a.Codes, []string{c.code}) || taken != 0 {
			t.Errorf("%d taken: %d %s, want %s", c.taken, a.Status, a.Body, c.code)
		}
		free++
	}
}
