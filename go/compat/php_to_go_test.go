package compat

// Laravel PHP produces, Laravel Go consumes: Cognate's compat/fixtures/php (Laravel PHP 13 on
// PHP 8.4, written by Cognate's harness) opened with Laravel Go's own API. Every result is
// pinned, compatible or not.

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"slices"
	"strings"
	"testing"

	"go.laravel.com/cookie"
	"go.laravel.com/crypt"
	"go.laravel.com/hash"
)

// Compatible: encryptString payloads of all four ciphers open with crypt.New and with the
// application's own crypt.DecryptString (APP_KEY, APP_PREVIOUS_KEYS and APP_CIPHER read from the
// environment), including those of the previous key.
func TestPHPEncryptStringOpensInGo(t *testing.T) {
	dir, keys := phpFixtures(t)
	fixture := readFixture[Encryption](t, dir, "encryption.json")
	requireProducer(t, fixture.Producer, "php")
	if want := len(Ciphers) * (len(Plaintexts) + 1); len(fixture.Strings) != want {
		t.Fatalf("encryption.json has %d strings, want %d", len(fixture.Strings), want)
	}

	contexts := map[string]context.Context{}
	for _, cipher := range Ciphers {
		app, _ := newTestApp(t, appConfig(keys, cipher))
		contexts[cipher] = appContext(app)
	}

	for _, c := range fixture.Strings {
		t.Run(c.Name, func(t *testing.T) {
			got, err := encrypter(t, keys, c.Cipher).DecryptString(c.Payload)
			if err != nil || got != c.Plaintext {
				t.Errorf("crypt.New(...).DecryptString = %q, %v; want %q", got, err, c.Plaintext)
			}
			got, err = crypt.DecryptString(contexts[c.Cipher], c.Payload)
			if err != nil || got != c.Plaintext {
				t.Errorf("crypt.DecryptString(app) = %q, %v; want %q", got, err, c.Plaintext)
			}

			if c.Key == "previous" {
				// Without APP_PREVIOUS_KEYS, a payload of the previous key doesn't open.
				pair := keys.ForCipher(c.Cipher)
				current, err := crypt.New(pair.Current, mustCipher(t, c.Cipher))
				if err != nil {
					t.Fatal(err)
				}
				if _, err := current.DecryptString(c.Payload); !errors.Is(err, crypt.ErrInvalidMAC) && !errors.Is(err, crypt.ErrDecrypt) {
					t.Errorf("the current key alone opened a payload of the previous key (err %v)", err)
				}
			}
		})
	}
}

// PHP's serialize() output of the encrypt() fixtures, as DecryptString returns it.
var phpSerialized = map[string]string{
	"encrypt-array":  `a:2:{s:7:"user_id";i:42;s:5:"roles";a:2:{i:0;s:5:"admin";i:1;s:6:"editor";}}`,
	"encrypt-string": `s:5:"hello";`,
}

