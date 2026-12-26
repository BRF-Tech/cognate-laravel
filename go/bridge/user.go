package bridge

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"net/url"
	"strconv"
	"strings"

	"go.laravel.com/auth"
	"go.laravel.com/web"
)

// PhpUser is the PHP app's logged-in user, as POST auth/user answers it:
// {"type", "id", "attributes", "via"}. Its ID field holds the key as text, which is what
// Laravel Go's auth reads (auth.ID, rate limits); RawID keeps the key as PHP sent it (a
// number or a string), which [As] sends back in acting_as.
type PhpUser struct {
	// Type is the model's morph alias, such as "user".
	Type string
	// ID is the key as text: a string key, or an integer key's digits.
	ID string
	// RawID is the key as JSON.
	RawID json.RawMessage
	// Attributes holds cognate-bridge.auth.attributes (default name and email), minus the
	// model's $hidden.
	Attributes map[string]json.RawMessage
	// Via is how PHP found the user: "session", "remember" (the remember-me cookie, read
	// without logging the user in) or "replay" (a differential-test replay copy).
	Via string
}

// AuthIdentifier preserves the text of PHP's key, including leading zeroes.
func (u PhpUser) AuthIdentifier() string {
	return u.ID
}

// AuthPassword is empty because PHP checks the user's password.
func (PhpUser) AuthPassword() string {
	return ""
}

// AuthRememberToken is empty because PHP owns the remember cookie.
func (PhpUser) AuthRememberToken() string {
	return ""
}

type phpUserJSON struct {
	Type       string                     `json:"type"`
	ID         json.RawMessage            `json:"id"`
	Attributes map[string]json.RawMessage `json:"attributes"`
	Via        string                     `json:"via,omitempty"`
}

// UnmarshalJSON reads PHP's {"type", "id", "attributes", "via"}.
func (u *PhpUser) UnmarshalJSON(data []byte) error {
	var decoded phpUserJSON
	if err := json.Unmarshal(data, &decoded); err != nil {
		return err
	}
	raw := bytes.TrimSpace(decoded.ID)
	var id string
	switch {
	case len(raw) > 0 && raw[0] == '"':
		if err := json.Unmarshal(raw, &id); err != nil {
			return err
		}
	case len(raw) > 0 && (raw[0] == '-' || raw[0] >= '0' && raw[0] <= '9'):
		id = string(raw)
	default:
		return fmt.Errorf("the user's id is %s, not a number or a string", raw)
	}
	if decoded.Type == "" || id == "" {
		return fmt.Errorf("the user has no type or id")
	}

	*u = PhpUser{Type: decoded.Type, ID: id, RawID: raw, Attributes: decoded.Attributes, Via: decoded.Via}

	return nil
}

// MarshalJSON writes the user as PHP answers it.
func (u PhpUser) MarshalJSON() ([]byte, error) {
	attributes := u.Attributes
	if attributes == nil {
		attributes = map[string]json.RawMessage{}
	}

	return marshal(phpUserJSON{Type: u.Type, ID: u.RawID, Attributes: attributes, Via: u.Via})
}

// IntID returns the key as an integer, when it is one.
func (u *PhpUser) IntID() (int64, bool) {
	id, err := strconv.ParseInt(u.ID, 10, 64)

	return id, err == nil && len(u.RawID) > 0 && u.RawID[0] != '"'
}

// Attribute returns the attribute name decoded into T, and false when it is missing or
// doesn't fit T.
func (u *PhpUser) Attribute[T any](name string) (T, bool) {
	var value T
	raw, ok := u.Attributes[name]
	if !ok {
		return value, false
	}
	if err := json.Unmarshal(raw, &value); err != nil {
		return value, false
	}

	return value, true
}

// ReplayActAs is a differential-test replay's act-as that the app checked and passes on to
// PHP's auth/user, signed into the body: PHP answers with that user only in a replay copy, with
// that copy's token (Cognate docs/bridge.md, "The logged-in PHP user").
type ReplayActAs struct {
	// ActAs is "<guard>:<id>".
	ActAs string `json:"act_as"`
	// Token is the replay copy's token.
	Token string `json:"token"`
}

