package compat

// The Go fixtures as Laravel Go itself reads them back: Generate into a temporary directory with
// fresh keys, then open every value with Laravel Go. This pins the layout (the PHP side reads it
// with compat/php/verify-go.php) and shows each fixture is what Laravel Go writes and accepts.

import (
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"runtime"
	"slices"
	"strings"
	"testing"

	laravel "go.laravel.com"
	"go.laravel.com/cookie"
	"go.laravel.com/crypt"
	"go.laravel.com/hash"
)

func freshKeys() Keys {
	return Keys{
		AES256: KeyPair{Current: crypt.GenerateKey(crypt.AES256CBC), Previous: crypt.GenerateKey(crypt.AES256CBC)},
		AES128: KeyPair{Current: crypt.GenerateKey(crypt.AES128CBC), Previous: crypt.GenerateKey(crypt.AES128CBC)},
	}
}

// The framework's own version constant still says 0.1.0 in v0.2.0
// (internal/version/version.go:6, laravel.go:79), so the producer reads the module version.
func TestLaravelGoVersion(t *testing.T) {
	if got := LaravelGoVersion(); got != LaravelGo {
		t.Errorf("LaravelGoVersion() = %q, want %q", got, LaravelGo)
	}
	if laravel.Version != "0.1.0" {
		t.Errorf("laravel.Version = %q; it said 0.1.0 in v0.2.0: update the kit's note", laravel.Version)
	}
}

func TestGenerateRoundTrip(t *testing.T) {
	keys := freshKeys()
	out := t.TempDir()
	if err := Generate(out, GenerateOptions{Keys: keys, Logger: testLogger(t)}); err != nil {
		t.Fatal(err)
	}
	want := Producer{Side: "go", Framework: "laravel-go", Version: LaravelGo, Runtime: runtime.Version()}

	t.Run("encryption", func(t *testing.T) {
		fixture := readFixture[Encryption](t, out, "encryption.json")
		if fixture.Producer != want {
			t.Errorf("producer %+v, want %+v", fixture.Producer, want)
		}
		if n := len(Ciphers)*(len(Plaintexts)+1) + 1; len(fixture.Strings) != n {
			t.Errorf("%d strings, want %d", len(fixture.Strings), n)
		}
		for _, c := range fixture.Strings {
			got, err := encrypter(t, keys, c.Cipher).DecryptString(c.Payload)
			if err != nil || got != c.Plaintext {
				t.Errorf("%s: DecryptString = %q, %v; want %q", c.Name, got, err, c.Plaintext)
			}
		}
		enc := encrypter(t, keys, "aes-256-cbc")
		var names []string
		for _, v := range fixture.Values {
			names = append(names, v.Name)
			if v.Format != "json" {
				t.Errorf("%s: format %q, want json", v.Name, v.Format)
			}
			got, err := enc.Decrypt[any](v.Payload)
			var value any
			if err != nil || json.Unmarshal(v.Value, &value) != nil || !reflect.DeepEqual(got, value) {
				t.Errorf("%s: Decrypt[any] = %v, %v; want %s", v.Name, got, err, v.Value)
			}
		}
		if !slices.Equal(names, []string{"app/Encrypt-object", "app/Encrypt-string"}) {
			t.Errorf("values %v", names)
		}
	})

	t.Run("cookies", func(t *testing.T) {
		fixture := readFixture[Cookies](t, out, "cookies.json")
		if fixture.Producer != want {
			t.Errorf("producer %+v, want %+v", fixture.Producer, want)
		}
		if len(fixture.Cookies) != 2*len(CookieValues) {
			t.Errorf("%d cookies, want %d", len(fixture.Cookies), 2*len(CookieValues))
		}
		app, _ := newTestApp(t, appConfig(keys, "aes-256-cbc"))
		for _, c := range fixture.Cookies {
			name, value := CookiePair(c.SetCookie)
			if got := cookiesSeen(t, app, name+"="+value)[name]; name != c.Name || got != c.Value {
				t.Errorf("%s (%s key): the route saw %q, want %q", c.Name, c.Key, got, c.Value)
			}
			if !strings.Contains(c.SetCookie, "HttpOnly") || !strings.Contains(c.SetCookie, "Path=/") {
				t.Errorf("%s: Set-Cookie %q lacks Path=/ or HttpOnly", c.Name, c.SetCookie)
			}
		}
	})

	t.Run("hashing", func(t *testing.T) {
		fixture := readFixture[Hashing](t, out, "hashing.json")
		if fixture.Producer != want {
			t.Errorf("producer %+v, want %+v", fixture.Producer, want)
		}
		prefixes := map[string]string{"bcrypt-12": "$2y$12$", "bcrypt-12-unicode": "$2y$12$", "bcrypt-10": "$2y$10$", "x-crypto-bcrypt-2a": "$2a$10$"}
		if len(fixture.Hashes) != len(prefixes) {
			t.Errorf("%d hashes, want %d", len(fixture.Hashes), len(prefixes))
		}
		for _, h := range fixture.Hashes {
			if !strings.HasPrefix(h.Hash, prefixes[h.Name]) {
				t.Errorf("%s: %s..., want %s", h.Name, h.Hash[:7], prefixes[h.Name])
			}
			if !hash.Check(h.Password, h.Hash) {
				t.Errorf("%s: hash.Check rejected its own password", h.Name)
			}
		}
	})

	t.Run("sessions", func(t *testing.T) {
		fixture := readFixture[Sessions](t, out, "sessions.json")
		if fixture.Producer != want {
			t.Errorf("producer %+v, want %+v", fixture.Producer, want)
		}
		enc := encrypter(t, keys, "aes-256-cbc")
		var variants []string
		for _, s := range fixture.Sessions {
			variants = append(variants, s.Variant)
			t.Run(s.Variant, func(t *testing.T) {
				checkGoSession(t, keys, enc, out, s)
			})
		}
		if !slices.Equal(variants, []string{"json", "json-encrypted"}) {
			t.Errorf("variants %v", variants)
		}
	})
}

