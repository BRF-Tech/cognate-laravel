package apptests

// What the generated views take from PHP, against PHP's own answers:
// php/tests/fixtures/view-comparisons.json.

import (
	"encoding/json"
	"os"
	"strconv"
	"testing"
	"testing/fstest"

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
