package connector

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"os"
	"strconv"
	"strings"
	"unicode/utf8"

	"github.com/brf-tech/cognate-laravel/go/bridge"
)

// Format is the routing table's format (Cognate docs/connector.md, "The signed routing table").
const Format = "cognate.routes/1"

// The connector's signing contexts: each is the context of a key derived from APP_KEY and the
// first line of what that key signs.
const (
	// ContextTable signs the routing table.
	ContextTable = "cognate-connector/v1/table"
	// ContextDirective signs an app's directive to the connector.
	ContextDirective = "cognate-connector/v1/directive"
)

// The connector's headers. Every client copy is stripped before a request reaches an app.
const (
	HeaderDirective          = "X-Cognate-Directive"
	HeaderDirectiveSignature = "X-Cognate-Directive-Signature"
	HeaderNonce              = "X-Cognate-Nonce"
	HeaderReplayable         = "X-Cognate-Replayable"
	// HeaderRoute names the route the connector chose for a request it sends a generated app
	// ([RouteHeader]); the app answers a signed route_mismatch when its own match differs.
	HeaderRoute           = "X-Cognate-Route"
	HeaderServedBy        = "X-Cognate-Served-By"
	headerPrefixLowercase = "x-cognate-"
)

// PHP is the owner of everything no generated app owns: the universal fallback.
const PHP = "php"

// The ways the connector reaches an app.
const (
	// ViaForward is the bridge's signed forward (/{prefix}/forward{target}), the PHP app's.
	ViaForward = "forward"
	// ViaUpstream is a plain HTTP upstream that trusts the connector as its proxy.
	ViaUpstream = "upstream"
)

// App is how the connector reaches an owner: Via, at URL (unix:///path.sock or
// http://host:port). A forward goes under the bridge's Prefix; an upstream is probed at its
// Health path (a TCP connect without one) and signs its directives with the key of its bridge
// Audience (laravel-rust).
type App struct {
	Via      string `json:"via"`
	URL      string `json:"url"`
	Prefix   string `json:"prefix,omitempty"`
	Health   string `json:"health,omitempty"`
	Audience string `json:"audience,omitempty"`
}

// Prefix is a package prefix whose paths go to their owner before any route is tried.
type Prefix struct {
	Prefix string `json:"prefix"`
	Owner  string `json:"owner"`
}

// Route is one route of the PHP app.
type Route struct {
	ID        string   `json:"id"`
	Order     int      `json:"order"`
	Methods   []string `json:"methods"`
	Domain    *string  `json:"domain"`
	URI       string   `json:"uri"`
	Scheme    *string  `json:"scheme"`
	Regex     string   `json:"regex"`
	HostRegex *string  `json:"host_regex"`
	Approx    bool     `json:"approx"`
	Session   bool     `json:"session"`
	// Input: the owner looks at the input first and leaves the requests to PHP whose input only
	// PHP can judge.
	Input     bool     `json:"input,omitempty"`
	Owner     string   `json:"owner"`
	Why       []string `json:"why,omitempty"`
}

// Generator names the generator that compiled the table.
type Generator struct {
	Name    string `json:"name"`
	Version string `json:"version"`
}

// Table is a signed routing table.
type Table struct {
	Format       string         `json:"format"`
	Version      int64          `json:"version"`
	IssuedAt     string         `json:"issued_at"`
	Generator    Generator      `json:"generator"`
	Target       string         `json:"target"`
	Apps         map[string]App `json:"apps"`
	Prefixes     []Prefix       `json:"prefixes"`
	Routes       []Route        `json:"routes"`
	Unmatched    string         `json:"unmatched"`
	ForwardGuard *ForwardGuard  `json:"forward_guard,omitempty"`
	Digest       string         `json:"digest"`
	Signature    string         `json:"signature"`
}

// Ref is what a forward names of its table.
func (t *Table) Ref() bridge.TableRef {
	return bridge.TableRef{Version: t.Version, Digest: t.Digest}
}

// TableError is a table that can't be used: unreadable, not this format, badly signed, or
// naming an owner without an app.
type TableError struct {
	Reason string
}

func (e *TableError) Error() string {
	return "the routing table: " + e.Reason
}

// TableKeys derives the table's signing keys: the current APP_KEY's first, then every previous
// key's.
func TableKeys(appKey string, previous []string) ([]bridge.SigningKey, error) {
	return derivedKeys(ContextTable, appKey, previous)
}

