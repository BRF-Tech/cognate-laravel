package apptests

// A request body that stops half-way and goes on later: the app waits for the rest and answers as it
// does when the body comes whole. Laravel Go v0.2.0 has no limit on the wait; v0.4 has one
// (SERVER_BODY_TIMEOUT, 60 seconds, a 408), which the test sets below its pause, so that the new
// answer shows here. PHP has no part in it: the web server in front holds the request until the body
// is whole.

import (
	"errors"
	"fmt"
	"io"
	"net"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
	"time"
)

// post sends POST /route-methods/skiffs (it validates and shows name) with the body cut in two and a
// pause between, and returns the status line and the body of the answer: the headers have a date.
func post(t *testing.T, addr string, pause time.Duration) (status, answer string) {
	t.Helper()
	const body = `{"name":"jib and mainsail"}`
	conn, err := net.Dial("tcp", addr)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = conn.Close() }()
	_, err = fmt.Fprintf(conn, "POST /route-methods/skiffs HTTP/1.1\r\nHost: localhost\r\nAccept: application/json\r\n"+
		"Content-Type: application/json\r\nContent-Length: %d\r\nConnection: close\r\n\r\n%s", len(body), body[:9])
	if err != nil {
		t.Fatal(err)
	}
	if err := conn.SetReadDeadline(time.Now().Add(pause)); err != nil {
		t.Fatal(err)
	}
	early := make([]byte, 4096)
	if n, err := conn.Read(early); !errors.Is(err, os.ErrDeadlineExceeded) {
		t.Fatalf("an answer before the body was whole: %q, %v", early[:n], err)
	}
	if err := conn.SetReadDeadline(time.Now().Add(30 * time.Second)); err != nil {
		t.Fatal(err)
	}
	if _, err := io.WriteString(conn, body[9:]); err != nil {
		t.Fatal(err)
	}
	text, err := io.ReadAll(conn)
	if err != nil {
		t.Fatal(err)
	}
	head, answer, _ := strings.Cut(string(text), "\r\n\r\n")
	status, _, _ = strings.Cut(head, "\r\n")

	return status, answer
}

func TestABodyThatStallsIsWaitedFor(t *testing.T) {
	t.Setenv("SERVER_BODY_TIMEOUT", "1")
	server := httptest.NewServer(routesApp(t))
	defer server.Close()
	addr := strings.TrimPrefix(server.URL, "http://")

	for _, pause := range []time.Duration{10 * time.Millisecond, 3 * time.Second} {
		status, body := post(t, addr, pause)
		if status != "HTTP/1.1 200 OK" || body != "name=jib and mainsail" {
			t.Errorf("after a pause of %s: %s\n%s", pause, status, body)
		}
	}
}