// UserOptions are how to ask PHP for its logged-in user.
type UserOptions struct {
	// Guard is the guard asked about: the client's Guard (COGNATE_BRIDGE_GUARD) when empty, and
	// PHP's first allowed guard when both are.
	Guard string
	// Replay is a replay's act-as, sent in the signed body.
	Replay *ReplayActAs
}

type authUserBody struct {
	Cookies map[string]string `json:"cookies"`
	Guard   string            `json:"guard,omitempty"`
	Replay  *ReplayActAs      `json:"replay,omitempty"`
}

// AuthUser asks PHP who the browser's cookies log in (POST auth/user) and returns nil for a
// guest. Only the PHP session cookie, cookies named like a session ID (the cookie session
// driver) and remember-me cookies (remember_<guard>_<sha1>) are sent, and without one of them
// (and without a replay) the visitor is a guest and nothing is sent. The values may be PHP's
// encrypted ones or, inside Laravel Go's web group, the ones its EncryptCookies decrypted with
// the shared APP_KEY: PHP takes both. A failure is an error, never a guest.
func (c *Client) AuthUser(ctx context.Context, cookies []*http.Cookie, options *UserOptions) (*PhpUser, error) {
	if options == nil {
		options = &UserOptions{}
	}
	session, err := c.SessionCookieName(ctx)
	if err != nil {
		return nil, err
	}
	sent := PhpCookies(cookies, session)
	if options.Replay == nil && !hasLogin(sent, session) {
		return nil, nil
	}

	guard := options.Guard
	if guard == "" {
		guard = c.cfg.Guard
	}
	body, err := marshal(authUserBody{Cookies: sent, Guard: guard, Replay: options.Replay})
	if err != nil {
		return nil, &ConfigError{Reason: err.Error()}
	}
	result, err := c.exchange(ctx, outgoing{method: http.MethodPost, endpoint: "auth/user", body: body, retry: true})
	if err != nil {
		return nil, err
	}
	var decoded struct {
		User *PhpUser `json:"user"`
	}
	if err := json.Unmarshal(result.result, &decoded); err != nil {
		return nil, &InvalidResponseError{Reason: "the user answer isn't valid: " + err.Error()}
	}

	return decoded.User, nil
}

func hasLogin(cookies map[string]string, session string) bool {
	if _, ok := cookies[session]; ok {
		return true
	}
	for name := range cookies {
		if isRecaller(name) {
			return true
		}
	}

	return false
}

// SessionCookieName returns the PHP app's session cookie name: COGNATE_BRIDGE_SESSION_COOKIE,
// or the one /health reports, read once.
func (c *Client) SessionCookieName(ctx context.Context) (string, error) {
	if c.cfg.SessionCookie != "" {
		return c.cfg.SessionCookie, nil
	}
	c.mu.Lock()
	name := c.sessionCookie
	c.mu.Unlock()
	if name != "" {
		return name, nil
	}
	health, err := c.Health(ctx)
	if err != nil {
		return "", err
	}
	if health.SessionCookie == "" {
		return "", &InvalidResponseError{Reason: "the health answer has no session_cookie"}
	}

	return health.SessionCookie, nil
}

// PhpCookies picks the cookies PHP needs to find its user from cookies: the session cookie,
// cookies named like a session ID (40 ASCII letters and digits) and remember-me cookies. The
// first of each name wins, as in PHP.
func PhpCookies(cookies []*http.Cookie, session string) map[string]string {
	picked := map[string]string{}
	for _, cookie := range cookies {
		if cookie == nil || cookie.Name != session && !isSessionID(cookie.Name) && !isRecaller(cookie.Name) {
			continue
		}
		if _, seen := picked[cookie.Name]; !seen {
			picked[cookie.Name] = cookie.Value
		}
	}

	return picked
}