func derivedKeys(context, appKey string, previous []string) ([]bridge.SigningKey, error) {
	var keys []bridge.SigningKey
	for i, value := range append([]string{appKey}, previous...) {
		if i > 0 && strings.TrimSpace(value) == "" {
			continue
		}
		key, err := bridge.DeriveKeyFor(value, context)
		if err != nil {
			return nil, err
		}
		keys = append(keys, key)
	}

	return keys, nil
}

// LoadTable reads a signed table and checks it: valid UTF-8 JSON of this format, its digest
// over its canonical JSON, its signature under one of keys, an app for every owner, and routes in
// order with regexes that compile.
func LoadTable(path string, keys []bridge.SigningKey) (*Table, error) {
	raw, err := os.ReadFile(path)
	if err != nil {
		return nil, &TableError{Reason: err.Error()}
	}

	return ParseTable(raw, keys)
}

// ParseTable is [LoadTable] on a table's bytes.
func ParseTable(raw []byte, keys []bridge.SigningKey) (*Table, error) {
	document, err := decodeDocument(raw)
	if err != nil {
		return nil, err
	}
	digest, err := Digest(document)
	if err != nil {
		return nil, err
	}
	var table Table
	decoder := json.NewDecoder(bytes.NewReader(raw))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&table); err != nil {
		return nil, &TableError{Reason: "it isn't a " + Format + " table: " + err.Error()}
	}
	if table.Format != Format {
		return nil, &TableError{Reason: fmt.Sprintf("its format is %q, not %s", table.Format, Format)}
	}
	if table.Digest != digest {
		return nil, &TableError{Reason: "its digest doesn't match its content"}
	}
	signed := false
	for _, key := range keys {
		if key.Verify(TablePayload(digest), table.Signature) {
			signed = true
		}
	}
	if !signed {
		return nil, &TableError{Reason: "its signature isn't valid under APP_KEY (or APP_PREVIOUS_KEYS)"}
	}
	if err := table.check(); err != nil {
		return nil, err
	}

	return &table, nil
}

// check refuses a table the connector can't route by exactly.
func (t *Table) check() error {
	if t.Unmatched != PHP {
		return &TableError{Reason: fmt.Sprintf("unmatched requests go to %q; only php can be the fallback", t.Unmatched)}
	}
	php, ok := t.Apps[PHP]
	if !ok || php.Via != ViaForward {
		return &TableError{Reason: "it has no php app reached by the bridge's forward"}
	}
	for name, app := range t.Apps {
		if app.Via != ViaForward && app.Via != ViaUpstream {
			return &TableError{Reason: fmt.Sprintf("the app %q is reached via %q", name, app.Via)}
		}
		if name != PHP && app.Via == ViaForward {
			return &TableError{Reason: fmt.Sprintf("the app %q: only php is reached by the forward in this version", name)}
		}
		if app.Via == ViaUpstream {
			if _, err := bridge.PeerContext(app.Audience); err != nil {
				return &TableError{Reason: fmt.Sprintf("the upstream %q needs its bridge audience (laravel-rust): %v", name, err)}
			}
		}
	}
	for _, p := range t.Prefixes {
		if _, ok := t.Apps[p.Owner]; !ok || p.Owner != PHP {
			return &TableError{Reason: fmt.Sprintf("the prefix %q is owned by %q; prefixes are php's", p.Prefix, p.Owner)}
		}
	}
	for i, r := range t.Routes {
		if _, ok := t.Apps[r.Owner]; !ok {
			return &TableError{Reason: fmt.Sprintf("the route %q is owned by %q, which has no app", r.ID, r.Owner)}
		}
		if r.Approx && r.Owner != PHP {
			return &TableError{Reason: fmt.Sprintf("the approximate route %q is owned by %q", r.ID, r.Owner)}
		}
		if i > 0 && r.Order <= t.Routes[i-1].Order {
			return &TableError{Reason: fmt.Sprintf("the routes aren't in router order at %q", r.ID)}
		}
		if r.Scheme != nil && *r.Scheme != "http" && *r.Scheme != "https" {
			return &TableError{Reason: fmt.Sprintf("the route %q has the scheme %q", r.ID, *r.Scheme)}
		}
		if len(r.Methods) == 0 {
			return &TableError{Reason: fmt.Sprintf("the route %q has no methods", r.ID)}
		}
	}

	return nil
}