// Known incompatibility: PHP's encrypt() encrypts serialize() output, which Decrypt[T] can't
// decode (crypt/crypt.go:251-262: JSON only); DecryptString returns the serialize() text.
// Compatible: the workaround, encryptString(json_encode()), opens with Decrypt[T] and with
// DecryptString plus a JSON decode.
func TestPHPEncryptValuesInGo(t *testing.T) {
	dir, keys := phpFixtures(t)
	fixture := readFixture[Encryption](t, dir, "encryption.json")
	requireProducer(t, fixture.Producer, "php")
	enc := encrypter(t, keys, "aes-256-cbc")
	app, _ := newTestApp(t, appConfig(keys, "aes-256-cbc"))
	ctx := appContext(app)

	formats := map[string]int{}
	for _, v := range fixture.Values {
		formats[v.Format]++
		t.Run(v.Name, func(t *testing.T) {
			switch v.Format {
			case "php-serialize":
				if got, err := enc.Decrypt[any](v.Payload); !errors.Is(err, crypt.ErrDecrypt) {
					t.Errorf("Decrypt[any] = %v, %v; want crypt.ErrDecrypt (PHP serialize() isn't JSON)", got, err)
				}
				if _, err := crypt.Decrypt[SampleObject](ctx, v.Payload); !errors.Is(err, crypt.ErrDecrypt) {
					t.Errorf("crypt.Decrypt[SampleObject](app) err = %v; want crypt.ErrDecrypt", err)
				}
				got, err := enc.DecryptString(v.Payload)
				if want, ok := phpSerialized[v.Name]; err != nil || !ok || got != want {
					t.Errorf("DecryptString = %q, %v; want PHP's serialize() output %q", got, err, want)
				}
			case "json":
				var want SampleObject
				if err := json.Unmarshal(v.Value, &want); err != nil {
					t.Fatal(err)
				}
				got, err := enc.Decrypt[SampleObject](v.Payload)
				if err != nil || !reflect.DeepEqual(got, want) {
					t.Errorf("Decrypt[SampleObject] = %+v, %v; want %+v", got, err, want)
				}
				got, err = crypt.Decrypt[SampleObject](ctx, v.Payload)
				if err != nil || !reflect.DeepEqual(got, want) {
					t.Errorf("crypt.Decrypt[SampleObject](app) = %+v, %v; want %+v", got, err, want)
				}
				text, err := enc.DecryptString(v.Payload)
				var decoded SampleObject
				if err != nil || json.Unmarshal([]byte(text), &decoded) != nil || !reflect.DeepEqual(decoded, want) {
					t.Errorf("DecryptString + JSON = %q, %v; want %+v", text, err, want)
				}
			default:
				t.Fatalf("unknown format %q", v.Format)
			}
		})
	}
	if formats["php-serialize"] != 2 || formats["json"] != 1 {
		t.Errorf("encryption.json values by format: %v, want 2 php-serialize and 1 json", formats)
	}
}

// Compatible: cookies from Laravel PHP's EncryptCookies, sent exactly as their Set-Cookie header
// carried them, are decrypted by Laravel Go's EncryptCookies (the web group's first middleware),
// including cookies of the previous key. A value moved to another cookie name is dropped, and so
// is a cookie of a key the app doesn't have.
func TestPHPCookiesInGo(t *testing.T) {
	dir, keys := phpFixtures(t)
	fixture := readFixture[Cookies](t, dir, "cookies.json")
	requireProducer(t, fixture.Producer, "php")
	if len(fixture.Cookies) != 2*len(CookieValues) {
		t.Fatalf("cookies.json has %d cookies, want %d", len(fixture.Cookies), 2*len(CookieValues))
	}
	app, _ := newTestApp(t, appConfig(keys, "aes-256-cbc"))
	enc := encrypter(t, keys, "aes-256-cbc")

	for _, c := range fixture.Cookies {
		t.Run(c.Name+"/"+c.Key, func(t *testing.T) {
			name, value := CookiePair(c.SetCookie)
			if name != c.Name {
				t.Fatalf("Set-Cookie %q names %q", c.SetCookie, name)
			}
			if got, ok := cookiesSeen(t, app, name+"="+value)[name]; !ok || got != c.Value {
				t.Errorf("EncryptCookies gave the route %q (present %v), want %q", got, ok, c.Value)
			}
			if got, ok := cookie.Decrypt(enc, name, cookie.Unescape(value)); !ok || got != c.Value {
				t.Errorf("cookie.Decrypt = %q, %v; want %q", got, ok, c.Value)
			}
		})
	}

	theme := slices.IndexFunc(fixture.Cookies, func(c Cookie) bool { return c.Name == "theme" && c.Key == "current" })
	if theme < 0 {
		t.Fatal("cookies.json has no current-key theme cookie")
	}
	_, themeValue := CookiePair(fixture.Cookies[theme].SetCookie)
	t.Run("moved to another name", func(t *testing.T) {
		if got, ok := cookiesSeen(t, app, "locale="+themeValue)["locale"]; ok {
			t.Errorf("the theme value sent as locale reached the route as %q", got)
		}
	})

	t.Run("previous key without APP_PREVIOUS_KEYS", func(t *testing.T) {
		pair := keys.ForCipher("aes-256-cbc")
		currentOnly, _ := newTestApp(t, AppConfig{Cipher: "aes-256-cbc", Key: pair.Current})
		for _, c := range fixture.Cookies {
			if c.Key != "previous" {
				continue
			}
			name, value := CookiePair(c.SetCookie)
			if got, ok := cookiesSeen(t, currentOnly, name+"="+value)[name]; ok {
				t.Errorf("a cookie of the previous key reached the route as %q without APP_PREVIOUS_KEYS", got)
			}
		}
	})
}

