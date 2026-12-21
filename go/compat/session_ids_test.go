package compat

// The session ID a request's cookie names, when no live session has it (never seen, expired, not
// an ID at all): which of them the request's session keeps, beside what Laravel PHP does with the
// same cookies (Cognate's compat/fixtures/php/session-ids.json, written by the PHP harness).

import (
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"testing"
	"time"
)

func TestSessionIDsNoLiveSessionHas(t *testing.T) {
	dir, keys := phpFixtures(t)
	fixture := readFixture[struct {
		Producer Producer `json:"producer"`
		Cases    []struct {
			Name      string `json:"name"`
			ID        string `json:"id"`
			SetCookie string `json:"set_cookie"`
			Kept      bool   `json:"kept"`
			Theme     any    `json:"theme"`
		} `json:"cases"`
	}](t, dir, "session-ids.json")
	requireProducer(t, fixture.Producer, "php")
	sessionID := regexp.MustCompile(`^[A-Za-z0-9]{40}$`)

	var names []string
	for _, c := range fixture.Cases {
		names = append(names, c.Name)
		t.Run(c.Name, func(t *testing.T) {
			app, base := newTestApp(t, appConfig(keys, "aes-256-cbc"))
			if c.Name == "expired" {
				// The app's own session file under that ID, idle for three hours; the lifetime is two.
				var written SessionView
				if err := DecodeResponse(Get(app, WriteSessionPath, ""), &written); err != nil {
					t.Fatal(err)
				}
				file := filepath.Join(SessionsDir(base), c.ID)
				if err := os.Rename(filepath.Join(SessionsDir(base), written.ID), file); err != nil {
					t.Fatal(err)
				}
				old := time.Now().Add(-3 * time.Hour)
				if err := os.Chtimes(file, old, old); err != nil {
					t.Fatal(err)
				}
			}

			name, value := CookiePair(c.SetCookie)
			var view SessionView
			if err := DecodeResponse(Get(app, SessionPath, name+"="+value), &view); err != nil {
				t.Fatal(err)
			}

			// PHP can retain a well-formed ID when there is no live session.
			// Laravel Go rotates it. Both must start with empty user data.
			if c.Kept != (c.Name != "malformed") {
				t.Fatal("unexpected PHP session rotation in the reference fixture")
			}
			if view.ID == c.ID {
				t.Fatal("the native store reused a session ID with no live entry")
			}
			if view.Data["theme"] != c.Theme {
				t.Errorf("the session's theme is %v, PHP's %v", view.Data["theme"], c.Theme)
			}
			if !sessionID.MatchString(view.ID) {
				t.Errorf("the session's ID is %q", view.ID)
			}
		})
	}
	if want := []string{"unknown", "expired", "malformed"}; !slices.Equal(names, want) {
		t.Errorf("session-ids.json has the cases %v, want %v", names, want)
	}
}
