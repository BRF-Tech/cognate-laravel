package apptests

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"strings"
	"testing"

	"app/php"

	"go.laravel.com/web"
)

func TestRequestMergeMatchesPHP(t *testing.T) {
	raw, err := os.ReadFile("../../../cognate-gen/tests/fixtures/request-merge.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases map[string]json.RawMessage
	if err := json.Unmarshal(raw, &cases); err != nil {
		t.Fatal(err)
	}
	for _, row := range [][4]string{
		{"GET", "GET", "", ""},
		{"POST", "POST", "application/x-www-form-urlencoded", "code=body"},
		{"JSON", "POST", "application/json", `{"code":"body"}`},
	} {
		hr := httptest.NewRequest(row[1], "/?code=query&other=keep", strings.NewReader(row[3]))
		hr.Header.Set("Content-Type", row[2])
		r := web.NewRequest(hr)
		r.SetLimits(web.Limits{Body: 2 << 20, Uploads: 16 << 20, Fields: 1000, Files: 20})
		before, _ := php.InputValue(r, "code")
		r = php.MergeInput(r, php.Object{{Key: "code", Value: "new"}, {Key: "copy", Value: before}, {Key: "empty", Value: ""}, {Key: "flag", Value: false}})
		r = php.MergeInput(r, php.Object{{Key: "code", Value: " final "}, {Key: "n", Value: int64(7)}, {Key: "nullable", Value: nil}})
		rules := php.RuleSet{Fields: []php.RuleField{
			{Key: "code", Rules: []string{"required", "string"}},
			{Key: "n", Rules: []string{"required", "integer"}},
			{Key: "flag", Rules: []string{"boolean"}},
		}}
		valid, err := rules.Validate(r)
		if err != nil {
			t.Fatal(err)
		}
		code, _ := php.InputValue(r, "code")
		copied, _ := php.InputValue(r, "copy")
		var queryCopy any
		if text := php.QueryText(r, "copy"); text != nil {
			queryCopy = *text
		}
		got := php.JSONEncode([]any{
			before, code, *php.QueryText(r, "code"), php.AllInput(r), valid.Array(),
			code, copied, queryCopy, php.InputFilled(php.InputOpt(r, "empty")),
			php.InputFilled(php.InputOpt(r, "flag")), php.FilterBool(php.InputScalar(r, "flag")),
			php.InputInteger(php.InputOpt(r, "n"), 0), php.InputInteger(php.InputOpt(r, "nullable"), 9),
		}, 0)
		want, err := php.DecodeJSON(string(cases[row[0]]))
		if err != nil {
			t.Fatal(err)
		}
		if got != php.JSONEncode(want, 0) {
			t.Errorf("%s got %s, PHP has %s", row[0], got, cases[row[0]])
		}
	}
}