// Compatible: hash.Check accepts Laravel PHP's $2y$ bcrypt hashes (cost 10 and 12, ASCII and
// UTF-8), and NeedsRehash at BCRYPT_ROUNDS=12 agrees with PHP's needsRehash. A hash of a password
// over 72 bytes verifies (bcrypt uses the first 72 bytes on both sides), but hash.Make refuses
// such a password (hash/hash.go:151-154). Known incompatibility: Argon2 hashes never check
// (hash/hash.go:184-205: bcrypt only).
func TestPHPHashesInGo(t *testing.T) {
	dir, keys := phpFixtures(t)
	fixture := readFixture[Hashing](t, dir, "hashing.json")
	requireProducer(t, fixture.Producer, "php")
	c := appConfig(keys, "aes-256-cbc")
	c.Rounds = 12
	app, _ := newTestApp(t, c)
	ctx := appContext(app)

	var names []string
	for _, h := range fixture.Hashes {
		names = append(names, h.Name)
		t.Run(h.Name, func(t *testing.T) {
			switch h.Algorithm {
			case "bcrypt":
				if !strings.HasPrefix(h.Hash, "$2y$") {
					t.Fatalf("a Laravel PHP bcrypt hash that isn't $2y$: %s", h.Hash[:4])
				}
				if !hash.Check(h.Password, h.Hash) {
					t.Error("hash.Check rejected the password")
				}
				if h.Rounds == nil {
					t.Fatal("a bcrypt hash without rounds")
				}
				if got, want := hash.NeedsRehash(ctx, h.Hash), *h.Rounds != 12; got != want {
					t.Errorf("hash.NeedsRehash at cost 12 = %v, want %v", got, want)
				}
				if len(h.Password) > hash.MaxBytes {
					if !hash.Check(h.Password[:hash.MaxBytes], h.Hash) {
						t.Error("the first 72 bytes alone didn't check: bcrypt should ignore the rest")
					}
					if _, err := hash.Make(ctx, h.Password); !errors.Is(err, hash.ErrTooLong) {
						t.Errorf("hash.Make of a %d-byte password: err %v, want hash.ErrTooLong", len(h.Password), err)
					}
				}
			case "argon2i", "argon2id":
				if hash.Check(h.Password, h.Hash) {
					t.Error("hash.Check accepted an Argon2 hash")
				}
				if !hash.NeedsRehash(ctx, h.Hash) {
					t.Error("hash.NeedsRehash = false for an Argon2 hash")
				}
			default:
				t.Fatalf("unknown algorithm %q", h.Algorithm)
			}
		})
	}
	want := []string{"bcrypt-12", "bcrypt-12-unicode", "bcrypt-10", "bcrypt-10-long-password", "argon2i", "argon2id"}
	if !slices.Equal(names, want) {
		t.Errorf("hashing.json cases %v, want %v", names, want)
	}
}

// goPayload is a session as Laravel Go's store keeps it (session/session.go:57-67).
type goPayload struct {
	Token       string         `json:"token"`
	Data        map[string]any `json:"data"`
	FlashNew    []string       `json:"flash_new"`
	FlashOld    []string       `json:"flash_old"`
	PreviousURL string         `json:"previous_url"`
}

