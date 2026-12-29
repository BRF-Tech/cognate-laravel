// Command cognate-connector is Cognate's connector (Cognate docs/connector.md): it routes every
// request between the PHP app and the generated apps by a signed routing table.
//
//	cognate-connector serve                       the connector (COGNATE_CONNECTOR_* variables)
//	cognate-connector table sign  [options]       complete and sign a compiled table (APP_KEY)
//	cognate-connector table check --table <file>  verify a signed table (APP_KEY, APP_PREVIOUS_KEYS)
//	cognate-connector version                     the version it was built from
package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"os"
	"os/signal"
	"runtime/debug"
	"strings"
	"syscall"
	"time"

	"github.com/brf-tech/cognate-laravel/go/bridge"
	"github.com/brf-tech/cognate-laravel/go/connector"
)

const usage = `cognate-connector: routes requests between the PHP app and the generated apps by a signed table

USAGE:
    cognate-connector serve
    cognate-connector table sign --in <compiled> --out <signed> --app <name>=<url> ... [OPTIONS]
    cognate-connector table check --table <signed>
    cognate-connector version

serve reads COGNATE_CONNECTOR_LISTEN, COGNATE_CONNECTOR_TABLE, COGNATE_CONNECTOR_TRUSTED_PROXIES,
COGNATE_CONNECTOR_TIMEOUT, COGNATE_CONNECTOR_HEALTH_INTERVAL, COGNATE_CONNECTOR_DOWN_AFTER,
COGNATE_CONNECTOR_MAX_BODY, COGNATE_CONNECTOR_REPLAY_MAX_BODY, COGNATE_CONNECTOR_PHP_CONCURRENCY,
COGNATE_CONNECTOR_PHP_MAX_INPUT_VARS, COGNATE_CONNECTOR_REPLAY, COGNATE_CONNECTOR_REPLAY_MARKER,
COGNATE_CONNECTOR_LOG_LEVEL, APP_KEY, APP_PREVIOUS_KEYS and APP_ENV. A table that doesn't verify refuses the start.

table sign completes what cargo cognate connector-table compiled and signs it with APP_KEY:
    --app <name>=<url>         an owner's address: php (the bridge's forward) and each generated
                               app (a plain upstream): unix:///path.sock or http://host:port
    --prefix php=<prefix>      the PHP bridge's route prefix [default: _cognate-bridge]
    --health <name>=<path>     an upstream's health path [default: a TCP connect]
    --audience <name>=<name>   an upstream's bridge audience [default: rust -> laravel-rust]
    --version <n>              the table's version [default: the Unix time]

Docs: https://github.com/brf-tech/cognate-laravel/blob/main/docs/connector.md
`

func main() {
	os.Exit(run(os.Args[1:], os.Stdout, os.Stderr))
}

func run(args []string, stdout, stderr io.Writer) int {
	switch {
	case len(args) == 0 || args[0] == "help" || args[0] == "-h" || args[0] == "--help":
		fmt.Fprint(stdout, usage)

		return 0
	case args[0] == "version" || args[0] == "--version" || args[0] == "-version":
		version := "unknown"
		if build, ok := debug.ReadBuildInfo(); ok && build.Main.Version != "" {
			version = strings.TrimPrefix(build.Main.Version, "v")
		}
		fmt.Fprintln(stdout, "cognate-connector", version)

		return 0
	case args[0] == "serve" && len(args) == 1:
		return serve(stderr)
	case args[0] == "table" && len(args) > 1 && args[1] == "sign":
		return sign(args[2:], stdout, stderr)
	case args[0] == "table" && len(args) > 1 && args[1] == "check":
		return check(args[2:], stdout, stderr)
	}
	fmt.Fprint(stderr, usage)

	return 2
}

func serve(stderr io.Writer) int {
	levels := map[string]slog.Level{"": slog.LevelInfo, "info": slog.LevelInfo, "debug": slog.LevelDebug, "warn": slog.LevelWarn, "error": slog.LevelError}
	level, ok := levels[os.Getenv("COGNATE_CONNECTOR_LOG_LEVEL")]
	if !ok {
		fmt.Fprintln(stderr, "COGNATE_CONNECTOR_LOG_LEVEL: debug, info, warn or error")

		return 2
	}
	logger := slog.New(slog.NewJSONHandler(stderr, &slog.HandlerOptions{Level: level}))
	cfg, err := connector.ConfigFromEnv(os.Getenv)
	if err != nil {
		logger.Error("not starting", "error", err)

		return 2
	}
	cfg.Logger = logger
	c, err := connector.New(cfg)
	if err != nil {
		logger.Error("not starting", "error", err)

		return 1
	}
	listener, err := connector.Listen(cfg.Listen)
	if err != nil {
		logger.Error("not starting", "error", err)

		return 1
	}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	c.Start(ctx)
	server := &http.Server{Handler: c, ReadHeaderTimeout: 30 * time.Second}
	done := make(chan error, 1)
	go func() { done <- server.Serve(listener) }()
	logger.Info("listening", "address", cfg.Listen, "table_version", c.Table().Version, "table_digest", c.Table().Digest, "routes", len(c.Table().Routes))
	select {
	case err := <-done:
		logger.Error("the server stopped", "error", err)

		return 1
	case <-ctx.Done():
	}
	shutdown, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	if err := server.Shutdown(shutdown); err != nil {
		logger.Warn("shutdown", "error", err)
	}

	return 0
}

