// Command generate writes the Laravel Go fixtures of the Go target's compatibility kit.
//
//	go run ./compat/cmd/generate <dir>       (COGNATE_FIXTURES_DIR=<another checkout> optional)
//
// <dir> is normally the repository's compat/fixtures/go. The keys are the checkout's
// compat/keys.json (test-only keys); compat/php/verify-go.php checks the fixtures with Laravel PHP.
package main

import (
	"fmt"
	"log/slog"
	"os"

	"github.com/brf-tech/cognate-laravel/go/compat"
)

func main() {
	if len(os.Args) != 2 {
		fmt.Fprintln(os.Stderr, "usage: generate <dir>   (COGNATE_FIXTURES_DIR=<another checkout> optional)")
		os.Exit(2)
	}
	out := os.Args[1]

	cognate, err := compat.CognateDir()
	if err != nil {
		fail(err)
	}
	keys, err := compat.LoadKeys(cognate)
	if err != nil {
		fail(err)
	}

	logger := slog.New(slog.NewTextHandler(os.Stderr, &slog.HandlerOptions{Level: slog.LevelWarn}))
	if err := compat.Generate(out, compat.GenerateOptions{Keys: keys, Logger: logger}); err != nil {
		fail(err)
	}

	producer := compat.GoProducer()
	fmt.Printf("wrote the %s %s (%s) fixtures to %s\n", producer.Framework, producer.Version, producer.Runtime, out)
}

func fail(err error) {
	fmt.Fprintln(os.Stderr, err)
	os.Exit(1)
}
