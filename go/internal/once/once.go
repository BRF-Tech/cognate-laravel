// Package once is an HTTP/1.1 connection pool that never sends a request twice.
package once

import (
	"context"
	"io"
	"maps"
	"net"
	"net/http"
	"net/http/httptrace"
	"slices"
	"sync/atomic"
)

// Transport is an http.Transport without its own repeats. net/http sends a GET, HEAD or OPTIONS without a
// body, or any request without one that has an Idempotency-Key, again when a connection it has used before
// breaks before the answer's first byte. The server may have run it by then: a GET may write a row.
//
// A server may also close a connection that waits in the pool just as a request takes it. A request without a
// body that never left goes out on another connection, so this is no error.
type Transport struct {
	base *http.Transport
}

// New is a Transport with base's settings, which has a DialContext and speaks plain HTTP.
func New(base *http.Transport) *Transport {
	dial := base.DialContext
	base.DialContext = func(ctx context.Context, network, address string) (net.Conn, error) {
		inner, err := dial(ctx, network, address)
		if err != nil {
			return nil, err
		}
		c := &conn{Conn: inner}
		c.ended.Store(-1)

		return c, nil
	}

	return &Transport{base: base}
}

// attempts is how many connections a request may find closed.
const attempts = 8

// RoundTrip implements http.RoundTripper.
func (t *Transport) RoundTrip(r *http.Request) (*http.Response, error) {
	if r.Body != nil && r.Body != http.NoBody {
		if r.GetBody != nil {
			r = r.WithContext(r.Context())
			r.GetBody = nil
		}

		return t.base.RoundTrip(r)
	}
	for attempt := 1; ; attempt++ {
		var used *conn
		var before int64
		trace := &httptrace.ClientTrace{GotConn: func(info httptrace.GotConnInfo) {
			used = nil
			if c, ok := info.Conn.(*conn); ok && info.Reused {
				used, before = c, c.written.Load()
			}
		}}
		res, err := t.base.RoundTrip(unrepeatable(r.WithContext(httptrace.WithClientTrace(r.Context(), trace))))
		if err == nil || attempt == attempts || used == nil || !used.unsent(before) || r.Context().Err() != nil {
			return res, err
		}
	}
}

// CloseIdleConnections closes the pooled connections that are idle.
func (t *Transport) CloseIdleConnections() {
	t.base.CloseIdleConnections()
}

// unrepeatable makes r, a copy, one that net/http doesn't repeat (http.Request.isReplayable): with a body it
// can't rewind, and without the header under the name it looks for. What is sent stays the same: for these
// methods net/http reads an empty body before it writes the headers, and names have no case. TRACE is left as
// it is: net/http would give it a chunked body, and no route answers it.
func unrepeatable(r *http.Request) *http.Request {
	switch r.Method {
	case "", http.MethodGet, http.MethodHead, http.MethodOptions:
		r.Body, r.GetBody, r.ContentLength = empty{}, nil, 0
	}
	for name, sent := range map[string]string{"Idempotency-Key": "idempotency-key", "X-Idempotency-Key": "x-idempotency-key"} {
		if values, ok := r.Header[name]; ok {
			r.Header = maps.Clone(r.Header)
			delete(r.Header, name)
			r.Header[sent] = slices.Concat(r.Header[sent], values)
		}
	}

	return r
}

// empty is a body net/http doesn't know to be empty.
type empty struct{}

func (empty) Read([]byte) (int, error) { return 0, io.EOF }
func (empty) Close() error             { return nil }

// conn knows whether a request left on it.
type conn struct {
	net.Conn
	// written counts the bytes handed to the connection, before they are.
	written atomic.Int64
	// ended is what written was when the other side closed the connection, -1 before.
	ended atomic.Int64
}

// unsent reports whether the server can't have had a request that took the connection when written was before:
// no byte of it was written, or the server had closed the connection by then.
func (c *conn) unsent(before int64) bool {
	return c.written.Load() == before || c.ended.Load() == before
}

func (c *conn) Write(b []byte) (int, error) {
	c.written.Add(int64(len(b)))
	n, err := c.Conn.Write(b)
	c.written.Add(int64(n - len(b)))

	return n, err
}

func (c *conn) Read(b []byte) (int, error) {
	n, err := c.Conn.Read(b)
	if err != nil {
		c.ended.CompareAndSwap(-1, c.written.Load())
	}

	return n, err
}

// CloseWrite lets a WebSocket's tunnel close one direction.
func (c *conn) CloseWrite() error {
	if half, ok := c.Conn.(interface{ CloseWrite() error }); ok {
		return half.CloseWrite()
	}

	return http.ErrNotSupported
}
