package bridge

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"strings"
	"testing"
)

func TestSessionPasswordIsComparedAsAuthenticateSessionDoes(t *testing.T) {
	// hash_hmac('sha256', 'stored-hash', 'base64:a2V5')
	const mac = "c04bd81b2865c1508cf54419e1803e95887228ecece9c0e8c538ba4e210aa834"
	for _, c := range []struct {
		hash    string
		mac     bool
		key     string
		stored  string
		matches bool
	}{
		{mac, true, "base64:a2V5", "stored-hash", true},
		{"stored-hash", true, "base64:a2V5", "stored-hash", true},
		{"stored-hash", false, "base64:a2V5", "stored-hash", true},
		{mac, false, "base64:a2V5", "stored-hash", false},
		{mac, true, "base64:a2V5", "another-hash", false},
		{mac, true, "key", "stored-hash", false},
		{"", true, "base64:a2V5", "", false},
	} {
		var user SessionUser
		answer := fmt.Sprintf(`{"id": 7, "ask": false, "password": {"hash": %q, "mac": %t}}`, c.hash, c.mac)
		if err := json.Unmarshal([]byte(answer), &user); err != nil {
			t.Fatal(err)
		}
		if got := user.Password.Matches(c.key, c.stored); got != c.matches {
			t.Errorf("%q with mac %t against %q: %t", c.hash, c.mac, c.stored, got)
		}
		if shown := fmt.Sprintf("%v %+v %#v %v", user.Password, user, user.Password, *user.Password); c.hash != "" && strings.Contains(shown, c.hash) {
			t.Errorf("the hash is printed: %s", shown)
		}
	}
}

func TestOnlyASessionPHPJustEndedHasNoToken(t *testing.T) {
	for _, ended := range []bool{true, false} {
		s := newStandin(t, false)
		client := s.client(t, func(cfg *Config) { cfg.SessionCookie = "php_session" })
		s.sessionTouch = func(w http.ResponseWriter, nonce string, _ []byte) {
			s.answer(w, nonce, http.StatusOK, fmt.Sprintf(`{"ok":true,"result":{"user":{"id":null,"ask":false,"password":null,"ended":%t},"id":%q,"token":null,"started":false,"config":{"cookie":"php_session","lifetime":120,"path":"/","http_only":true},"xsrf":true,"flash_consumed":false,"flash_pending":false}}`, ended, strings.Repeat("a", 40)))
		}
		touched, err := client.SessionTouchUser(context.Background(), ParseCookies("php_session=enc"), nil, false, &SessionVisitor{IP: "192.0.2.7", UserAgent: "Example Browser"}, SessionAsk{Guard: "web", End: true})
		if ended && (err != nil || !touched.User.Ended) || !ended && err == nil {
			t.Errorf("ended %t: %+v, %v", ended, touched, err)
		}
		if got := string(s.seen()[0].Body); got != `{"client":{"ip":"192.0.2.7","user_agent":"Example Browser"},"cookies":{"php_session":"enc"},"previous":null,"user":"web","end":true}` {
			t.Errorf("body %s", got)
		}
	}
}

func TestTheSessionsPagesAreAskedFor(t *testing.T) {
	ask := SessionAsk{Hold: true, ReadPrevious: true, ReadIntended: true}
	for answer, ok := range map[string]bool{
		`"previous_url":"http://localhost/desk","intended_url":"",`: true,
		`"previous_url":"http://localhost/desk",`:                   false,
		`"intended_url":"",`: false,
		``:                   false,
	} {
		s := newStandin(t, false)
		client := s.client(t, func(cfg *Config) { cfg.SessionCookie = "php_session" })
		s.sessionTouch = func(w http.ResponseWriter, nonce string, _ []byte) {
			s.answer(w, nonce, http.StatusOK, fmt.Sprintf(`{"ok":true,"result":{%s"id":%q,"token":%q,"started":false,"config":{"cookie":"php_session","lifetime":120,"path":"/","http_only":true},"xsrf":true}}`, answer, strings.Repeat("a", 40), strings.Repeat("t", 40)))
		}
		touched, err := client.SessionTouchUser(context.Background(), ParseCookies("php_session=enc"), nil, false, nil, ask)
		if ok && (err != nil || *touched.PreviousURL != "http://localhost/desk" || *touched.IntendedURL != "") || !ok && err == nil {
			t.Errorf("%s: %+v, %v", answer, touched, err)
		}
		if got := string(s.seen()[0].Body); got != `{"cookies":{"php_session":"enc"},"previous":null,"hold":true,"read_previous":true,"read_intended":true}` {
			t.Errorf("body %s", got)
		}
	}
	for op, want := range map[*SessionOp]string{
		new(KeepIntended("http://localhost/keys?a=1&b=2")): `{"op":"intended","url":"http://localhost/keys?a=1&b=2"}`,
		new(PullIntended()):         `{"op":"pull_intended"}`,
		new(Remembered("x", false)): `{"op":"remembered","kept":"x","login":false}`,
	} {
		if got, err := op.MarshalJSON(); err != nil || string(got) != want {
			t.Errorf("%s, %v, want %s", got, err, want)
		}
	}
}