// Sessions, per PHP variant (serialization php, json, and json with SESSION_ENCRYPT):
//
//   - compatible: the session cookie decrypts to the session ID;
//   - Laravel Go replaces an ID missing from its store. PHP preserves a valid
//     session ID when the corresponding file is missing.
//   - known incompatibility, destructive: StartSession with the file store, over a copy of the
//     PHP session file, gives the handler an empty session under the same ID with a fresh CSRF
//     token, and saves Laravel Go's payload over PHP's at the end of the request
//     (session/session.go:74-91, middleware/session.go:194-256);
//   - known incompatibility: the PHP user (login_web_<sha1>) isn't seen, and auth.Session finds
//     no user.
func TestPHPSessionsInGo(t *testing.T) {
	dir, keys := phpFixtures(t)
	fixture := readFixture[Sessions](t, dir, "sessions.json")
	requireProducer(t, fixture.Producer, "php")
	enc := encrypter(t, keys, "aes-256-cbc")

	var variants []string
	for _, s := range fixture.Sessions {
		variants = append(variants, s.Variant)
		t.Run(s.Variant, func(t *testing.T) {
			if s.UserKey != PHPUserKey {
				t.Errorf("PHP keeps the user under %q, want %q", s.UserKey, PHPUserKey)
			}
			var attributes map[string]any
			if err := json.Unmarshal(s.Attributes, &attributes); err != nil {
				t.Fatal(err)
			}
			phpToken, _ := attributes["_token"].(string)
			if phpToken == "" || attributes[PHPUserKey] == nil {
				t.Fatalf("the PHP session's attributes lack _token or the user: %v", attributes)
			}
			name, value := CookiePair(s.SetCookie)
			if name != SessionCookie {
				t.Fatalf("the session cookie is %q", name)
			}
			cookieHeader := name + "=" + value

			t.Run("cookie to ID", func(t *testing.T) {
				app, _ := newTestApp(t, appConfig(keys, "aes-256-cbc"))
				if got := cookiesSeen(t, app, cookieHeader)[SessionCookie]; got != s.ID {
					t.Errorf("the session cookie decrypted to %q, want %q", got, s.ID)
				}
			})

			t.Run("missing session", func(t *testing.T) {
				// Same cookie and keys, but this store has no file for the PHP session.
				c := appConfig(keys, "aes-256-cbc")
				c.EncryptSessions = s.Encrypted
				app, _ := newTestApp(t, c)
				rec := Get(app, SessionPath, cookieHeader)
				var view SessionView
				if DecodeResponse(rec, &view) != nil || view.ID == "" || view.ID == s.ID {
					t.Fatal("the server must replace a session ID absent from its store")
				}
				if view.UserID != "" || view.PHPUser || len(view.Data) != 0 || view.Token == "" || view.Token == phpToken {
					t.Fatal("a new session must start as a guest with a fresh CSRF token")
				}
				setCookie, ok := SetCookieHeader(rec.Header(), SessionCookie)
				if !ok {
					t.Fatal("the response must set the new session cookie")
				}
				name, sent := CookiePair(setCookie)
				if id, ok := cookie.Decrypt(enc, name, cookie.Unescape(sent)); !ok || id != view.ID {
					t.Fatal("the session cookie must name the new session")
				}
				var next SessionView
				if DecodeResponse(Get(app, SessionPath, name+"="+sent), &next) != nil ||
					next.ID != view.ID || next.Token != view.Token || next.UserID != "" || next.PHPUser {
					t.Error("the stored guest session must survive the next request")
				}
			})

			t.Run("file store", func(t *testing.T) {
				original, err := os.ReadFile(filepath.Join(dir, filepath.FromSlash(s.Directory), s.ID))
				if err != nil {
					t.Fatal(err)
				}
				pinPHPPayload(t, s, original, enc)

				c := appConfig(keys, "aes-256-cbc")
				c.EncryptSessions = s.Encrypted
				app, base := newTestApp(t, c)
				// A copy, with a fresh modification time: the store expires sessions by it, and
				// Laravel Go overwrites the file.
				sessions := SessionsDir(base)
				if err := os.MkdirAll(sessions, 0o700); err != nil {
					t.Fatal(err)
				}
				stored := filepath.Join(sessions, s.ID)
				if err := os.WriteFile(stored, original, 0o600); err != nil {
					t.Fatal(err)
				}

				rec := Get(app, SessionPath, cookieHeader)
				var view SessionView
				if err := DecodeResponse(rec, &view); err != nil {
					t.Fatal(err)
				}

				// What the handler sees: PHP's ID, nothing else of PHP's session.
				if view.ID != s.ID {
					t.Errorf("the session ID is %q, want PHP's %q", view.ID, s.ID)
				}
				if len(view.Data) != 0 {
					t.Errorf("the handler saw session data %v, want an empty session", view.Data)
				}
				if view.Token == phpToken || len(view.Token) != 40 {
					t.Errorf("the CSRF token is %q, want a fresh 40-character token, not PHP's", view.Token)
				}
				if view.PHPUser || view.UserID != "" {
					t.Errorf("the handler saw a user: PHP key present %v, auth.ID %q", view.PHPUser, view.UserID)
				}

				// The response's session cookie names the same session.
				setCookie, ok := SetCookieHeader(rec.Header(), SessionCookie)
				if !ok {
					t.Fatal("the response sets no session cookie")
				}
				_, sent := CookiePair(setCookie)
				if id, ok := cookie.Decrypt(enc, SessionCookie, cookie.Unescape(sent)); !ok || id != s.ID {
					t.Errorf("the response's session cookie names %q (%v), want %q", id, ok, s.ID)
				}

				// What the store holds now: Laravel Go's payload, saved over PHP's.
				after, err := os.ReadFile(stored)
				if err != nil {
					t.Fatal(err)
				}
				if string(after) == string(original) {
					t.Fatal("the PHP session file is unchanged; expected Laravel Go's payload over it")
				}
				text := string(after)
				if s.Encrypted {
					if text, err = enc.DecryptString(text); err != nil {
						t.Fatalf("the stored payload doesn't decrypt: %v", err)
					}
				}
				var payload goPayload
				if err := json.Unmarshal([]byte(text), &payload); err != nil {
					t.Fatalf("the store holds %q, not Laravel Go's payload: %v", text, err)
				}
				if payload.Token != view.Token || len(payload.Data) != 0 || payload.PreviousURL != "http://localhost"+SessionPath {
					t.Errorf("the store holds %+v, want Laravel Go's empty session with the handler's token", payload)
				}
				if strings.Contains(text, "theme") || strings.Contains(text, PHPUserKey) {
					t.Errorf("PHP's data survived in %q", text)
				}
			})
		})
	}
	if want := []string{"php", "json", "json-encrypted"}; !slices.Equal(variants, want) {
		t.Errorf("sessions.json variants %v, want %v", variants, want)
	}
}