// pairs is a repeatable name=value flag.
type pairs map[string]string

func (p pairs) String() string {
	return fmt.Sprint(map[string]string(p))
}

func (p pairs) Set(value string) error {
	name, v, ok := strings.Cut(value, "=")
	if !ok || name == "" || v == "" {
		return errors.New("write name=value")
	}
	if _, seen := p[name]; seen {
		return fmt.Errorf("%s is given twice", name)
	}
	p[name] = v

	return nil
}

// defaultAudiences are the bridge audiences of the known generated apps.
var defaultAudiences = map[string]string{"rust": bridge.AudienceRust, "go": bridge.AudienceGo}

func sign(args []string, stdout, stderr io.Writer) int {
	flags := flag.NewFlagSet("table sign", flag.ContinueOnError)
	flags.SetOutput(stderr)
	in := flags.String("in", "", "the compiled table")
	out := flags.String("out", "", "where to write the signed table")
	version := flags.Int64("version", time.Now().Unix(), "the table's version")
	apps, prefixes, health, audiences := pairs{}, pairs{}, pairs{}, pairs{}
	flags.Var(apps, "app", "name=url")
	flags.Var(prefixes, "prefix", "php=prefix")
	flags.Var(health, "health", "name=path")
	flags.Var(audiences, "audience", "name=audience")
	if err := flags.Parse(args); err != nil || *in == "" || *out == "" || len(apps) == 0 {
		fmt.Fprintln(stderr, "table sign needs --in, --out and --app")

		return 2
	}
	appKey := os.Getenv("APP_KEY")
	keys, err := connector.TableKeys(appKey, nil)
	if err != nil {
		fmt.Fprintln(stderr, "error:", err)

		return 2
	}
	options := connector.SignOptions{Version: *version, IssuedAt: time.Now().UTC().Format(time.RFC3339), Apps: map[string]connector.App{}}
	for name, address := range apps {
		app := connector.App{Via: connector.ViaUpstream, URL: address}
		if name == connector.PHP {
			app = connector.App{Via: connector.ViaForward, URL: address, Prefix: "_cognate-bridge"}
			if prefix, ok := prefixes[name]; ok {
				app.Prefix = strings.Trim(prefix, "/")
			}
		} else {
			app.Health = health[name]
			app.Audience = audiences[name]
			if app.Audience == "" {
				app.Audience = defaultAudiences[name]
			}
		}
		options.Apps[name] = app
	}
	compiled, err := os.ReadFile(*in)
	if err != nil {
		fmt.Fprintln(stderr, "error:", err)

		return 1
	}
	signed, err := connector.Sign(compiled, options, keys[0])
	if err != nil {
		fmt.Fprintln(stderr, "error:", err)

		return 1
	}
	table, err := connector.ParseTable(signed, keys)
	if err == nil {
		_, err = connector.NewMatcher(table, connector.MatcherOptions{AppKey: appKey})
	}
	if err != nil {
		fmt.Fprintln(stderr, "error:", err)

		return 1
	}
	if err := os.WriteFile(*out, signed, 0o644); err != nil {
		fmt.Fprintln(stderr, "error:", err)

		return 1
	}
	fmt.Fprintf(stdout, "%s: version %d, %s, %d routes\n", *out, table.Version, table.Digest, len(table.Routes))

	return 0
}

func check(args []string, stdout, stderr io.Writer) int {
	flags := flag.NewFlagSet("table check", flag.ContinueOnError)
	flags.SetOutput(stderr)
	path := flags.String("table", "", "the signed table")
	if err := flags.Parse(args); err != nil || *path == "" {
		fmt.Fprintln(stderr, "table check needs --table")

		return 2
	}
	var previous []string
	for _, key := range strings.Split(os.Getenv("APP_PREVIOUS_KEYS"), ",") {
		if key = strings.TrimSpace(key); key != "" {
			previous = append(previous, key)
		}
	}
	keys, err := connector.TableKeys(os.Getenv("APP_KEY"), previous)
	if err != nil {
		fmt.Fprintln(stderr, "error:", err)

		return 2
	}
	table, err := connector.LoadTable(*path, keys)
	if err == nil {
		_, err = connector.NewMatcher(table, connector.MatcherOptions{AppKey: os.Getenv("APP_KEY")})
	}
	if err != nil {
		fmt.Fprintln(stderr, "error:", err)

		return 1
	}
	owned := map[string]int{}
	for _, r := range table.Routes {
		owned[r.Owner]++
	}
	fmt.Fprintf(stdout, "%s: valid, version %d, %s, routes by owner %v\n", *path, table.Version, table.Digest, owned)

	return 0
}