// ParseCookies reads a Cookie header the way Laravel Go's kernel reads a request's cookies:
// name=value pairs, quotes removed and values percent-decoded.
func ParseCookies(header string) []*http.Cookie {
	var cookies []*http.Cookie
	for pair := range strings.SplitSeq(header, ";") {
		name, value, ok := strings.Cut(pair, "=")
		name = strings.TrimSpace(name)
		if !ok || name == "" {
			continue
		}
		value = strings.TrimSpace(value)
		if len(value) >= 2 && value[0] == '"' && value[len(value)-1] == '"' {
			value = value[1 : len(value)-1]
		}
		if decoded, err := url.PathUnescape(value); err == nil {
			value = decoded
		}
		cookies = append(cookies, &http.Cookie{Name: name, Value: value})
	}

	return cookies
}

func isSessionID(name string) bool {
	return len(name) == 40 && isAlphanumeric(name)
}

func isAlphanumeric(text string) bool {
	for i := range len(text) {
		c := text[i]
		if !('a' <= c && c <= 'z' || 'A' <= c && c <= 'Z' || '0' <= c && c <= '9') {
			return false
		}
	}

	return true
}

// isRecaller reports whether name is a Laravel remember-me cookie's:
// remember_<guard>_<sha1 of the guard class>.
func isRecaller(name string) bool {
	rest, ok := strings.CutPrefix(name, "remember_")
	if !ok {
		return false
	}
	underscore := strings.LastIndexByte(rest, '_')
	if underscore <= 0 {
		return false
	}
	hash := rest[underscore+1:]
	if len(hash) != 40 {
		return false
	}
	for i := range len(hash) {
		c := hash[i]
		if !('0' <= c && c <= '9' || 'a' <= c && c <= 'f' || 'A' <= c && c <= 'F') {
			return false
		}
	}

	return true
}

type userKey struct{}

// UserMiddleware asks PHP for the logged-in user once per request ([Client.AuthUser], with
// the request's cookies) and makes it the request's user through auth.WithUser, so
// auth.User[bridge.PhpUser](r), auth.Check, auth.Authenticate and policies see it; a guest
// is a nil user. A bridge failure fails the request with 502 Bad Gateway: it never becomes a
// guest.
//
// Laravel Go keeps one guard per request (internal/authguard), so on a route with this
// middleware the PHP user replaces any user an auth.Session middleware loaded.
type UserMiddleware struct {
	Client *Client
	// Guard is the PHP guard asked about; see [UserOptions].
	Guard string
	// Required fails a guest with auth.ErrUnauthenticated (401 for JSON, else a redirect to
	// the route named login), as auth.Authenticate does.
	Required bool
}

// Handle implements web.Middleware.
func (m UserMiddleware) Handle(r *web.Request, next web.Next) *web.Response {
	user, err := m.Client.AuthUser(r, r.Cookies(), &UserOptions{Guard: m.Guard})
	if err != nil {
		return web.Fail(&web.Error{Status: http.StatusBadGateway, Err: err})
	}
	if user == nil && m.Required {
		return web.Fail(auth.ErrUnauthenticated)
	}

	ctx := context.WithValue(auth.WithUser(r.Context(), user), userKey{}, user)

	return next(r.WithContext(ctx))
}

// UserOf returns the PHP user [UserMiddleware] found for ctx's request: nil for a guest, and
// false when the middleware didn't run.
func UserOf(ctx context.Context) (*PhpUser, bool) {
	user, ok := ctx.Value(userKey{}).(*PhpUser)

	return user, ok
}

// A SessionOp is one change to the PHP session: [Put], [Forget], [Regenerate] or [Migrate].
type SessionOp struct {
	op      string
	key     string
	value   any
	keys    []string
	destroy bool
	values  json.RawMessage
	bag     string
	refused []string
	url     string
	kept    string
	login   bool
}

// Remembered gives back what the touch kept of a remembered visitor's session (SessionTouched.Kept).
// With login the page asked who is logged in, and the browser's remember-me cookie, which PHP checks
// again, logs that user in. Only [Client.SessionClose] takes it, and only first.
func Remembered(kept string, login bool) SessionOp {
	return SessionOp{op: "remembered", kept: kept, login: login}
}

// KeepIntended keeps the page a guest asked for, for redirect()->intended() (`url.intended`).
func KeepIntended(url string) SessionOp { return SessionOp{op: "intended", url: url} }

// PullIntended takes it out of the session, once it is gone to.
func PullIntended() SessionOp { return SessionOp{op: "pull_intended"} }