// pinPHPPayload pins what a PHP session file holds, which is why Laravel Go reads none of it:
// PHP's serialize() text, a JSON object with PHP's own keys at the top level, or, encrypted,
// serialize() of that JSON (Laravel PHP's EncryptedStore calls encrypt() with serialization on).
func pinPHPPayload(t *testing.T, s Session, original []byte, enc *crypt.Encrypter) {
	t.Helper()
	switch {
	case s.Encrypted:
		plain, err := enc.DecryptString(string(original))
		if err != nil {
			t.Fatalf("the PHP EncryptedStore payload doesn't decrypt with DecryptString: %v", err)
		}
		if !strings.HasPrefix(plain, `s:`) || !strings.Contains(plain, `"_token"`) {
			t.Errorf("the decrypted PHP payload starts %q, want serialize() of the JSON payload", firstBytes(plain, 40))
		}
	case s.Serialization == "php":
		if !strings.HasPrefix(string(original), "a:") {
			t.Errorf("the PHP payload starts %q, want serialize() output", firstBytes(string(original), 40))
		}
	default:
		var top map[string]any
		if err := json.Unmarshal(original, &top); err != nil || top["_token"] == nil || top["theme"] != "dark" {
			t.Errorf("the PHP json payload %q doesn't hold _token and theme at the top level", firstBytes(string(original), 80))
		}
	}
}