// checkGoSession checks one Go session fixture and reads it back through a new app.
func checkGoSession(t *testing.T, keys Keys, enc *crypt.Encrypter, out string, s Session) {
	if s.Serialization != "json" || s.UserKey != GoUserKey || s.UserID != "42" {
		t.Errorf("serialization %q, user key %q, user id %#v", s.Serialization, s.UserKey, s.UserID)
	}
	name, value := CookiePair(s.SetCookie)
	if id, ok := cookie.Decrypt(enc, name, cookie.Unescape(value)); name != SessionCookie || !ok || id != s.ID {
		t.Errorf("the session cookie %q decrypts to %q (%v), want %q", name, id, ok, s.ID)
	}

	stored, err := os.ReadFile(filepath.Join(out, filepath.FromSlash(s.Directory), s.ID))
	if err != nil {
		t.Fatal(err)
	}
	text := string(stored)
	if s.Encrypted {
		if json.Valid(stored) {
			t.Error("SESSION_ENCRYPT stored plain JSON")
		}
		if text, err = enc.DecryptString(text); err != nil {
			t.Fatal(err)
		}
	}
	var stores, records map[string]any
	if json.Unmarshal([]byte(text), &stores) != nil || json.Unmarshal(s.Attributes, &records) != nil || !reflect.DeepEqual(stores, records) {
		t.Errorf("attributes %s, but the store holds %s", s.Attributes, text)
	}
	var payload goPayload
	if err := json.Unmarshal(s.Attributes, &payload); err != nil {
		t.Fatal(err)
	}
	auth, _ := payload.Data["_auth"].(map[string]any)
	web, _ := auth["web"].(map[string]any)
	if payload.Data["theme"] != "dark" || web["id"] != "42" || web["fingerprint"] == nil || !slices.Equal(payload.FlashOld, []string{"status"}) || payload.PreviousURL != "http://localhost"+WriteSessionPath {
		t.Errorf("the stored session is %s", s.Attributes)
	}

	// Read back through StartSession and auth.Session in a new app over a copy of the file. The
	// user's fingerprint signs a password hash made once per process, so the user is found here.
	c := appConfig(keys, "aes-256-cbc")
	c.EncryptSessions = s.Encrypted
	app, base := newTestApp(t, c)
	if err := os.MkdirAll(SessionsDir(base), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(SessionsDir(base), s.ID), stored, 0o600); err != nil {
		t.Fatal(err)
	}
	var view SessionView
	if err := DecodeResponse(Get(app, SessionPath, name+"="+value), &view); err != nil {
		t.Fatal(err)
	}
	cart, _ := view.Data["cart"].(map[string]any)
	if view.ID != s.ID || view.Token != payload.Token || view.UserID != "42" || view.Data["theme"] != "dark" || view.Data["status"] != "Saved!" || !reflect.DeepEqual(cart["items"], []any{1.0, 2.0, 3.0}) {
		t.Errorf("read back: %+v", view)
	}
}
