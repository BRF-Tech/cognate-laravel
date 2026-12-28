package bridge

import (
	"bytes"
	"io"
	"net/http"
	"os"
	"strings"
	"testing"
	"time"
)

// However a request is sent to PHP, the same check comes first: nothing refused leaves the app, and an
// upload of unknown length arrives byte for byte.
func TestEveryWayToPHPIsChecked(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("TMPDIR", dir)
	const id = "POST admin/form"
	upload := "--Box\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.bin\"\r\n\r\n" +
		strings.Repeat("0123456789abcde\n", 200_000) + "\r\n--Box--\r\n"

	for name, send := range map[string]func(c *Client, r *http.Request) (*Forwarded, error){
		"by prefix": func(c *Client, r *http.Request) (*Forwarded, error) {
			return c.Forward(t.Context(), r, visitor)
		},
		"by route": func(c *Client, r *http.Request) (*Forwarded, error) {
			return c.ForwardRoute(t.Context(), r, visitor, id)
		},
		"to PHP's router": func(c *Client, r *http.Request) (*Forwarded, error) {
			return c.ForwardRouter(t.Context(), r, visitor, "approx")
		},
		"by the table": func(c *Client, r *http.Request) (*Forwarded, error) {
			return c.ForwardRouted(t.Context(), r, visitor, Routing{Route: id})
		},
		"by the table's fallback": func(c *Client, r *http.Request) (*Forwarded, error) {
			return c.ForwardRouted(t.Context(), r, visitor, Routing{Fallback: "unmatched"})
		},
	} {
		t.Run(name, func(t *testing.T) {
			s := newStandin(t, false)
			c := s.client(t, func(cfg *Config) {
				cfg.Forward = []string{"/admin"}
				cfg.ForwardRoutes = []string{id}
				cfg.ForwardGuard.Uploads = []string{"POST /admin/form"}
			})
			for _, bad := range []struct {
				target, media, body string
				status              int
			}{
				{"/admin/form", "application/json", strings.Repeat("[", 65) + strings.Repeat("]", 65), 400},
				{"/admin/form", "application/x-www-form-urlencoded", "a=%zz", 400},
				{"/admin/form", "text/plain", "a", 415},
				{"/admin/form", "application/x-www-form-urlencoded", "a=" + strings.Repeat("a", 2<<20), 413},
				{"/admin/form.php", "application/x-www-form-urlencoded", "a=1", 400},
			} {
				r := browser("POST", bad.target, strings.NewReader(bad.body))
				r.Header.Set("Content-Type", bad.media)
				if _, err := send(c, r); !isRefused(err, bad.status) {
					t.Errorf("%s %s: %v, not %d", bad.target, bad.media, err, bad.status)
				}
			}
			if sent := len(s.seen()); sent != 0 {
				t.Fatalf("%d refused requests reached PHP", sent)
			}

			r := browser("POST", "/admin/form", io.NopCloser(strings.NewReader(upload)))
			r.ContentLength, r.TransferEncoding = -1, []string{"chunked"}
			r.Header.Set("Content-Type", "multipart/form-data; boundary=Box")
			r.Header.Set("X-Unlisted", "1")
			answer, err := send(c, r)
			if err != nil {
				t.Fatal(err)
			}
			answer.Body.Close()
			sent := s.seen()
			if len(sent) != 1 || !bytes.Equal(sent[0].Body, []byte(upload)) || sent[0].Header.Get("X-Unlisted") != "" {
				t.Errorf("the upload didn't arrive once, whole and without its unknown header")
			}
			// The transport may close the sent file just after the answer arrives.
			files, err := os.ReadDir(dir)
			for end := time.Now().Add(5 * time.Second); len(files) != 0 && time.Now().Before(end); {
				time.Sleep(10 * time.Millisecond)
				files, err = os.ReadDir(dir)
			}
			if err != nil || len(files) != 0 {
				t.Errorf("%d temporary files are left (%v)", len(files), err)
			}
		})
	}
}
