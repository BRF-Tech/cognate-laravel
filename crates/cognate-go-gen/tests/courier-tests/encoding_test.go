package php

import (
	"bytes"
	"compress/gzip"
	"compress/zlib"
	"errors"
	"github.com/andybalholm/brotli"
	"github.com/klauspost/compress/zstd"
	"io"
	"net/http"
	"net/http/httptest"
	"strconv"
	"testing"
)

func TestQueuedJobsDecompressionLimit(t *testing.T) {
	const limit = 1 << 16
	data := bytes.Repeat([]byte("x"), limit)
	for _, name := range []string{"gzip", "deflate", "br", "zstd"} {
		t.Run(name, func(t *testing.T) {
			var buf bytes.Buffer
			var w io.WriteCloser
			switch name {
			case "gzip":
				w = gzip.NewWriter(&buf)
			case "deflate":
				w = zlib.NewWriter(&buf)
			case "br":
				w = brotli.NewWriter(&buf)
			case "zstd":
				z, err := zstd.NewWriter(&buf)
				if err != nil {
					t.Fatal(err)
				}
				w = z
			}
			if _, err := w.Write(data); err != nil {
				t.Fatal(err)
			}
			if err := w.Close(); err != nil {
				t.Fatal(err)
			}
			if buf.Len() >= limit/10 {
				t.Fatal("expected a small compressed body")
			}
			if got, err := decodeHTTPBody(name, buf.Bytes(), limit); err != nil || !bytes.Equal(got, data) {
				t.Fatalf("at limit: %d bytes, %v", len(got), err)
			}
			got, err := decodeHTTPBody(name, buf.Bytes(), limit-1)
			if got != nil || !errors.Is(err, errHTTPBodyLimit) {
				t.Fatalf("past limit: %d bytes, %v", len(got), err)
			}
			var ex *Exception
			if !errors.As(unread(200, err), &ex) || ex.Classes[0] != "Error" {
				t.Fatal("expected PHP memory error")
			}
		})
	}
}

func TestQueuedJobsDecodePartnerResponsesTruncatedZstd(t *testing.T) {
	// curl streams the available prefix even when a later block runs short.
	const frame = "\x28\xb5\x2f\xfd\x20\x06\x31\x00\x00packed"
	const split = "\x28\xb5\x2f\xfd\x20\x06\x18\x00\x00pac\x19\x00\x00ked"
	for input, want := range map[string]string{
		frame + frame[:len(frame)-2]: "packedpack",
		frame + frame[:4]:            "packed",
		split:                        "packed",
		split[:len(split)-2]:         "pack",
	} {
		got, err := decoded("zstd", []byte(input))
		if err != nil || string(got) != want {
			t.Errorf("body %q, error %v, want %q", got, err, want)
		}
		if _, err := decodeHTTPBody("zstd", []byte(input), int64(len(want)-1)); !errors.Is(err, errHTTPBodyLimit) {
			t.Errorf("expected the response size limit, got %v", err)
		}
	}
}

func TestQueuedJobsDecodePartnerResponses(t *testing.T) {
	// Independent single-block frames containing "packed".
	for name, frame := range map[string]string{
		"br":   "\x8b\x02\x80packed\x03",
		"zstd": "\x28\xb5\x2f\xfd\x20\x06\x31\x00\x00packed",
	} {
		t.Run(name, func(t *testing.T) {
			var stacked bytes.Buffer
			zip := gzip.NewWriter(&stacked)
			if _, err := io.WriteString(zip, frame); err != nil {
				t.Fatal(err)
			}
			if err := zip.Close(); err != nil {
				t.Fatal(err)
			}
			truncated, twice, secondError := "packe", "", ConnectionExceptionClasses[0]
			if name == "zstd" {
				truncated, twice, secondError = "pack", "packedpacked", ""
			}
			for _, tc := range []struct {
				encoding, body  string
				status          int
				want, exception string
			}{
				{name, frame, 200, "packed", ""},
				{name + ", gzip", stacked.String(), 200, "packed", ""},
				{name, frame, 503, "packed", ""},
				{name, "", 200, "", ""},
				{name, frame[:len(frame)-2], 200, truncated, ""},
				{name, frame + frame, 200, twice, secondError},
				{name, frame + "junk", 200, "", ConnectionExceptionClasses[0]},
				{name, "\xff\xff\xff\xff\xff", 200, "", ConnectionExceptionClasses[0]},
				{name, "\xff\xff\xff\xff\xff", 503, "", requestExceptionClasses[0]},
			} {
				server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
					w.Header().Set("Content-Encoding", tc.encoding)
					w.Header().Set("Content-Length", strconv.Itoa(len(tc.body)))
					w.WriteHeader(tc.status)
					_, _ = io.WriteString(w, tc.body)
				}))
				answer, err := NewHTTPRequest("GET", server.URL).Send(t.Context())
				server.Close()
				if tc.exception != "" {
					var ex *Exception
					if !errors.As(err, &ex) || len(ex.Classes) == 0 || ex.Classes[0] != tc.exception {
						t.Fatalf("status %d: expected %s, got %v", tc.status, tc.exception, err)
					}
					continue
				}
				if err != nil {
					t.Fatalf("status %d, encoding %s: %v", tc.status, tc.encoding, err)
				}
				if answer.Status() != int64(tc.status) || answer.Body() != tc.want ||
					answer.Header("Content-Encoding") != "" || answer.Header("Content-Length") != "" ||
					answer.Header("X-Encoded-Content-Encoding") != tc.encoding ||
					answer.Header("X-Encoded-Content-Length") != strconv.Itoa(len(tc.body)) {
					t.Fatalf("status %d, encoding %s: body %q, want %q or headers differ", tc.status, tc.encoding, answer.Body(), tc.want)
				}
			}
		})
	}
}
