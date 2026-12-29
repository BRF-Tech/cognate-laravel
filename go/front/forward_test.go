package front

import (
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/brf-tech/cognate-laravel/go/bridge"
)

const appKey = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="

// The choice reads up to 1 MiB of a form for its _method, and the check before PHP reads it all, into a
// temporary file when it is multipart. PHP still gets every byte, once.
func TestABodyReadForItsMethodReachesPHPWhole(t *testing.T) {
	key, err := bridge.DeriveKey(appKey)
	if err != nil {
		t.Fatal(err)
	}
	var got []string
	php := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		got = append(got, string(body))
		w.Header().Set(bridge.HeaderSignature, key.Sign(bridge.ForwardResponsePayload(r.Header.Get(bridge.HeaderNonce), http.StatusOK)))
	}))
	defer php.Close()
	cfg := bridge.DefaultConfig(php.URL)
	cfg.ForwardRoutes = []string{"PUT posts/{post}"}
	cfg.ForwardGuard.Uploads = []string{"POST /posts/{post}"}
	client, err := bridge.New(cfg, appKey)
	if err != nil {
		t.Fatal(err)
	}
	defer client.CloseIdleConnections()
	rs, err := New(routes, "")
	if err != nil {
		t.Fatal(err)
	}

	const form = "application/x-www-form-urlencoded"
	multipart := func(size int) string {
		return "--Box\r\nContent-Disposition: form-data; name=\"_method\"\r\n\r\nPUT\r\n" +
			"--Box\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a\"\r\n\r\n" +
			strings.Repeat("a", size) + "\r\n--Box--\r\n"
	}
	visitor := bridge.ClientInfo{IP: "203.0.113.9", Host: "localhost"}
	for _, c := range []struct {
		name, media, body string
		want              Choice
		status            int
	}{
		{"a form read whole", form, "_method=PUT&a=" + strings.Repeat("a", 1000), Choice{Route: "PUT posts/{post}"}, 0},
		{"a form over the read", form, "_method=PUT&a=" + strings.Repeat("a", overrideBody), Choice{Router: "approx"}, 0},
		{"a form over the check's limit", form, "_method=PUT&a=" + strings.Repeat("a", 2<<20), Choice{Router: "approx"}, 413},
		{"an upload read whole", "multipart/form-data; boundary=Box", multipart(1000), Choice{Route: "PUT posts/{post}"}, 0},
		{"an upload over both", "multipart/form-data; boundary=Box", multipart(3 << 20), Choice{Router: "approx"}, 0},
	} {
		for _, chunked := range []bool{false, true} {
			got = nil
			r := httptest.NewRequest(http.MethodPost, "/posts/7", strings.NewReader(c.body))
			r.Header.Set("Content-Type", c.media)
			if chunked {
				r.ContentLength, r.TransferEncoding = -1, []string{"chunked"}
			}
			choice := rs.Choose(r, "localhost", false)
			if choice != c.want {
				t.Errorf("%s: %+v, not %+v", c.name, choice, c.want)
			}
			var answer *bridge.Forwarded
			if choice.Route != "" {
				answer, err = client.ForwardRoute(t.Context(), r, visitor, choice.Route)
			} else {
				answer, err = client.ForwardRouter(t.Context(), r, visitor, choice.Router)
			}
			if answer != nil {
				answer.Body.Close()
			}
			if c.status != 0 {
				if refused, ok := err.(*bridge.RefusedError); !ok || refused.Status != c.status || len(got) != 0 {
					t.Errorf("%s (chunked %v): %v and %d forwards, not %d", c.name, chunked, err, len(got), c.status)
				}
			} else if err != nil || len(got) != 1 || got[0] != c.body {
				t.Errorf("%s (chunked %v): PHP didn't get the body once and whole (%v, %d forwards)", c.name, chunked, err, len(got))
			}
		}
	}
}
