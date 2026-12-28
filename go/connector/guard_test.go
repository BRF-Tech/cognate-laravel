package connector

import (
	"bytes"
	"io"
	"log/slog"
	"net/http"
	"strings"
	"testing"
)

// Every request the connector sends PHP is checked, whoever its table names, and checked once.
func TestEveryRequestForPHPIsCheckedOnce(t *testing.T) {
	var logs bytes.Buffer
	before := slog.Default()
	slog.SetDefault(slog.New(slog.NewTextHandler(&logs, nil)))
	defer slog.SetDefault(before)

	h := newHarness(t, nil)
	h.rust.answer = h.rust.reroute
	for _, c := range []struct{ way, method, target string }{
		{"its route", "POST", "/things"},
		{"a package prefix", "POST", "/admin/save"},
		{"no route", "POST", "/nowhere"},
		{"a reroute", "PUT", "/things/7"},
	} {
		send := func(body string) (*http.Response, []seenForward) {
			from := len(h.php.forwards())
			response, _ := h.do(c.method, c.target, io.MultiReader(strings.NewReader(body)), http.Header{"Content-Type": {"application/json"}})

			return response, h.php.forwards()[from:]
		}
		logs.Reset()
		response, sent := send(`{"a": 1`)
		if response.StatusCode != http.StatusBadRequest || len(sent) != 0 {
			t.Errorf("%s: %d and %d forwards", c.way, response.StatusCode, len(sent))
		}
		if checks := strings.Count(logs.String(), "PHP forward refused"); checks != 1 {
			t.Errorf("%s: checked %d times", c.way, checks)
		}
		response, sent = send(`{"a": 1}`)
		if response.StatusCode != http.StatusOK || len(sent) != 1 || sent[0].Body != `{"a": 1}` {
			t.Errorf("%s: %d and %d forwards", c.way, response.StatusCode, len(sent))
		}
	}

	// A request a generated app answers isn't PHP's to refuse.
	h.rust.answer = func(w http.ResponseWriter, _ *http.Request) { w.WriteHeader(http.StatusOK) }
	response, _ := h.do("PUT", "/things/7", strings.NewReader(`{"a": 1`), http.Header{"Content-Type": {"application/json"}})
	if _, body := h.rust.seen(); response.StatusCode != http.StatusOK || body != `{"a": 1` {
		t.Errorf("the generated app's own request: %d %q", response.StatusCode, body)
	}
}
