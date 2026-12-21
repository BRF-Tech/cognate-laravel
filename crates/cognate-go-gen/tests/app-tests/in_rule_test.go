package apptests

// An in: and a not_in: rule: crates/cognate-gen/tests/fixtures/in-rule.json is Laravel's own answers
// to the fixture's controller (in-rule.php writes it).

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
)

func TestValuesInAndNotInAListAnswerAsPHP(t *testing.T) {
	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/in-rule.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []struct {
		Sent   string `json:"sent"`
		Status int    `json:"status"`
		Body   string `json:"body"`
	}
	if err := json.Unmarshal(text, &cases); err != nil {
		t.Fatal(err)
	}
	if len(cases) != 11 {
		t.Fatalf("%d cases, want 11", len(cases))
	}
	app := routesApp(t)
	for _, c := range cases {
		req := httptest.NewRequest("POST", "/route-methods/skiffs", strings.NewReader(c.Sent))
		req.Header.Set("Accept", "application/json")
		req.Header.Set("Content-Type", "application/json")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		if res.Code != c.Status || res.Body.String() != c.Body {
			t.Errorf("%s: %d %s, want %d %s", c.Sent, res.Code, res.Body, c.Status, c.Body)
		}
	}
}
