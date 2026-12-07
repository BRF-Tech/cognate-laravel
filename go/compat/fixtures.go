// Package compat is the Go side of the Go target's compatibility kit: can a Laravel PHP app and a
// Laravel Go app (go.laravel.com v0.2.0) run side by side on the same APP_KEY, the same cookies
// and the same stores? Each framework produces values with its own code and the other one
// consumes them; every result is pinned by a test, compatible or not.
//
// The Laravel PHP side is Cognate's kit (compat/ of this repository), used as it is; COGNATE_FIXTURES_DIR
// can name another checkout:
//
//   - Laravel PHP produces, Laravel Go consumes: the tests of this package open Cognate's
//     committed compat/fixtures/php with Laravel Go's own API (crypt, the EncryptCookies
//     middleware, hash, and StartSession with the file store, in a small Laravel Go app).
//   - Laravel Go produces, Laravel PHP consumes: [Generate] (go run ./compat/cmd/generate DIR)
//     writes compat/fixtures/go in the layout of Cognate's compat/fixtures/rust, and
//     compat/php/verify-go.php checks them with Laravel PHP through Cognate's harness.
//
// The keys are Cognate's compat/keys.json: test-only keys, public, never real ones.
package compat

import (
	"bytes"
	"crypto/sha1"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"runtime/debug"
	"strings"

	"go.laravel.com/session"
)

// CognateDirVar names the environment variable that can hold the path of another Cognate checkout
// than this repository: its compat/keys.json and compat/fixtures/php are the kit's PHP side.
const CognateDirVar = "COGNATE_FIXTURES_DIR"

// LaravelGo is the Laravel Go release the kit targets. The framework's own version constant
// can't tell releases apart (see [LaravelGoVersion]).
const LaravelGo = "0.2.0"

// Ciphers are the APP_CIPHER values Laravel PHP and Laravel Go both support.
var Ciphers = []string{"aes-256-cbc", "aes-128-cbc", "aes-256-gcm", "aes-128-gcm"}

// Plaintext is one string every cipher encrypts, by case name.
type Plaintext struct {
	Name, Text string
}

// Plaintexts are the strings each cipher encrypts: the same cases as the PHP fixtures.
var Plaintexts = []Plaintext{
	{"ascii", "Hello from Laravel"},
	{"utf8", "Türkçe: ğüşıöç İĞÜŞÖÇ, emoji 🚀"},
	{"empty", ""},
	{"json-like", `{"a":"b/c","d":[1,2]}`},
	// 1 KiB, to cross many AES blocks.
	{"long", strings.Repeat("0123456789abcdef", 64)},
}

// RotatedPlaintext is what each cipher encrypts with the previous key.
const RotatedPlaintext = "encrypted before the key rotation"

// SessionCookie is the session cookie's name on both sides (Laravel's default for an app named
// "Laravel").
const SessionCookie = "laravel_session"

// CookieValue is one cookie the kit sends through EncryptCookies.
type CookieValue struct {
	Name, Value string
}

// CookieValues are the cookies the kit encrypts, in order.
var CookieValues = []CookieValue{
	{"theme", "dark"},
	{"locale", "tr-TR ğüşıöç İĞÜŞÖÇ"},
}

// The passwords the hashing fixtures use, and the kit's user.
const (
	Password        = "correct horse battery staple"
	UnicodePassword = "Türkçe parola ğüşıöç"
	UserID          = 42
)

// GoUserKey is the session key where Laravel Go's session guard keeps the logged-in user's ID,
// as a string (session/session.go:56, auth/guard.go:407-411, auth/users.go:149-151).
const GoUserKey = session.UserIDKey

// PHPUserKey is the session key where Laravel PHP's SessionGuard for the web guard keeps the
// user ID: 'login_web_'.sha1(Illuminate\Auth\SessionGuard::class).
var PHPUserKey = func() string {
	sum := sha1.Sum([]byte(`Illuminate\Auth\SessionGuard`))

	return "login_web_" + hex.EncodeToString(sum[:])
}()

