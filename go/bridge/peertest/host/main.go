// Command host serves the textkit package (../textkit) to the PHP and Rust apps of the bridge's
// end-to-end test, as a Go package host: bridge.NewHost with the adapters `cargo cognate bridge
// adapters --host go` wrote from ../bridge-adapters.json.
//
//	APP_KEY=base64:... host -listen 127.0.0.1:8097
//
// It runs as one process, so its store is declared shared (bridge.SharedStore); a host with more
// processes needs a database or Redis store. The record method stands for a package that writes
// the app's database; this host has no app, so its AppContext is the context itself.
package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"log/slog"
	"net"
	"net/http"
	"os"
	"strings"
	"time"

	"go.laravel.com/cache"

	"github.com/brf-tech/cognate-laravel/go/bridge"
	"github.com/brf-tech/cognate-laravel/go/bridge/peertest/adapters"
)

func main() {
	listen := flag.String("listen", "127.0.0.1:8097", "the address to listen on (host:port), or unix:/path.sock")
	flag.Parse()

	host, err := bridge.NewHost(bridge.HostConfig{
		Store:      bridge.SharedStore(cache.NewMemoryStore()),
		AppContext: func(ctx context.Context) context.Context { return ctx },
		Logger:     slog.New(slog.NewTextHandler(os.Stderr, nil)),
	}, os.Getenv("APP_KEY"), adapters.Adapters())
	if err != nil {
		fmt.Fprintln(os.Stderr, "host:", err)
		os.Exit(1)
	}

	network, address := "tcp", *listen
	if path, ok := strings.CutPrefix(*listen, "unix:"); ok {
		network, address = "unix", path
	}
	listener, err := net.Listen(network, address)
	if err != nil {
		fmt.Fprintln(os.Stderr, "host:", err)
		os.Exit(1)
	}
	fmt.Printf("serving textkit on %s (schema %s)\n", *listen, host.SchemaDigest())
	server := &http.Server{Handler: host, ReadHeaderTimeout: 10 * time.Second}
	if err := server.Serve(listener); err != nil && !errors.Is(err, http.ErrServerClosed) {
		fmt.Fprintln(os.Stderr, "host:", err)
		os.Exit(1)
	}
}
