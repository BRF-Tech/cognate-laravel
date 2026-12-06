package bridge

import (
	"context"
	"encoding/json"
	"net/http"
)

// The session/touch call (php/src/Bridge/SessionToucher.php): everything about its
// JSON is in this file. Input `{"cookies": {..}, "previous": null | {"url", "route"}}`;
// answer `{"id", "token", "started", "config", "xsrf"}`, config null without a session
// driver.

// SessionTouched is session/touch's answer: the PHP session the browser's cookies name, as
// Laravel's StartSession leaves it after starting and saving it for one request, and the
// session config both apps build PHP's cookies from.
//
// ID is the session's ID (a new one when the request had none, or one PHP refuses: Started is
// then true). Token is the session's CSRF token (`_token`). XSRF says the web group's
// PreventRequestForgery adds the XSRF-TOKEN cookie (its shouldAddXsrfTokenCookie). With a
// null session driver PHP has no session: Config is nil, ID and Token are empty (null).
type SessionTouched struct {
	ID      string         `json:"id"`
	Token   string         `json:"token"`
	Started bool           `json:"started"`
	Config  *SessionConfig `json:"config"`
	XSRF    bool           `json:"xsrf"`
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

type sessionTouchBody struct {
	Cookies  map[string]string `json:"cookies"`
	Previous *PreviousURL      `json:"previous"`
}

// SessionTouch starts and saves the PHP session the browser's cookies name (POST
// session/touch), as PHP's StartSession does on every request of the web group: a valid ID is
// kept, a missing or refused one replaced by a new session. The cookies are picked as for
// [Client.AuthUser]; inside Laravel Go's web group they may be the values its EncryptCookies
// decrypted. previous is the URL PHP would store as the session's previous one (nil: none).
// A touch is never repeated, since a timeout may mean PHP saved the session.
func (c *Client) SessionTouch(ctx context.Context, cookies []*http.Cookie, previous *PreviousURL) (*SessionTouched, error) {
	session, err := c.SessionCookieName(ctx)
	if err != nil {
		return nil, err
	}
	body, err := marshal(sessionTouchBody{Cookies: PhpCookies(cookies, session), Previous: previous})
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