// FlashValues keeps values, a JSON object, for the next request (->with()). Each key must be listed
// in cognate-bridge.session.flash.
func FlashValues(values json.RawMessage) SessionOp {
	return SessionOp{op: "flash", values: values}
}

// FlashInput keeps input, a JSON object, for old() on the next request.
func FlashInput(input json.RawMessage) SessionOp {
	return SessionOp{op: "input", values: input}
}

// FlashRefused is FlashInput for a form the validation refused, without the names the app's exception
// handler never flashes, which are left out already: PHP leaves out one that isn't among them.
func FlashRefused(input json.RawMessage, without []string) SessionOp {
	return SessionOp{op: "input", values: input, refused: without}
}

// FlashErrors keeps the messages of a bag, a JSON object of lists by field, for the next request.
func FlashErrors(bag string, messages json.RawMessage) SessionOp {
	return SessionOp{op: "errors", values: messages, bag: bag}
}

// Put stores value (null, a boolean, a number, text, or lists and maps of those) under key.
// The key must be listed in cognate-bridge.session.keys.
func Put(key string, value any) SessionOp {
	return SessionOp{op: "put", key: key, value: value}
}

// Forget removes keys, each listed in cognate-bridge.session.keys.
func Forget(keys ...string) SessionOp {
	return SessionOp{op: "forget", keys: keys}
}

// Regenerate gives the session a new ID and a new CSRF token; destroy removes the old one.
func Regenerate(destroy bool) SessionOp {
	return SessionOp{op: "regenerate", destroy: destroy}
}

// Migrate gives the session a new ID; destroy removes the old one.
func Migrate(destroy bool) SessionOp {
	return SessionOp{op: "migrate", destroy: destroy}
}

// MarshalJSON writes the op as session/write takes it.
func (o SessionOp) MarshalJSON() ([]byte, error) {
	switch o.op {
	case "put":
		return marshal(struct {
			Op    string `json:"op"`
			Key   string `json:"key"`
			Value any    `json:"value"`
		}{o.op, o.key, o.value})
	case "forget":
		keys := o.keys
		if keys == nil {
			keys = []string{}
		}

		return marshal(struct {
			Op   string   `json:"op"`
			Keys []string `json:"keys"`
		}{o.op, keys})
	case "regenerate", "migrate":
		return marshal(struct {
			Op      string `json:"op"`
			Destroy bool   `json:"destroy"`
		}{o.op, o.destroy})
	case "intended", "pull_intended":
		return marshal(struct {
			Op  string `json:"op"`
			URL string `json:"url,omitempty"`
		}{o.op, o.url})
	case "remembered":
		return marshal(struct {
			Op    string `json:"op"`
			Kept  string `json:"kept"`
			Login bool   `json:"login"`
		}{o.op, o.kept, o.login})
	case "flash", "input", "errors":
		return marshal(struct {
			Op      string          `json:"op"`
			Bag     string          `json:"bag,omitempty"`
			Values  json.RawMessage `json:"values"`
			Refused []string        `json:"refused,omitempty"`
		}{o.op, o.bag, o.values, o.refused})
	}

	return nil, fmt.Errorf("bridge: a SessionOp needs Put, Forget, Regenerate or Migrate")
}

// SessionWritten is session/write's answer: PHP's session cookie when the write changed the
// session's ID or started one.
type SessionWritten struct {
	Cookie *SessionCookie `json:"cookie"`
	// ID and Token are the session's after [Client.SessionClose].
	ID    string `json:"id"`
	Token string `json:"token"`
}

// SessionCookie is PHP's session cookie as its StartSession would set it, with the plain
// session ID: the app's EncryptCookies encrypts it on the way out, as PHP's does.
type SessionCookie struct {
	// Name is session.cookie.
	Name string `json:"name"`
	// Header is the whole Set-Cookie value.
	Header string `json:"header"`
}

// Cookie returns the cookie to add to the response (res.WithCookie in Laravel Go's web group,
// whose EncryptCookies encrypts it with the shared APP_KEY).
func (s *SessionCookie) Cookie() (*http.Cookie, error) {
	cookie, err := http.ParseSetCookie(s.Header)
	if err != nil {
		return nil, &InvalidResponseError{Reason: "the session cookie in the session write's answer isn't a valid Set-Cookie: " + err.Error()}
	}

	return cookie, nil
}