// SampleObject is the value the encrypt fixtures carry, with PHP's key order.
type SampleObject struct {
	UserID int      `json:"user_id"`
	Roles  []string `json:"roles"`
}

// Sample is the object the encrypt fixtures carry.
var Sample = SampleObject{UserID: 42, Roles: []string{"admin", "editor"}}

// Producer names the framework that wrote a fixture file.
type Producer struct {
	// Side is php, rust or go.
	Side string `json:"side"`
	// Framework is the framework package, such as illuminate/encryption or laravel-go.
	Framework string `json:"framework"`
	Version   string `json:"version"`
	// Runtime is the language runtime, such as PHP 8.4.22 or go1.27.4.
	Runtime string `json:"runtime"`
}

// Encryption is encryption.json.
type Encryption struct {
	Producer Producer `json:"producer"`
	// Strings are encrypted without serialization: PHP encryptString, Go EncryptString.
	Strings []EncryptedString `json:"strings"`
	// Values are encrypted with serialization: PHP encrypt (serialize()), Go Encrypt (JSON).
	Values []EncryptedValue `json:"values"`
}

// EncryptedString is one encryptString payload.
type EncryptedString struct {
	Name   string `json:"name"`
	Cipher string `json:"cipher"`
	// Key is current or previous: the key of the cipher's pair that encrypted the payload.
	Key       string `json:"key"`
	Plaintext string `json:"plaintext"`
	Payload   string `json:"payload"`
}

// EncryptedValue is one encrypt payload.
type EncryptedValue struct {
	Name   string `json:"name"`
	Cipher string `json:"cipher"`
	// Format is php-serialize or json: what the plaintext is.
	Format  string          `json:"format"`
	Value   json.RawMessage `json:"value"`
	Payload string          `json:"payload"`
}

// Cookies is cookies.json.
type Cookies struct {
	Producer Producer `json:"producer"`
	Cookies  []Cookie `json:"cookies"`
}

// Cookie is one cookie as a response's Set-Cookie header carried it.
type Cookie struct {
	Name  string `json:"name"`
	Value string `json:"value"`
	// Key is current, or previous for a cookie from an app whose APP_KEY was the previous key.
	Key       string `json:"key"`
	SetCookie string `json:"set_cookie"`
}

// Hashing is hashing.json.
type Hashing struct {
	Producer Producer `json:"producer"`
	Hashes   []Hash   `json:"hashes"`
}

// Hash is one password hash.
type Hash struct {
	Name      string `json:"name"`
	Algorithm string `json:"algorithm"`
	// Rounds is the bcrypt cost, or null for Argon2.
	Rounds   *int   `json:"rounds"`
	Password string `json:"password"`
	Hash     string `json:"hash"`
}

// Sessions is sessions.json.
type Sessions struct {
	Producer Producer  `json:"producer"`
	Sessions []Session `json:"sessions"`
}

// Session is one session a request stored with the file driver.
type Session struct {
	Variant       string `json:"variant"`
	Serialization string `json:"serialization"`
	Encrypted     bool   `json:"encrypted"`
	// Directory holds the session file, relative to the fixture directory.
	Directory string `json:"directory"`
	ID        string `json:"id"`
	SetCookie string `json:"set_cookie"`
	// Attributes is what the store holds: PHP's session attributes ($store->all()), or Laravel
	// Go's payload as its store keeps it (decrypted when encrypted).
	Attributes json.RawMessage `json:"attributes"`
	// UserID is the logged-in user's ID as the session holds it: 42 in PHP's, "42" in Go's.
	UserID  any    `json:"user_id"`
	UserKey string `json:"user_key"`
}

// KeyPair is a current key and the previous key it replaced, as APP_KEY and APP_PREVIOUS_KEYS
// hold them.
type KeyPair struct {
	Current  string `json:"current"`
	Previous string `json:"previous"`
}

// Keys are the test-only keys in Cognate's compat/keys.json.
type Keys struct {
	AES256 KeyPair `json:"aes-256"`
	AES128 KeyPair `json:"aes-128"`
}

