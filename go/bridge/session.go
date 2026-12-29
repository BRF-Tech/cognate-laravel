package bridge

import (
	"context"
	"crypto/hmac"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"net/http"

	"go.laravel.com/web"
)

// The session/touch call (php/src/Bridge/SessionToucher.php): everything about its
// JSON is in this file. Input `{"cookies": {..}, "previous": null | {"url", "route"},
// "peek_flash"?: true}`; answer `{"id", "token", "started", "config", "xsrf", "flash_consumed",
// "flash_pending"}`, config null without a session driver and with a pending flash.

// SessionTouched is session/touch's answer: the PHP session the browser's cookies name, as
// Laravel's StartSession leaves it after starting and saving it for one request, and the
// session config both apps build PHP's cookies from.
//
// ID is the session's ID (a new one when the request had none, or one PHP refuses: Started is
// then true). Token is the session's CSRF token (`_token`). XSRF says the web group's CSRF
// middleware (Laravel 13's PreventRequestForgery, Laravel 12's ValidateCsrfToken or
// VerifyCsrfToken) adds the XSRF-TOKEN cookie (its shouldAddXsrfTokenCookie). With a null
// session driver PHP has no session: Config is nil, ID and Token are empty (null).
//
// FlashConsumed says the session held a flash for this request (`_flash.old` not empty), which
// the touch aged as PHP's own save does: a page that may show it can't (no session value leaves
// PHP), and fails closed. FlashPending says a peek found a flash for this request and left the
// session as it was: PHP must answer the request; it comes alone (no ID, token, config, nothing
// started, no XSRF, nothing consumed).
type SessionTouched struct {
	ID            string         `json:"id"`
	Token         string         `json:"token"`
	Started       bool           `json:"started"`
	Config        *SessionConfig `json:"config"`
	XSRF          bool           `json:"xsrf"`
	FlashConsumed bool           `json:"flash_consumed"`
	FlashPending  bool           `json:"flash_pending"`
	// User is what the session says about the logged-in user, when the touch asked
	// ([Client.SessionTouchUser]). Nil says nothing: ask [Client.AuthUser].
	User *SessionUser `json:"user"`
	// Flash is what this request was flashed of the keys the touch asked for (SessionAsk.Flash).
	// Nil when it didn't ask or a value can't leave PHP: then FlashConsumed decides.
	Flash map[string]json.RawMessage `json:"flash"`
	// FlashSeen is the names of what a held session was flashed for this request, for
	// [Client.SessionClose]: another request may flash something before it.
	FlashSeen []string `json:"flash_seen"`
	// PreviousURL is the last page the session saw before this request, and IntendedURL the page a
	// guest was sent to the login from (`url.intended`), when the touch asked (SessionAsk.ReadPrevious,
	// SessionAsk.ReadIntended); empty for none, nil when it didn't ask.
	PreviousURL *string `json:"previous_url"`
	IntendedURL *string `json:"intended_url"`
	// IntendedKept says SessionAsk.Intended is in the session.
	IntendedKept bool `json:"intended_kept"`
	// Held says the remember-me cookie logs User in once the page asks who is logged in
	// (SessionAsk.Login LoginLater): nothing was saved, and [Client.SessionClose] must, with
	// [Remembered] first. NextToken is the session's CSRF token after that login, for what the page
	// prints from then on. Kept is that token and the session as the touch saw it, encrypted.
	Held bool `json:"held"`
	// Released says the session had nothing of SessionAsk.HoldFor and was saved as without Hold: no
	// close follows. An older bridge package never says so, and holds it.
	Released  bool   `json:"released"`
	NextToken string `json:"next_token"`
	Kept      string `json:"kept"`
}

// SessionAsk is what a touch asks of the session. Guard is the guard whose user it names. Hold
// opens the session without saving it: [Client.SessionClose] saves it once at the end. Flash is
// the flash keys the page reads. Intended is the page asked for, which a visitor that is certainly a
// guest, or whose session is ended here, comes back to after the login (`url.intended`).
// ReadPrevious and ReadIntended say a redirect may go to the session's previous page, or to the
// intended one. End says the user's password isn't the
// one the session was made with: PHP looks for itself and ends the session (SessionUser.Ended) as
// AuthenticateSession does. Writes and Flashes are the keys the request may put or forget, and
// flash: PHP refuses one that isn't listed (`cognate-bridge.session.keys`, `.flash`) here, before
// the action, and not at the close.
type SessionAsk struct {
	Guard string
	End   bool
	Hold  bool
	// HoldFor comes only with Hold, for a page that writes nothing and may still leave the request to
	// PHP: the session is held only when it has one of these, and saved at once otherwise
	// (SessionTouched.Released). HoldFlash: what it was flashed. HoldPrevious: the page before this one,
	// for `url()->previous()` without a Referer. Empty: held whatever it has.
	HoldFor  []string
	Flash    []string
	Writes   []string
	Flashes  []string
	Intended string

	ReadPrevious bool
	ReadIntended bool

	// Login is what to do about a remember-me cookie of a session without a user: LoginNow or
	// LoginLater. Empty: auth/user answers, and nobody is logged in.
	Login string
}

