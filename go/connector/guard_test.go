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

// The signed table carries what PHP's routes read, so there is no other file to install.
func TestTheTableListsWhatPHPReads(t *testing.T) {
	const file = "--Box\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a\"\r\n\r\nx\r\n--Box--\r\n"
	multipart := http.Header{"Content-Type": {"multipart/form-data; boundary=Box"}, "X-Region": {"west"}, "X-Other": {"1"}}
	raw := http.Header{"Content-Type": {"text/plain"}}

	h := newHarnessWithTable(t, nil, nil, func(table map[string]any) {
		table["forward_guard"] = map[string]any{"headers": []string{"x-region"}, "uploads": []string{"POST things"}}
	})
	response, _ := h.do("POST", "/things", strings.NewReader(file), multipart)
	sent := h.php.forwards()
	if response.StatusCode != http.StatusOK || len(sent) != 1 || sent[0].Body != file {
		t.Fatalf("a listed upload: %d and %d forwards", response.StatusCode, len(sent))
	}
	if sent[0].Header.Get("X-Region") != "west" || sent[0].Header.Get("X-Other") != "" {
		t.Errorf("the headers: %v", sent[0].Header)
	}
	for target, header := range map[string]http.Header{"/nowhere": multipart, "/things": raw} {
		if response, _ := h.do("POST", target, strings.NewReader(file), header); response.StatusCode != http.StatusUnsupportedMediaType {
			t.Errorf("%s %s: %d", target, header.Get("Content-Type"), response.StatusCode)
		}
	}
	if len(h.php.forwards()) != 1 {
		t.Error("a refused request reached PHP")
	}

	// A table from before the list: the start says so, and what passed keeps passing.
	h = newHarness(t, nil)
	if !strings.Contains(h.logs.String(), "the table doesn't list the PHP routes that take files or raw bodies") {
		t.Errorf("the log: %s", h.logs.String())
	}
	for _, header := range []http.Header{multipart, raw} {
		if response, _ := h.do("POST", "/things", strings.NewReader(file), header); response.StatusCode != http.StatusOK {
			t.Errorf("without a list, %s: %d", header.Get("Content-Type"), response.StatusCode)
		}
	}
	for _, sent := range h.php.forwards() {
		if sent.Header.Get("X-Region") != "" {
			t.Error("without a list, an unknown header reached PHP")
		}
	}
}
