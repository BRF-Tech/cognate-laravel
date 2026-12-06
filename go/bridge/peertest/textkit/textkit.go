// Package textkit is a small Go package only Go has: the bridge's end-to-end test serves it from
// a Go package host (bridge.Host) and calls it from the example's PHP app and Rust app. It knows
// nothing of the bridge: the manifest (../bridge-adapters.json) maps its errors.
package textkit

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"sync"
	"time"
)

// The errors Check returns, by kind; the manifest declares how each crosses.
var (
	ErrTooLong = errors.New("textkit: the text is too long")
	ErrGone    = errors.New("textkit: the badge is gone")
	ErrJammed  = errors.New("textkit: the printer is jammed")
	ErrDenied  = errors.New("textkit: not allowed")
	ErrMissing = errors.New("textkit: no such badge")
	ErrNoUser  = errors.New("textkit: no user")
)

// Shout returns text in capitals, times times.
func Shout(text string, times int64) string {
	return strings.Repeat(strings.ToUpper(text), int(max(times, 0)))
}

// Badge returns a badge for text, as a small text file; size nil is the default size. A text
// longer than 20 bytes is ErrTooLong.
func Badge(ctx context.Context, text string, size *int64) ([]byte, error) {
	if len(text) > 20 {
		return nil, ErrTooLong
	}
	width := int64(12)
	if size != nil {
		width = *size
	}

	return fmt.Appendf(nil, "[%s] %d\n", text, width), ctx.Err()
}

// Check returns the error of a kind, or nil for "ok"; an unknown kind is an error of its own
// that no one declared.
func Check(kind string) error {
	switch kind {
	case "ok":
		return nil
	case "long":
		return ErrTooLong
	case "gone":
		return ErrGone
	case "jammed":
		return ErrJammed
	case "denied":
		return ErrDenied
	case "missing":
		return ErrMissing
	case "nouser":
		return ErrNoUser
	}

	return fmt.Errorf("textkit: an internal failure at /srv/textkit/%s.go", kind)
}

// Explode panics, as a package with a bug does.
func Explode() {
	var table map[string]int
	table["boom"]++
}

// Wait waits ms milliseconds, or until ctx ends.
func Wait(ctx context.Context, ms int64) (string, error) {
	select {
	case <-time.After(time.Duration(ms) * time.Millisecond):
		return fmt.Sprintf("waited %d ms", ms), nil
	case <-ctx.Done():
		return "", ctx.Err()
	}
}

// Greet greets a user of a tenant.
func Greet(userID, name, tenant string) string {
	return fmt.Sprintf("hello %s (%s) of %s", name, userID, tenant)
}

var (
	mu      sync.Mutex
	tallies = map[string]int64{}
)

// Tally adds one to the tally of key and returns it.
func Tally(key string) int64 {
	mu.Lock()
	defer mu.Unlock()
	tallies[key]++

	return tallies[key]
}

// Record stands for a package that writes the app's database: it adds note to the tally of
// "notes" and returns it.
func Record(ctx context.Context, note string) (int64, error) {
	if note == "" {
		return 0, ErrTooLong
	}

	return Tally("notes"), ctx.Err()
}