// What SessionAsk.HoldFor names.
const (
	HoldFlash    = "flash"
	HoldPrevious = "previous"
)

// When a remember-me cookie logs its user in: in PHP that is the first time a request asks who is
// logged in. LoginNow is in the touch, for a page that certainly asks and doesn't write the session.
// LoginLater is in the close, when the page asked.
const (
	LoginNow   = "now"
	LoginLater = "later"
)

// SessionUser is the user a PHP session names, without the user's row
// (php/src/Bridge/SessionLogin.php). RawID is the user's key, null when the session has no user.
// Ask says the session alone doesn't decide: ask [Client.AuthUser], never assume a guest.
// Password is the password hash the session keeps, when PHP's AuthenticateSession compares it.
type SessionUser struct {
	RawID    json.RawMessage  `json:"id"`
	Ask      bool             `json:"ask"`
	Password *SessionPassword `json:"password"`
	// Ended says PHP ended the session as asked (SessionAsk.End): the page answers PHP's
	// AuthenticationException.
	Ended bool `json:"ended"`
	// Forget is the remember-me cookie PHP deletes with the session it ended.
	Forget string `json:"forget"`
}

// SessionPassword is the session's password_hash_<guard>. Printing it shows nothing of it.
type SessionPassword struct {
	hash string
	mac  bool
}

// UnmarshalJSON reads the answer's {"hash", "mac"}.
func (p *SessionPassword) UnmarshalJSON(data []byte) error {
	var fields struct {
		Hash string `json:"hash"`
		MAC  bool   `json:"mac"`
	}
	if err := json.Unmarshal(data, &fields); err != nil {
		return err
	}
	p.hash, p.mac = fields.Hash, fields.MAC

	return nil
}

// String keeps the hash out of every log and error text.
func (SessionPassword) String() string { return "SessionPassword(..)" }

// GoString is String for %#v.
func (p SessionPassword) GoString() string { return p.String() }

// Matches is AuthenticateSession::validatePasswordHash(): the session's value is the HMAC-SHA256
// of the user's password hash, keyed with app.key as configured, or that hash itself (the older
// form). Compared in constant time.
func (p SessionPassword) Matches(appKey, passwordHash string) bool {
	if passwordHash == "" {
		return false
	}
	h := hmac.New(sha256.New, []byte(appKey))
	h.Write([]byte(passwordHash))
	keyed := p.mac && subtle.ConstantTimeCompare([]byte(hex.EncodeToString(h.Sum(nil))), []byte(p.hash)) == 1

	return keyed || subtle.ConstantTimeCompare([]byte(passwordHash), []byte(p.hash)) == 1
}

// SessionConfig is the PHP app's config('session') as its cookies read it. A null in PHP is
// the zero value: no path (Symfony's Cookie makes it /), no domain, not secure
// (StartSession's `$config['secure'] ?? false`), no SameSite. Lifetime is in minutes.
type SessionConfig struct {
	Cookie        string `json:"cookie"`
	Lifetime      int    `json:"lifetime"`
	ExpireOnClose bool   `json:"expire_on_close"`
	Path          string `json:"path"`
	Domain        string `json:"domain"`
	Secure        bool   `json:"secure"`
	HTTPOnly      bool   `json:"http_only"`
	SameSite      string `json:"same_site"`
	Partitioned   bool   `json:"partitioned"`
}

// PreviousURL is what StartSession::storeCurrentUrl would keep for the request (a GET on a
// route, not AJAX, not a prefetch): Request::fullUrl() and the route's name (nil: unnamed).
type PreviousURL struct {
	URL   string  `json:"url"`
	Route *string `json:"route"`
}

// SessionVisitor carries browser metadata, never a user ID.
type SessionVisitor struct {
	IP        string `json:"ip"`
	UserAgent string `json:"user_agent"`
}

// VisitorOf uses the trusted proxy policy of the request's application.
func VisitorOf(r *web.Request) *SessionVisitor {
	return &SessionVisitor{IP: r.IP(), UserAgent: r.Header.Get("User-Agent")}
}

type sessionTouchBody struct {
	Client    *SessionVisitor   `json:"client,omitempty"`
	Cookies   map[string]string `json:"cookies"`
	Previous  *PreviousURL      `json:"previous"`
	PeekFlash bool              `json:"peek_flash,omitempty"`
	User      string            `json:"user,omitempty"`
	End       bool              `json:"end,omitempty"`
	Hold      bool              `json:"hold,omitempty"`
	HoldFor   []string          `json:"hold_for,omitempty"`
	Flash     []string          `json:"flash,omitempty"`
	Writes    []string          `json:"writes,omitempty"`
	Flashes   []string          `json:"flashes,omitempty"`
	Intended  string            `json:"intended,omitempty"`

	ReadPrevious bool `json:"read_previous,omitempty"`
	ReadIntended bool `json:"read_intended,omitempty"`

	Login string `json:"login,omitempty"`
}

