package compat

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"regexp"

	"golang.org/x/crypto/bcrypt"

	laravel "go.laravel.com"
	"go.laravel.com/crypt"
	"go.laravel.com/hash"
)

// GenerateOptions are the inputs of [Generate].
type GenerateOptions struct {
	// Keys are the test-only keys (Cognate's compat/keys.json).
	Keys Keys
	// Logger receives the kit app's warnings; nil discards them.
	Logger *slog.Logger
}

// Generate writes the Laravel Go fixtures into out (normally compat/fixtures/go), in the layout
// of Cognate's compat/fixtures/rust: encryption.json, cookies.json, hashing.json, sessions.json
// and the session files under sessions/. Every value comes from Laravel Go's own API: crypt.New
// and the application-level crypt functions, hash.Make, and requests through the web middleware
// group of the kit's app (EncryptCookies, StartSession with the file driver, auth.Session), whose
// Set-Cookie headers and session files are recorded as they are.
func Generate(out string, opts GenerateOptions) error {
	if opts.Logger == nil {
		opts.Logger = slog.New(slog.DiscardHandler)
	}
	g := generator{out: out, keys: opts.Keys, logger: opts.Logger}

	encryption, err := g.encryption()
	if err != nil {
		return err
	}
	cookies, err := g.cookies()
	if err != nil {
		return err
	}
	hashing, err := g.hashing()
	if err != nil {
		return err
	}
	sessions, err := g.sessions()
	if err != nil {
		return err
	}

	for name, fixture := range map[string]any{
		"encryption.json": encryption,
		"cookies.json":    cookies,
		"hashing.json":    hashing,
		"sessions.json":   sessions,
	} {
		if err := WriteJSON(filepath.Join(out, name), fixture); err != nil {
			return err
		}
	}

	return nil
}

type generator struct {
	out    string
	keys   Keys
	logger *slog.Logger
}

// app builds the kit's app in a fresh base directory, which the caller removes.
func (g generator) app(c AppConfig) (*laravel.App, string, error) {
	base, err := os.MkdirTemp("", "cognate-go-compat-")
	if err != nil {
		return nil, "", err
	}
	c.BasePath = base
	c.Logger = g.logger
	app, err := NewApp(c)
	if err != nil {
		os.RemoveAll(base)

		return nil, "", err
	}

	return app, base, nil
}

func closeApp(app *laravel.App, base string) {
	app.Close()
	os.RemoveAll(base)
}

// appConfig is an app with the AES-256-CBC keys: the current key and the previous one.
func (g generator) appConfig() AppConfig {
	pair := g.keys.ForCipher("aes-256-cbc")

	return AppConfig{Cipher: "aes-256-cbc", Key: pair.Current, PreviousKeys: []string{pair.Previous}}
}

func (g generator) encryption() (Encryption, error) {
	fixture := Encryption{Producer: GoProducer(), Strings: []EncryptedString{}, Values: []EncryptedValue{}}
	for _, name := range Ciphers {
		cipher, err := crypt.ParseCipher(name)
		if err != nil {
			return fixture, err
		}
		pair := g.keys.ForCipher(name)
		current, err := crypt.New(pair.Current, cipher)
		if err != nil {
			return fixture, err
		}
		for _, p := range Plaintexts {
			fixture.Strings = append(fixture.Strings, EncryptedString{
				Name: name + "/" + p.Name, Cipher: name, Key: "current", Plaintext: p.Text, Payload: current.EncryptString(p.Text),
			})
		}

		// A payload from before a key rotation: encrypted with what is now the previous key.
		previous, err := crypt.New(pair.Previous, cipher)
		if err != nil {
			return fixture, err
		}
		fixture.Strings = append(fixture.Strings, EncryptedString{
			Name: name + "/rotated", Cipher: name, Key: "previous", Plaintext: RotatedPlaintext, Payload: previous.EncryptString(RotatedPlaintext),
		})
	}

	// The application-level functions, which use the app's APP_KEY and APP_CIPHER.
	app, base, err := g.app(g.appConfig())
	if err != nil {
		return fixture, err
	}
	defer closeApp(app, base)
	ctx := app.Context(context.Background())

	const plaintext = "encrypted by crypt.EncryptString"
	payload, err := crypt.EncryptString(ctx, plaintext)
	if err != nil {
		return fixture, err
	}
	fixture.Strings = append(fixture.Strings, EncryptedString{Name: "app/EncryptString", Cipher: "aes-256-cbc", Key: "current", Plaintext: plaintext, Payload: payload})

	for _, v := range []struct {
		name  string
		value any
	}{
		{"app/Encrypt-object", Sample},
		{"app/Encrypt-string", "hello"},
	} {
		payload, err := crypt.Encrypt(ctx, v.value)
		if err != nil {
			return fixture, err
		}
		value, err := json.Marshal(v.value)
		if err != nil {
			return fixture, err
		}
		fixture.Values = append(fixture.Values, EncryptedValue{Name: v.name, Cipher: "aes-256-cbc", Format: "json", Value: value, Payload: payload})
	}

	return fixture, nil
}

