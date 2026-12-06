package connector

import (
	"bytes"
	"errors"
	"io"
	"net/http"
)

// body is a request's body that the connector may read part or all of before it sends it: to
// find a POST's method override, or to hold it whole so a rerouted request can be sent again.
type body struct {
	src io.ReadCloser
	// length is the declared Content-Length, -1 when unknown (chunked).
	length int64
	buf    []byte
	// eof says buf is the whole body.
	eof bool
	err error
}

func newBody(src io.ReadCloser, length int64) *body {
	if src == nil || src == http.NoBody || length == 0 {
		return &body{src: http.NoBody, length: 0, eof: true}
	}

	return &body{src: src, length: length}
}

// fill reads until buf holds more than n bytes or the body ends.
func (b *body) fill(n int64) error {
	if b.err != nil {
		return b.err
	}
	chunk := make([]byte, 32<<10)
	for !b.eof && int64(len(b.buf)) <= n {
		read, err := b.src.Read(chunk)
		b.buf = append(b.buf, chunk[:read]...)
		if errors.Is(err, io.EOF) {
			b.eof = true
		} else if err != nil {
			b.err = err

			return err
		}
	}

	return nil
}

// Peek implements Peeker: up to n bytes, and whether they are the whole body.
func (b *body) Peek(n int64) ([]byte, bool, error) {
	if b.length > n {
		return nil, false, nil
	}
	if err := b.fill(n); err != nil {
		return nil, false, err
	}
	if b.eof && int64(len(b.buf)) <= n {
		return b.buf, true, nil
	}

	return nil, false, nil
}

// whole reports whether the body is held whole, reading it when it is at most n bytes.
func (b *body) whole(n int64) bool {
	_, whole, err := b.Peek(n)

	return err == nil && whole
}

// reader is the body to send: what was read, then the rest. A body held whole can be sent again.
func (b *body) reader() io.ReadCloser {
	if b.eof {
		return io.NopCloser(bytes.NewReader(b.buf))
	}

	return struct {
		io.Reader
		io.Closer
	}{io.MultiReader(bytes.NewReader(b.buf), b.src), b.src}
}

// contentLength is the length to send: the declared one, the held one, or -1 (unknown).
func (b *body) contentLength() int64 {
	switch {
	case b.length >= 0:
		return b.length
	case b.eof:
		return int64(len(b.buf))
	default:
		return -1
	}
}