// SessionTouch starts and saves the PHP session the browser's cookies name (POST
// session/touch), as PHP's StartSession does on every request of the web group: a valid ID is
// kept, a missing or refused one replaced by a new session. The cookies are picked as for
// [Client.AuthUser]; inside Laravel Go's web group they may be the values its EncryptCookies
// decrypted. previous is the URL PHP would store as the session's previous one (nil: none).
// With peek (a request the connector holds whole, on a route that may show PHP's flash) a flash
// pending for this request is left in the session untouched and the answer says FlashPending;
// without a flash a peek is a plain touch. A touch is never repeated, since a timeout may mean
// PHP saved the session.
func (c *Client) SessionTouch(ctx context.Context, cookies []*http.Cookie, previous *PreviousURL, peek bool) (*SessionTouched, error) {
	return c.SessionTouchFrom(ctx, cookies, previous, peek, nil)
}

// SessionTouchFrom includes the browser information for the database session row.
func (c *Client) SessionTouchFrom(ctx context.Context, cookies []*http.Cookie, previous *PreviousURL, peek bool, client *SessionVisitor) (*SessionTouched, error) {
	return c.SessionTouchUser(ctx, cookies, previous, peek, client, SessionAsk{})
}

// SessionTouchUser is [Client.SessionTouchFrom] that also asks what the session says about the
// logged-in user of a guard (SessionTouched.User): one call for a page that shows its user, instead
// of a touch and [Client.AuthUser]. An empty ask asks nothing.
func (c *Client) SessionTouchUser(ctx context.Context, cookies []*http.Cookie, previous *PreviousURL, peek bool, client *SessionVisitor, ask SessionAsk) (*SessionTouched, error) {
	session, err := c.SessionCookieName(ctx)
	if err != nil {
		return nil, err
	}
	body, err := marshal(sessionTouchBody{
		Client:    client,
		Cookies:   PhpCookies(cookies, session),
		Previous:  previous,
		PeekFlash: peek,
		User:      ask.Guard,
		End:       ask.End,
		Hold:      ask.Hold,
		HoldFor:   ask.HoldFor,
		Flash:     ask.Flash,
		Writes:    ask.Writes,
		Flashes:   ask.Flashes,
		Intended:  ask.Intended,

		ReadPrevious: ask.ReadPrevious,
		ReadIntended: ask.ReadIntended,

		Login: ask.Login,
	})
	if err != nil {
		return nil, &ConfigError{Reason: "couldn't encode the session touch: " + err.Error()}
	}
	result, err := c.exchange(ctx, outgoing{method: http.MethodPost, endpoint: "session/touch", body: body})
	if err != nil {
		return nil, err
	}

	var touched SessionTouched
	if err := json.Unmarshal(result.result, &touched); err != nil {
		return nil, &InvalidResponseError{Reason: "the session touch's answer isn't valid: " + err.Error()}
	}
	if touched.User != nil && len(touched.User.RawID) == 0 {
		// Not a guest: PHP writes null for one.
		return nil, &InvalidResponseError{Reason: "the session touch's answer has a user without a key"}
	}
	if touched.FlashPending {
		// A pending flash comes alone: PHP left the session as it was.
		if touched.Config != nil || touched.ID != "" || touched.Token != "" || touched.Started || touched.XSRF || touched.FlashConsumed {
			return nil, &InvalidResponseError{Reason: "the session touch's answer has a pending flash and a session"}
		}

		return &touched, nil
	}
	if touched.Config == nil {
		// PHP has no session (a null driver): no ID, no token, no cookies.
		return &touched, nil
	}
	switch {
	case touched.Config.Cookie != session:
		return nil, &InvalidResponseError{Reason: "the session touch answered another session cookie than the PHP session cookie"}
	case len(touched.ID) != 40 || !isAlphanumeric(touched.ID):
		return nil, &InvalidResponseError{Reason: "the session touch's answer has no session ID"}
	case touched.Token == "" && (touched.User == nil || !touched.User.Ended):
		// Only a session PHP just ended has none.
		return nil, &InvalidResponseError{Reason: "the session touch's answer has no CSRF token"}
	case touched.Config.Lifetime < 0:
		return nil, &InvalidResponseError{Reason: "the session touch's answer has a negative lifetime"}
	case ask.ReadPrevious && touched.PreviousURL == nil, ask.ReadIntended && touched.IntendedURL == nil:
		return nil, &InvalidResponseError{Reason: "session/touch didn't answer for the session's pages: update brf-tech/cognate-laravel in the PHP app"}
	}

	return &touched, nil
}