// ForCipher returns the keys of a cipher: the AES-128 pair for aes-128-*, else the AES-256 pair.
func (k Keys) ForCipher(cipher string) KeyPair {
	if strings.HasPrefix(cipher, "aes-128") {
		return k.AES128
	}

	return k.AES256
}

// CognateDir returns the Cognate checkout the kit reads: the one COGNATE_FIXTURES_DIR names, otherwise
// this repository, the nearest directory above the working directory with compat/keys.json.
func CognateDir() (string, error) {
	dir := os.Getenv(CognateDirVar)
	if dir == "" {
		found, err := RepositoryDir(filepath.Join("compat", "keys.json"))
		if err != nil {
			return "", fmt.Errorf("compat: %s isn't set and %w", CognateDirVar, err)
		}
		dir = found
	}
	if _, err := os.Stat(filepath.Join(dir, "compat", "keys.json")); err != nil {
		return "", fmt.Errorf("compat: %s=%s has no compat/keys.json: %w", CognateDirVar, dir, err)
	}

	return dir, nil
}

// RepositoryDir returns the nearest directory at or above the working directory that holds
// marker (a slash-free relative path such as compat/keys.json): the repository the Go module
// lives in.
func RepositoryDir(marker string) (string, error) {
	dir, err := os.Getwd()
	if err != nil {
		return "", err
	}
	for {
		if _, err := os.Stat(filepath.Join(dir, marker)); err == nil {
			return dir, nil
		}
		parent := filepath.Dir(dir)
		if parent == dir {
			return "", fmt.Errorf("no directory above the working directory holds %s", marker)
		}
		dir = parent
	}
}

// LoadKeys reads compat/keys.json of a Cognate checkout.
func LoadKeys(cognateDir string) (Keys, error) {
	var keys Keys
	if err := ReadJSON(filepath.Join(cognateDir, "compat", "keys.json"), &keys); err != nil {
		return Keys{}, err
	}
	if keys.AES256.Current == "" || keys.AES256.Previous == "" || keys.AES128.Current == "" || keys.AES128.Previous == "" {
		return Keys{}, errors.New("compat: keys.json lacks a key")
	}

	return keys, nil
}

// PHPFixturesDir returns the directory of the fixtures Laravel PHP wrote, in a Cognate checkout.
func PHPFixturesDir(cognateDir string) string {
	return filepath.Join(cognateDir, "compat", "fixtures", "php")
}

// ReadJSON reads a JSON file into v.
func ReadJSON(path string, v any) error {
	data, err := os.ReadFile(path)
	if err != nil {
		return fmt.Errorf("compat: couldn't read %s: %w", path, err)
	}
	if err := json.Unmarshal(data, v); err != nil {
		return fmt.Errorf("compat: %s isn't a valid fixture: %w", path, err)
	}

	return nil
}

// WriteJSON writes v as indented JSON with a final newline, without escaping HTML characters,
// creating the parent directory.
func WriteJSON(path string, v any) error {
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return err
	}
	var buf bytes.Buffer
	enc := json.NewEncoder(&buf)
	enc.SetEscapeHTML(false)
	enc.SetIndent("", "  ")
	if err := enc.Encode(v); err != nil {
		return fmt.Errorf("compat: couldn't encode %s: %w", path, err)
	}

	return os.WriteFile(path, buf.Bytes(), 0o644)
}

// LaravelGoVersion returns the go.laravel.com version this binary was built with, from its
// build information, without the "v". The framework's own laravel.Version still says 0.1.0 in
// v0.2.0 (internal/version/version.go:6), so it can't be used. When the build information has
// no module list, the pinned [LaravelGo] is returned.
func LaravelGoVersion() string {
	if info, ok := debug.ReadBuildInfo(); ok {
		for _, dep := range info.Deps {
			if dep.Path == "go.laravel.com" {
				if dep.Replace != nil {
					dep = dep.Replace
				}

				return strings.TrimPrefix(dep.Version, "v")
			}
		}
	}

	return LaravelGo
}

// GoProducer is the producer of the fixtures Laravel Go writes.
func GoProducer() Producer {
	return Producer{Side: "go", Framework: "laravel-go", Version: LaravelGoVersion(), Runtime: runtime.Version()}
}
