package compat

import (
	"context"
	"log/slog"
	"os"
	"path/filepath"
	"testing"

	laravel "go.laravel.com"
	"go.laravel.com/crypt"
)

// phpFixtures returns the directory of the fixtures Laravel PHP wrote (Phrust's
// compat/fixtures/php) and Phrust's test-only keys. Without PHGO_PHRUST_DIR the test is skipped;
// the kit's runner sets it and fails on any skip.
func phpFixtures(t *testing.T) (string, Keys) {
	t.Helper()
	if os.Getenv(PhrustDirVar) == "" {
		t.Skipf("%s isn't set: the PHP fixtures come from a Phrust checkout", PhrustDirVar)
	}
	phrust, err := PhrustDir()
	if err != nil {
		t.Fatal(err)
	}
	keys, err := LoadKeys(phrust)
	if err != nil {
		t.Fatal(err)
	}

	return PHPFixturesDir(phrust), keys
}

func readFixture[T any](t *testing.T, dir, name string) T {
	t.Helper()
	var fixture T
	if err := ReadJSON(filepath.Join(dir, name), &fixture); err != nil {
		t.Fatal(err)
	}

	return fixture
}

func requireProducer(t *testing.T, producer Producer, side string) {
	t.Helper()
	if producer.Side != side {
		t.Fatalf("the fixtures' producer is %+v, want side %q", producer, side)
	}
	t.Logf("fixtures from %s %s (%s)", producer.Framework, producer.Version, producer.Runtime)
}

func testLogger(t *testing.T) *slog.Logger {
	return slog.New(slog.NewTextHandler(t.Output(), &slog.HandlerOptions{Level: slog.LevelWarn}))
}

// newTestApp builds the kit's app in a fresh base directory and returns it with that directory.
func newTestApp(t *testing.T, c AppConfig) (*laravel.App, string) {
	t.Helper()
	c.BasePath = t.TempDir()
	c.Logger = testLogger(t)
	app, err := NewApp(c)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = app.Close() })

	return app, c.BasePath
}

// appConfig is an app with a cipher's keys: the current key and the previous one.
func appConfig(keys Keys, cipher string) AppConfig {
	pair := keys.ForCipher(cipher)

	return AppConfig{Cipher: cipher, Key: pair.Current, PreviousKeys: []string{pair.Previous}}
}

func mustCipher(t *testing.T, name string) crypt.Cipher {
	t.Helper()
	cipher, err := crypt.ParseCipher(name)
	if err != nil {
		t.Fatal(err)
	}

	return cipher
}

// encrypter is what an app with a cipher's current and previous keys decrypts with.
func encrypter(t *testing.T, keys Keys, cipher string) *crypt.Encrypter {
	t.Helper()
	pair := keys.ForCipher(cipher)
	enc, err := crypt.New(pair.Current, mustCipher(t, cipher), pair.Previous)
	if err != nil {
		t.Fatal(err)
	}

	return enc
}

// cookiesSeen sends a Cookie header to the app's cookies route and returns what the route sees,
// after the web group's EncryptCookies.
func cookiesSeen(t *testing.T, app *laravel.App, cookieHeader string) map[string]string {
	t.Helper()
	seen := map[string]string{}
	if err := DecodeResponse(Get(app, CookiesPath, cookieHeader), &seen); err != nil {
		t.Fatal(err)
	}

	return seen
}

func appContext(app *laravel.App) context.Context {
	return app.Context(context.Background())
}
