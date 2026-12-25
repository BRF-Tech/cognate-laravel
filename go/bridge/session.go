package bridge

import (
	"context"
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
	session, err := c.SessionCookieName(ctx)
	if err != nil {
		return nil, err
	}
	body, err := marshal(sessionTouchBody{Client: client, Cookies: PhpCookies(cookies, session), Previous: previous, PeekFlash: peek})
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
	case touched.Token == "":
		return nil, &InvalidResponseError{Reason: "the session touch's answer has no CSRF token"}
	case touched.Config.Lifetime < 0:
		return nil, &InvalidResponseError{Reason: "the session touch's answer has a negative lifetime"}
	}

	return &touched, nil
}