// TablePayload is what the table's signature signs: the context and the digest, one per line.
func TablePayload(digest string) string {
	return ContextTable + "\n" + digest
}

// Digest is a table's digest: "sha256:" and the SHA-256 of the canonical JSON of the document
// without its "digest" and "signature" keys.
func Digest(document map[string]any) (string, error) {
	rest := maps.Clone(document)
	delete(rest, "digest")
	delete(rest, "signature")
	canonical, err := Canonical(rest)
	if err != nil {
		return "", err
	}
	sum := sha256.Sum256(canonical)

	return "sha256:" + hex.EncodeToString(sum[:]), nil
}

// decodeDocument decodes a table's JSON object, keeping numbers as their text. The bytes must be
// valid UTF-8: PHP refuses anything else, and Go's decoder would replace it silently.
func decodeDocument(raw []byte) (map[string]any, error) {
	if !utf8.Valid(raw) {
		return nil, &TableError{Reason: "it isn't valid UTF-8"}
	}
	value, err := bridge.DecodeJSON(raw)
	if err != nil {
		return nil, &TableError{Reason: "it isn't JSON: " + err.Error()}
	}
	document, ok := value.(map[string]any)
	if !ok {
		return nil, &TableError{Reason: "it isn't a JSON object"}
	}

	return document, nil
}

// Canonical is the bridge's canonical JSON of a value ([bridge.CanonicalJSON]) whose numbers are
// all integers: PHP writes any other number its own way, so a table holds none.
func Canonical(value any) ([]byte, error) {
	if err := integersOnly(value); err != nil {
		return nil, err
	}

	return bridge.CanonicalJSON(value), nil
}

func integersOnly(value any) error {
	switch value := value.(type) {
	case map[string]any:
		for _, item := range value {
			if err := integersOnly(item); err != nil {
				return err
			}
		}
	case []any:
		for _, item := range value {
			if err := integersOnly(item); err != nil {
				return err
			}
		}
	case json.Number:
		n, err := strconv.ParseInt(value.String(), 10, 64)
		if err != nil || strconv.FormatInt(n, 10) != value.String() {
			return &TableError{Reason: "the number " + value.String() + " isn't a plain integer"}
		}
	case string, bool, nil:
	default:
		return &TableError{Reason: fmt.Sprintf("a %T can't be written as canonical JSON", value)}
	}

	return nil
}

// SignOptions complete a compiled table at deploy time.
type SignOptions struct {
	// Version is the table's version; deploys use increasing numbers.
	Version int64
	// IssuedAt is when it is signed, RFC 3339.
	IssuedAt string
	// Apps are the owners' addresses.
	Apps map[string]App
}

// Sign completes a compiled table (what `cargo cognate connector-table` writes) with the
// version, the time and the apps, and signs it with key (the APP_KEY's table key). It returns
// the signed table's JSON.
func Sign(compiled []byte, options SignOptions, key bridge.SigningKey) ([]byte, error) {
	document, err := decodeDocument(compiled)
	if err != nil {
		return nil, err
	}
	if document["format"] != Format {
		return nil, &TableError{Reason: fmt.Sprintf("the compiled table's format is %v, not %s", document["format"], Format)}
	}
	if options.Version <= 0 {
		return nil, &TableError{Reason: "the version must be a positive number"}
	}
	apps := map[string]any{}
	for name, app := range options.Apps {
		entry := map[string]any{"via": app.Via, "url": app.URL}
		if app.Prefix != "" {
			entry["prefix"] = app.Prefix
		}
		if app.Health != "" {
			entry["health"] = app.Health
		}
		if app.Audience != "" {
			entry["audience"] = app.Audience
		}
		apps[name] = entry
	}
	document["version"] = json.Number(strconv.FormatInt(options.Version, 10))
	document["issued_at"] = options.IssuedAt
	document["apps"] = apps
	digest, err := Digest(document)
	if err != nil {
		return nil, err
	}
	document["digest"] = digest
	document["signature"] = key.Sign(TablePayload(digest))

	var out bytes.Buffer
	encoder := json.NewEncoder(&out)
	encoder.SetEscapeHTML(false)
	encoder.SetIndent("", "  ")
	if err := encoder.Encode(document); err != nil {
		return nil, err
	}
	if _, err := ParseTable(out.Bytes(), []bridge.SigningKey{key}); err != nil {
		return nil, errors.Join(errors.New("the signed table doesn't check"), err)
	}

	return out.Bytes(), nil
}
