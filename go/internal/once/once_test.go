package once

import (
	"bufio"
	"context"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/http/httptrace"
	"slices"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

// app is a server whose connections the test may close, with the requests it had.
type app struct {
	*httptest.Server
	mu    sync.Mutex
	seen  []*http.Request
	conns []net.Conn
}

func newApp(t *testing.T) *app {
	a := &app{}
	a.Server = httptest.NewUnstartedServer(http.HandlerFunc(func(_ http.ResponseWriter, r *http.Request) {
		a.mu.Lock()
		defer a.mu.Unlock()
		a.seen = append(a.seen, r)
	}))
	a.Config.ConnState = func(c net.Conn, state http.ConnState) {
		if state == http.StateNew {
			a.mu.Lock()
			defer a.mu.Unlock()
			a.conns = append(a.conns, c)
		}
	}
	a.Start()
	t.Cleanup(a.Close)

	return a
}

func (a *app) hangUp() {
	a.mu.Lock()
	defer a.mu.Unlock()
	for _, c := range a.conns {
		c.Close()
	}
	a.conns = nil
}

func transport(dial func(context.Context, string, string) (net.Conn, error)) *Transport {
	return New(&http.Transport{DialContext: dial, DisableCompression: true})
}

func ask(t *testing.T, tr *Transport, ctx context.Context, method, url string, header http.Header) error {
	t.Helper()
	r, err := http.NewRequestWithContext(ctx, method, url, nil)
	if err != nil {
		t.Fatal(err)
	}
	if header != nil {
		r.Header = header
	}
	res, err := tr.RoundTrip(r)
	if err != nil {
		return err
	}
	_, _ = io.Copy(io.Discard, res.Body)

	return res.Body.Close()
}

// A server that closes a connection as a request takes it hasn't had the request: it goes out on another one.
func TestARequestThatNeverLeftGoesOutOnAnotherConnection(t *testing.T) {
	a := newApp(t)
	tr := transport((&net.Dialer{}).DialContext)
	reused := 0
	closing := httptrace.WithClientTrace(context.Background(), &httptrace.ClientTrace{GotConn: func(info httptrace.GotConnInfo) {
		if info.Reused {
			reused++
			a.hangUp()
			time.Sleep(50 * time.Millisecond)
		}
	}})
	for _, method := range []string{"GET", "HEAD", "OPTIONS", "DELETE", "POST"} {
		for _, ctx := range []context.Context{context.Background(), closing} {
			if err := ask(t, tr, ctx, method, a.URL, nil); err != nil {
				t.Errorf("%s: %v", method, err)
			}
		}
	}
	if reused != 5 || len(a.seen) != 10 {
		t.Errorf("%d connections closed, %d requests", reused, len(a.seen))
	}
}

// failing is a connection that takes no byte once it is broken.
type failing struct {
	net.Conn
	broken *bool
}

func (f failing) Write(b []byte) (int, error) {
	if *f.broken {
		*f.broken = false

		return 0, io.ErrClosedPipe
	}

	return f.Conn.Write(b)
}

func TestARequestWithNoByteWrittenGoesOutAgain(t *testing.T) {
	a := newApp(t)
	broken := false
	tr := transport(func(ctx context.Context, network, address string) (net.Conn, error) {
		c, err := (&net.Dialer{}).DialContext(ctx, network, address)

		return failing{c, &broken}, err
	})
	for range 2 {
		if err := ask(t, tr, context.Background(), "GET", a.URL, nil); err != nil {
			t.Error(err)
		}
		broken = true
	}
	if len(a.seen) != 2 {
		t.Errorf("%d requests", len(a.seen))
	}
}

// What keeps net/http from repeating a request isn't on the wire.
func TestTheServerSeesTheRequestAsItWas(t *testing.T) {
	a := newApp(t)
	tr := transport((&net.Dialer{}).DialContext)
	header := http.Header{"Idempotency-Key": {"k"}}
	for _, method := range []string{"GET", "HEAD", "OPTIONS", "PUT"} {
		if err := ask(t, tr, context.Background(), method, a.URL, header); err != nil {
			t.Fatal(err)
		}
		r := a.seen[len(a.seen)-1]
		length := r.Header.Get("Content-Length")
		if method == "PUT" {
			length = ""
		}
		if r.Method != method || len(r.TransferEncoding) > 0 || length != "" || r.ContentLength != 0 || r.Header.Get("Idempotency-Key") != "k" {
			t.Errorf("%s: %s %v %v", method, r.Method, r.TransferEncoding, r.Header)
		}
	}
	if len(header) != 1 || header.Get("Idempotency-Key") != "k" {
		t.Errorf("the caller's headers are %v now", header)
	}
}

// halfClosed is a connection whose server stops to answer as the second request is written, and reads on. The
// client sees the end first, then writes.
type halfClosed struct {
	net.Conn
	stop        func()
	writes      atomic.Int64
	ended, sent chan struct{}
	once        sync.Once
}

func (c *halfClosed) Read(b []byte) (int, error) {
	n, err := c.Conn.Read(b)
	if err != nil {
		c.once.Do(func() { close(c.ended) })
	}

	return n, err
}

func (c *halfClosed) Write(b []byte) (int, error) {
	if c.writes.Add(1) != 2 {
		return c.Conn.Write(b)
	}
	defer close(c.sent)
	c.stop()
	<-c.ended
	time.Sleep(5 * time.Millisecond)

	return c.Conn.Write(b)
}

func (c *halfClosed) Close() error {
	if c.writes.Load() == 2 {
		<-c.sent
	}

	return c.Conn.Close()
}

// The end of a server's answers says nothing about a request that was written: it isn't sent again.
func TestAServerThatStillReadsHasARequestOnce(t *testing.T) {
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	accepted := make(chan *net.TCPConn, 4)
	seen := make(chan string, 8)
	go func() {
		for {
			c, err := listener.Accept()
			if err != nil {
				return
			}
			accepted <- c.(*net.TCPConn)
			go func() {
				defer c.Close()
				in := bufio.NewReader(c)
				for {
					r, err := http.ReadRequest(in)
					if err != nil {
						return
					}
					seen <- r.URL.Path
					_, _ = io.WriteString(c, "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
				}
			}()
		}
	}()
	tr := transport(func(ctx context.Context, network, address string) (net.Conn, error) {
		c, err := (&net.Dialer{}).DialContext(ctx, network, address)
		if err != nil {
			return nil, err
		}
		server := <-accepted

		return &halfClosed{Conn: c, stop: func() { _ = server.CloseWrite() }, ended: make(chan struct{}), sent: make(chan struct{})}, nil
	})
	if err := ask(t, tr, context.Background(), "GET", "http://"+listener.Addr().String()+"/first", nil); err != nil {
		t.Fatal(err)
	}
	if ask(t, tr, context.Background(), "GET", "http://"+listener.Addr().String()+"/second", nil) == nil {
		t.Error("a request without an answer is no error")
	}
	time.Sleep(50 * time.Millisecond)
	var paths []string
	for len(seen) > 0 {
		paths = append(paths, <-seen)
	}
	if !slices.Equal(paths, []string{"/first", "/second"}) {
		t.Errorf("the server had %q", paths)
	}
}

func TestTraceIsntSent(t *testing.T) {
	a := newApp(t)
	if err := ask(t, transport((&net.Dialer{}).DialContext), context.Background(), "TRACE", a.URL, nil); err == nil || len(a.seen) > 0 {
		t.Errorf("%v, and the app had %d requests", err, len(a.seen))
	}
}
