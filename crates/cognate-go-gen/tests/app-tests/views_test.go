package apptests

// What the generated views and error pages take from PHP, against PHP's own answers:
// php/tests/fixtures/view-comparisons.json and symfony-error-page.json.

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"net/http/httptest"
	"os"
	"strconv"
	"testing"
	"testing/fstest"

	"go.laravel.com/web"

	"app/php"
)

func readTable(t *testing.T, name string, into any) {
	t.Helper()
	text, err := os.ReadFile("../../../../php/tests/fixtures/" + name)
	if err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal(text, into); err != nil {
		t.Fatal(err)
	}
}

func TestAViewComparesEveryPairAsPHP(t *testing.T) {
	var table struct {
		Values [][2]string
		Rows   []string
	}
	readTable(t, "view-comparisons.json", &table)
	values := make([]any, len(table.Values))
	for i, v := range table.Values {
		var err error
		switch v[0] {
		case "null":
		case "bool":
			values[i] = v[1] == "true"
		case "int":
			values[i], err = strconv.ParseInt(v[1], 10, 64)
		case "float":
			values[i], err = strconv.ParseFloat(v[1], 64)
		default:
			values[i] = v[1]
		}
		if err != nil {
			t.Fatal(err)
		}
	}
	if len(values) <= 60 || len(table.Rows) != len(values) {
		t.Fatalf("%d values, %d rows", len(values), len(table.Rows))
	}
	views := php.Views
	t.Cleanup(func() { php.Views = views })
	php.Views = fstest.MapFS{"views/compare.tmpl": {Data: []byte(
		`{{if jcmp "<" (get $ "a") (get $ "b")}}1{{else}}0{{end}}{{if jcmp "<=" (get $ "a") (get $ "b")}}1{{else}}0{{end}}` +
			`{{if jcmp ">" (get $ "a") (get $ "b")}}1{{else}}0{{end}}{{if jcmp ">=" (get $ "a") (get $ "b")}}1{{else}}0{{end}}`)}}
	for i, a := range values {
		for j, b := range values {
			// NAN as a bool is PHP 8.5's warning, which the app's PHP versions don't share.
			if table.Values[i][1] == "NAN" && table.Values[i][0] == "float" && (b == nil || table.Values[j][0] == "bool") ||
				table.Values[j][1] == "NAN" && table.Values[j][0] == "float" && (a == nil || table.Values[i][0] == "bool") {
				continue
			}
			got, err := php.RenderView(nil, "compare", php.Object{{Key: "a", Value: a}, {Key: "b", Value: b}})
			if err != nil {
				t.Fatalf("%v and %v: %v", table.Values[i], table.Values[j], err)
			}
			bits, _ := strconv.ParseUint(table.Rows[i][j:j+1], 16, 8)
			want := ""
			for _, bit := range []uint64{1, 2, 4, 8} {
				if bits&bit != 0 {
					want += "1"
				} else {
					want += "0"
				}
			}
			if got != want {
				t.Errorf("%v and %v: <, <=, >, >= are %s, PHP says %s", table.Values[i], table.Values[j], got, want)
			}
		}
	}
}

type symfonyTable struct {
	Page405         string `json:"page_405"`
	Pages           map[string]string
	Page405Viewport string            `json:"page_405_viewport"`
	PagesViewport   map[string]string `json:"pages_viewport"`
}

// symfonysPages renders each status's page and compares it with the table's sha256.
func symfonysPages(t *testing.T, pages map[string]string) {
	t.Helper()
	if len(pages) <= 180 {
		t.Fatalf("%d pages", len(pages))
	}
	for name, want := range pages {
		status, err := strconv.Atoi(name)
		if err != nil {
			t.Fatal(err)
		}
		hr := httptest.NewRequest("GET", "/", nil)
		hr.Header.Set("Accept", "text/html")
		res := php.Render(web.NewRequest(hr), &web.Error{Status: status})
		if res == nil {
			t.Errorf("%d: Laravel Go's own page", status)
			continue
		}
		sum := sha256.Sum256(res.Body)
		if got := hex.EncodeToString(sum[:]); got != want || res.Status != status {
			t.Errorf("%d: %d\n%s", status, res.Status, res.Body)
		}
	}
}

// A status without an errors:: view: Symfony's page, byte for byte, and only where PHP renders it.
func TestSymfonysErrorPageIsPHPsForEveryStatus(t *testing.T) {
	app := routesApp(t)
	var table symfonyTable
	readTable(t, "symfony-error-page.json", &table)
	own := php.ErrorPageViewport
	t.Cleanup(func() { php.ErrorPageViewport = own })
	php.ErrorPageViewport = true
	symfonysPages(t, table.PagesViewport)
	php.ErrorPageViewport = false
	symfonysPages(t, table.Pages)

	send := func(method, path, accept string) *httptest.ResponseRecorder {
		req := httptest.NewRequest(method, path, nil)
		req.Header.Set("Accept", accept)
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)

		return res
	}
	res := send("POST", "/route-methods/quills/7", "text/html")
	if res.Code != 405 || res.Body.String() != table.Page405 || res.Header().Get("Allow") != "GET, HEAD" ||
		res.Header().Get("Content-Type") != "text/html; charset=utf-8" || res.Header().Get("Cache-Control") != "no-cache, private" {
		t.Errorf("HTML 405: %d %v\n%s", res.Code, res.Header(), res.Body)
	}
	if res := send("POST", "/route-methods/quills/7", "application/json"); res.Code != 405 || res.Header().Get("Content-Type") != "application/json" {
		t.Errorf("JSON 405: %d %v", res.Code, res.Header())
	}
	php.AppDebug = true
	t.Cleanup(func() { php.AppDebug = false })
	if res := send("POST", "/route-methods/quills/7", "text/html"); res.Code != 405 || res.Body.String() == table.Page405 {
		t.Errorf("with APP_DEBUG on, PHP's page is a debug page: %d", res.Code)
	}
}