// SessionWrite changes the PHP session the browser's cookies name (POST session/write): ops
// in order, saved once, with PHP's semantics. A write is never repeated, since a timeout may
// mean PHP saved it. When the session's ID changed, the answer has PHP's session cookie.
func (c *Client) SessionWrite(ctx context.Context, cookies []*http.Cookie, ops ...SessionOp) (*SessionWritten, error) {
	return c.SessionWriteFrom(ctx, cookies, nil, ops...)
}

// SessionWriteFrom includes the browser information for the database session row.
func (c *Client) SessionWriteFrom(ctx context.Context, cookies []*http.Cookie, client *SessionVisitor, ops ...SessionOp) (*SessionWritten, error) {
	session, err := c.SessionCookieName(ctx)
	if err != nil {
		return nil, err
	}

	return c.sessionWrite(ctx, session, sessionWriteBody{Cookies: PhpCookies(cookies, session), Ops: ops, Client: client})
}

type sessionWriteBody struct {
	Cookies  map[string]string `json:"cookies"`
	Ops      []SessionOp       `json:"ops"`
	Client   *SessionVisitor   `json:"client,omitempty"`
	Close    bool              `json:"close,omitempty"`
	Previous *PreviousURL      `json:"previous,omitempty"`
	// FlashSeen is sent empty too: nothing was seen.
	FlashSeen *[]string `json:"flash_seen,omitempty"`
}

// SessionClose is the one save at the end of a request whose touch held the session
// (SessionAsk.Hold): ops in order (there may be none), then previous as storeCurrentUrl keeps it.
// seen is the touch's FlashSeen: what another request flashed in between stays for the page it was
// meant for. The answer has the session's ID and token after it.
func (c *Client) SessionClose(ctx context.Context, cookies []*http.Cookie, previous *PreviousURL, client *SessionVisitor, seen []string, ops ...SessionOp) (*SessionWritten, error) {
	session, err := c.SessionCookieName(ctx)
	if err != nil {
		return nil, err
	}
	write := sessionWriteBody{Cookies: PhpCookies(cookies, session), Ops: ops, Client: client, Close: true, Previous: previous}
	if seen != nil {
		write.FlashSeen = &seen
	}
	written, err := c.sessionWrite(ctx, session, write)
	if err != nil {
		return nil, err
	}
	if len(written.ID) != 40 || !isAlphanumeric(written.ID) || len(written.Token) != 40 || !isAlphanumeric(written.Token) {
		// An older package saved the session and dropped what it didn't know.
		return nil, &InvalidResponseError{Reason: "the session write's answer has no session ID and token: update brf-tech/cognate-laravel in the PHP app"}
	}

	return written, nil
}

func (c *Client) sessionWrite(ctx context.Context, session string, write sessionWriteBody) (*SessionWritten, error) {
	if write.Ops == nil {
		write.Ops = []SessionOp{}
	}
	body, err := marshal(write)
	if err != nil {
		return nil, &ConfigError{Reason: "couldn't encode the session write: " + err.Error()}
	}
	result, err := c.exchange(ctx, outgoing{method: http.MethodPost, endpoint: "session/write", body: body})
	if err != nil {
		return nil, err
	}

	var written SessionWritten
	if err := json.Unmarshal(result.result, &written); err != nil {
		return nil, &InvalidResponseError{Reason: "the session write's answer isn't valid: " + err.Error()}
	}
	if written.Cookie != nil {
		if written.Cookie.Name != session {
			return nil, &InvalidResponseError{Reason: "the session write answered a cookie other than the PHP session cookie"}
		}
		pair, _, _ := strings.Cut(written.Cookie.Header, ";")
		name, value, _ := strings.Cut(pair, "=")
		value = strings.TrimSpace(value)
		if strings.TrimSpace(name) != session || len(value) != 40 || !isAlphanumeric(value) {
			return nil, &InvalidResponseError{Reason: "the session cookie in the session write's answer isn't a session ID cookie"}
		}
	}

	return &written, nil
}