func TestASessionIsHeldForWhatPHPWouldMiss(t *testing.T) {
	// An older bridge package says nothing of it, and holds the session.
	for answer, released := range map[string]bool{`"released":true,`: true, ``: false} {
		s := newStandin(t, false)
		client := s.client(t, func(cfg *Config) { cfg.SessionCookie = "php_session" })
		s.sessionTouch = func(w http.ResponseWriter, nonce string, _ []byte) {
			s.answer(w, nonce, http.StatusOK, fmt.Sprintf(`{"ok":true,"result":{%s"id":%q,"token":%q,"started":false,"config":{"cookie":"php_session","lifetime":120,"path":"/","http_only":true},"xsrf":true}}`, answer, strings.Repeat("a", 40), strings.Repeat("t", 40)))
		}
		touched, err := client.SessionTouchUser(context.Background(), ParseCookies("php_session=enc"), nil, false, nil, SessionAsk{Hold: true, HoldFor: []string{HoldFlash, HoldPrevious}})
		if err != nil || touched.Released != released {
			t.Errorf("%q: %+v, %v", answer, touched, err)
		}
		if got := string(s.seen()[0].Body); got != `{"cookies":{"php_session":"enc"},"previous":null,"hold":true,"hold_for":["flash","previous"]}` {
			t.Errorf("body %s", got)
		}
	}
}

func TestARememberedVisitorsSessionIsHeld(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.SessionCookie = "php_session" })
	id, next := strings.Repeat("a", 40), strings.Repeat("n", 40)
	s.sessionTouch = func(w http.ResponseWriter, nonce string, _ []byte) {
		s.answer(w, nonce, http.StatusOK, fmt.Sprintf(`{"ok":true,"result":{"held":true,"kept":"sealed","next_token":%q,"user":{"id":7,"ask":false,"password":null},"id":%q,"token":%q,"started":false,"config":{"cookie":"php_session","lifetime":120,"path":"/","http_only":true},"xsrf":true,"flash_consumed":false,"flash_pending":false}}`, next, id, id))
	}
	touched, err := client.SessionTouchUser(context.Background(), ParseCookies("php_session=enc"), nil, false, nil, SessionAsk{Guard: "web", Login: LoginLater})
	if err != nil || !touched.Held || touched.NextToken != next || touched.Kept != "sealed" {
		t.Errorf("%+v, %v", touched, err)
	}
	if got := string(s.seen()[0].Body); got != `{"cookies":{"php_session":"enc"},"previous":null,"user":"web","login":"later"}` {
		t.Errorf("body %s", got)
	}
}

func TestAHeldSessionIsAskedForAndClosedOnce(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.SessionCookie = "php_session" })
	id, token := strings.Repeat("a", 40), strings.Repeat("t", 40)
	s.sessionTouch = func(w http.ResponseWriter, nonce string, _ []byte) {
		s.answer(w, nonce, http.StatusOK, fmt.Sprintf(`{"ok":true,"result":{"flash":{"status":"Pinned."},"id":%q,"token":%q,"started":false,"config":{"cookie":"php_session","lifetime":120,"path":"/","http_only":true},"xsrf":true,"flash_consumed":true,"flash_pending":false}}`, id, token))
	}
	touched, err := client.SessionTouchUser(context.Background(), ParseCookies("php_session=enc"), nil, false, nil, SessionAsk{Hold: true, Flash: []string{"status", "errors"}})
	if err != nil || string(touched.Flash["status"]) != `"Pinned."` || len(touched.Flash) != 1 {
		t.Errorf("%+v, %v", touched, err)
	}
	if got := string(s.seen()[0].Body); got != `{"cookies":{"php_session":"enc"},"previous":null,"hold":true,"flash":["status","errors"]}` {
		t.Errorf("body %s", got)
	}
}
