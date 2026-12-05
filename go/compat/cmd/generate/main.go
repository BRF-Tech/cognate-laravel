// Command generate writes the Laravel Go fixtures of Phgo's compatibility kit.
//
//	PHGO_PHRUST_DIR=<phrust checkout> go run ./compat/cmd/generate <dir>
//
// <dir> is normally the repository's compat/fixtures/go. The keys are the Phrust checkout's
// compat/keys.json (test-only keys); compat/php/verify-go.php checks the fixtures with Laravel PHP.
package main

import (
	"fmt"
	"log/slog"
	"os"

	"github.com/brf-tech/phgo/go/compat"
)

func main() {
	if len(os.Args) != 2 {
		fmt.Fprintln(os.Stderr, "usage: PHGO_PHRUST_DIR=<phrust checkout> generate <dir>")
		os.Exit(2)
	}
	out := os.Args[1]

	phrust, err := compat.PhrustDir()
	if err != nil {
		fail(err)
	}
	keys, err := compat.LoadKeys(phrust)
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