func (g generator) cookies() (Cookies, error) {
	fixture := Cookies{Producer: GoProducer(), Cookies: []Cookie{}}
	pair := g.keys.ForCipher("aes-256-cbc")
	// Cookies from the current key, and from an app that still had the previous key as APP_KEY.
	for _, key := range []struct{ name, value string }{{"current", pair.Current}, {"previous", pair.Previous}} {
		app, base, err := g.app(AppConfig{Cipher: "aes-256-cbc", Key: key.value})
		if err != nil {
			return fixture, err
		}
		rec := Get(app, SetCookiesPath, "")
		closeApp(app, base)
		if rec.Code != 200 {
			return fixture, fmt.Errorf("compat: %s answered %d: %s", SetCookiesPath, rec.Code, firstBytes(rec.Body.String(), 2000))
		}
		for _, c := range CookieValues {
			header, ok := SetCookieHeader(rec.Header(), c.Name)
			if !ok {
				return fixture, fmt.Errorf("compat: %s set no %s cookie", SetCookiesPath, c.Name)
			}
			fixture.Cookies = append(fixture.Cookies, Cookie{Name: c.Name, Value: c.Value, Key: key.name, SetCookie: header})
		}
	}

	return fixture, nil
}

func (g generator) hashing() (Hashing, error) {
	fixture := Hashing{Producer: GoProducer(), Hashes: []Hash{}}
	for _, h := range []struct {
		rounds         int
		name, password string
	}{
		{12, "bcrypt-12", Password},
		{12, "bcrypt-12-unicode", UnicodePassword},
		{10, "bcrypt-10", Password},
	} {
		c := g.appConfig()
		c.Rounds = h.rounds
		app, base, err := g.app(c)
		if err != nil {
			return fixture, err
		}
		hashed, err := hash.Make(app.Context(context.Background()), h.password)
		closeApp(app, base)
		if err != nil {
			return fixture, err
		}
		fixture.Hashes = append(fixture.Hashes, Hash{Name: h.name, Algorithm: "bcrypt", Rounds: &h.rounds, Password: h.password, Hash: hashed})
	}

	// Not Laravel Go: what golang.org/x/crypto/bcrypt writes by default ($2a$), as other Go code
	// writing a shared users table might.
	plain, err := bcrypt.GenerateFromPassword([]byte(Password), 10)
	if err != nil {
		return fixture, err
	}
	rounds := 10
	fixture.Hashes = append(fixture.Hashes, Hash{Name: "x-crypto-bcrypt-2a", Algorithm: "bcrypt", Rounds: &rounds, Password: Password, Hash: string(plain)})

	return fixture, nil
}

func (g generator) sessions() (Sessions, error) {
	fixture := Sessions{Producer: GoProducer(), Sessions: []Session{}}
	for _, v := range []struct {
		variant   string
		encrypted bool
	}{
		{"json", false},
		{"json-encrypted", true},
	} {
		session, err := g.session(v.variant, v.encrypted)
		if err != nil {
			return fixture, err
		}
		fixture.Sessions = append(fixture.Sessions, session)
	}

	return fixture, nil
}

// session sends one request to [WriteSessionPath] and records the session it stored.
func (g generator) session(variant string, encrypted bool) (Session, error) {
	c := g.appConfig()
	c.EncryptSessions = encrypted
	app, base, err := g.app(c)
	if err != nil {
		return Session{}, err
	}
	defer closeApp(app, base)

	rec := Get(app, WriteSessionPath, "")
	var view SessionView
	if err := DecodeResponse(rec, &view); err != nil {
		return Session{}, err
	}
	setCookie, ok := SetCookieHeader(rec.Header(), SessionCookie)
	if !ok {
		return Session{}, fmt.Errorf("compat: %s set no session cookie", WriteSessionPath)
	}

	stored, err := os.ReadFile(filepath.Join(SessionsDir(base), view.ID))
	if err != nil {
		return Session{}, fmt.Errorf("compat: the file store holds no session %s: %w", view.ID, err)
	}
	payload := string(stored)
	if encrypted {
		encrypter, err := crypt.New(c.Key, crypt.AES256CBC, c.PreviousKeys...)
		if err != nil {
			return Session{}, err
		}
		if payload, err = encrypter.DecryptString(payload); err != nil {
			return Session{}, fmt.Errorf("compat: the encrypted session doesn't decrypt: %w", err)
		}
	}
	if !json.Valid([]byte(payload)) {
		return Session{}, errors.New("compat: the stored session isn't JSON")
	}

	directory := "sessions/" + variant
	if err := replaceSessionFiles(filepath.Join(g.out, filepath.FromSlash(directory)), view.ID, stored); err != nil {
		return Session{}, err
	}

	return Session{
		Variant:       variant,
		Serialization: "json",
		Encrypted:     encrypted,
		Directory:     directory,
		ID:            view.ID,
		SetCookie:     setCookie,
		Attributes:    json.RawMessage(payload),
		UserID:        view.UserID,
		UserKey:       GoUserKey,
	}, nil
}

var sessionFile = regexp.MustCompile(`^[A-Za-z0-9]{40}$`)

// replaceSessionFiles puts a session file in a fixture directory, removing the session files
// (40 letters and digits, nothing else) an earlier run left there.
func replaceSessionFiles(directory, id string, payload []byte) error {
	if err := os.MkdirAll(directory, 0o755); err != nil {
		return err
	}
	entries, err := os.ReadDir(directory)
	if err != nil {
		return err
	}
	for _, entry := range entries {
		if entry.Type().IsRegular() && sessionFile.MatchString(entry.Name()) {
			if err := os.Remove(filepath.Join(directory, entry.Name())); err != nil {
				return err
			}
		}
	}

	return os.WriteFile(filepath.Join(directory, id), payload, 0o644)
}
