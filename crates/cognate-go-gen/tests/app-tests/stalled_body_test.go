package apptests

// Send the golden app a partial JSON body over TCP. A client deadline or a closed
// connection cannot stand in for the server's HTTP timeout response.
import (
	"bufio"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"strconv"
	"testing"
	"time"
)

func post(t *testing.T, addr string, pause time.Duration, want int) {
	t.Helper()
	const body = `{"name":"jib and mainsail"}`
	conn, err := net.DialTimeout("tcp", addr, 3*time.Second)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = conn.Close() }()
	deadline := time.Now().Add(8 * time.Second)
	if err := conn.SetDeadline(deadline); err != nil {
		t.Fatal(err)
	}
	reader := bufio.NewReader(conn)
	started := time.Now()
	_, err = fmt.Fprintf(conn, "POST /route-methods/skiffs HTTP/1.1\r\nHost: localhost\r\nAccept: application/json\r\n"+
		"Content-Type: application/json\r\nContent-Length: %d\r\nConnection: close\r\n\r\n%s", len(body), body[:9])
	if err != nil {
		t.Fatal(err)
	}
	if want == http.StatusRequestTimeout {
		// Leave the rest unsent. Peek preserves the first byte for ReadResponse.
		if _, err := reader.Peek(1); err != nil {
			t.Fatalf("waiting for HTTP 408: %v", err)
		}
		if elapsed := time.Since(started); elapsed < pause {
			t.Fatalf("response started after %s, before the %s timeout", elapsed, pause)
		}
	} else {
		if err := conn.SetReadDeadline(time.Now().Add(pause)); err != nil {
			t.Fatal(err)
		}
		if data, err := reader.Peek(1); len(data) != 0 || !errors.Is(err, os.ErrDeadlineExceeded) {
			t.Fatalf("expected silence while the body was incomplete, got %q, %v", data, err)
		}
		if err := conn.SetReadDeadline(deadline); err != nil {
			t.Fatal(err)
		}
		if _, err := io.WriteString(conn, body[9:]); err != nil {
			t.Fatal(err)
		}
	}

	response, err := http.ReadResponse(reader, &http.Request{Method: http.MethodPost})
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = response.Body.Close() }()
	answer, err := io.ReadAll(response.Body)
	if err != nil {
		t.Fatal(err)
	}
	if response.StatusCode != want {
		t.Fatalf("got %s with body %q, want HTTP %d", response.Status, answer, want)
	}
	if want == http.StatusOK && string(answer) != "name=jib and mainsail" {
		t.Errorf("unexpected response body %q", answer)
	}
}

func TestABodyThatStallsIsWaitedFor(t *testing.T) {
	for _, tc := range []struct {
		name    string
		seconds int
		pause   time.Duration
		want    int
	}{
		{"short", 1, 10 * time.Millisecond, http.StatusOK},
		{"timeout", 1, time.Second, http.StatusRequestTimeout},
		{"disabled", 0, 1500 * time.Millisecond, http.StatusOK},
	} {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("SERVER_BODY_TIMEOUT", strconv.Itoa(tc.seconds))
			app := routesApp(t)
			if got := app.Config().Server.BodyTimeout; got != time.Duration(tc.seconds)*time.Second {
				t.Fatalf("SERVER_BODY_TIMEOUT=%d loaded as %s", tc.seconds, got)
			}
			server := httptest.NewServer(app)
			defer server.Close()
			post(t, server.Listener.Addr().String(), tc.pause, tc.want)
		})
	}
}
