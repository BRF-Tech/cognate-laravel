package compat

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"maps"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strconv"
	"strings"
	"sync"

	laravel "go.laravel.com"
	"go.laravel.com/auth"
	"go.laravel.com/config"
	"go.laravel.com/cookie"
	"go.laravel.com/hash"
	"go.laravel.com/lottery"
	"go.laravel.com/routing"
	"go.laravel.com/web"
)

// AppConfig configures the kit's Laravel Go application. Everything else is Laravel Go's
// default: the global and web middleware stacks (EncryptCookies, StartSession,
// ValidateCSRFToken, laravel.go:1022-1038) with auth.Session appended to the web stack.
type AppConfig struct {
	// Cipher is APP_CIPHER, such as aes-256-cbc.
	Cipher string
	// Key is APP_KEY and PreviousKeys is APP_PREVIOUS_KEYS.
	Key          string
	PreviousKeys []string
	// BasePath is APP_BASE_PATH, a directory the app may write to: the file session driver keeps
	// its sessions in [SessionsDir] beneath it.
	BasePath string
	// EncryptSessions is SESSION_ENCRYPT.
	EncryptSessions bool
	// Rounds is BCRYPT_ROUNDS; zero leaves Laravel Go's default, 12.
	Rounds int
	// Logger receives the app's logs; nil discards them.
	Logger *slog.Logger
}

// SessionsDir is where the file session driver of an app with this APP_BASE_PATH keeps its
// sessions (laravel.go:1113-1116, config/config.go:143).
func SessionsDir(basePath string) string {
	return filepath.Join(basePath, "storage", "framework", "sessions")
}

// The kit's routes, all in the web middleware group.
const (
	// CookiesPath answers the cookies the route sees, as JSON (name => value).
	CookiesPath = "/cookies"
	// SetCookiesPath sets [CookieValues] on the response.
	SetCookiesPath = "/cookies/set"
	// SessionPath answers the route's session as a [SessionView].
	SessionPath = "/session"
	// WriteSessionPath writes the kit's session data, logs the kit's user in, and answers the
	// session as a [SessionView].
	WriteSessionPath = "/session/write"
)

// SessionView is what a route sees of its session.
type SessionView struct {
	ID    string         `json:"id"`
	Token string         `json:"token"`
	Data  map[string]any `json:"data"`
	// UserID is auth.ID: the logged-in user's ID, or "" for a guest.
	UserID string `json:"user_id"`
	// PHPUser reports whether the session holds Laravel PHP's user key ([PHPUserKey]).
	PHPUser bool `json:"php_user"`
}

// User is the kit's user for the session guard.
type User struct {
	ID            int64
	Email         string
	Password      string
	RememberToken *string
}

const userEmail = "user@example.test"

// userPassword is the kit's user's password hash, made once per process: Laravel Go signs it
// into the session's fingerprint (auth/guard.go:719-726), so a session written by one process
// keeps its user only in that process.
var userPassword = sync.OnceValue(func() string {
	hashed, err := hash.Hasher{Rounds: hash.MinRounds}.Make(Password)
	if err != nil {
		panic(err)
	}

	return hashed
})

func kitUser() User {
	return User{ID: UserID, Email: userEmail, Password: userPassword()}
}

// AuthIdentifier is the text key accepted by the kit's user provider.
func (u User) AuthIdentifier() string {
	return strconv.FormatInt(u.ID, 10)
}

// AuthPassword returns the hash used to sign the session.
func (u User) AuthPassword() string {
	return u.Password
}

// AuthRememberToken returns the current token or the empty string.
func (u User) AuthRememberToken() string {
	if u.RememberToken == nil {
		return ""
	}

	return *u.RememberToken
}

var errReadOnly = errors.New("compat: the kit's users are read-only")

// kitUsers is an auth.Users that knows the kit's one user, without a database.
type kitUsers struct{}

func (kitUsers) Find(_ context.Context, id string) (*User, error) {
	if id != strconv.Itoa(UserID) {
		return nil, nil
	}
	user := kitUser()

	return &user, nil
}

func (kitUsers) FindForLogin(_ context.Context, login string) (*User, error) {
	if login != userEmail {
		return nil, nil
	}
	user := kitUser()

	return &user, nil
}

// FindByEmail is for password resets. The kit's read-only user cannot reset a password.
func (kitUsers) FindByEmail(context.Context, string) (*User, error) {
	return nil, nil
}

func (kitUsers) UpdatePassword(context.Context, *User, string) error {
	return errReadOnly
}

func (kitUsers) UpdateRememberToken(context.Context, *User, string) error {
	return errReadOnly
}

// offline selects the stores and services that need no database or network (the fallbacks
// laraveltest uses, laraveltest/laraveltest.go:201-214).
var offline = map[string]string{
	"BROADCAST_CONNECTION": "discard",
	"CACHE_STORE":          "memory",
	"FEATURE_STORE":        "memory",
	"MAIL_MAILER":          "log",
	"OTEL_SDK_DISABLED":    "true",
	"QUEUE_CONNECTION":     "sync",
	"SMS_SENDER":           "log",
	"WORKFLOW_STORE":       "memory",
}

// env is the app's whole environment: neither the process environment nor a .env file is read.
func (c AppConfig) env() map[string]string {
	vars := map[string]string{
		"APP_NAME":          "Laravel",
		"APP_ENV":           "local",
		"APP_DEBUG":         "true",
		"APP_URL":           "http://localhost",
		"APP_KEY":           c.Key,
		"APP_PREVIOUS_KEYS": strings.Join(c.PreviousKeys, ","),
		"APP_CIPHER":        c.Cipher,
		"APP_BASE_PATH":     c.BasePath,
		"SESSION_DRIVER":    "file",
		"SESSION_COOKIE":    SessionCookie,
		"SESSION_ENCRYPT":   strconv.FormatBool(c.EncryptSessions),
		"SESSION_LIFETIME":  "120",
	}
	maps.Copy(vars, offline)
	if c.Rounds != 0 {
		vars["BCRYPT_ROUNDS"] = strconv.Itoa(c.Rounds)
	}

	return vars
}

// NewApp builds the kit's Laravel Go application with laravel.New.
func NewApp(c AppConfig) (*laravel.App, error) {
	if c.BasePath == "" || !filepath.IsAbs(c.BasePath) {
		return nil, fmt.Errorf("compat: the app needs an absolute BasePath, got %q", c.BasePath)
	}
	logger := c.Logger
	if logger == nil {
		logger = slog.New(slog.DiscardHandler)
	}

	return laravel.New(laravel.Options{
		Env:    config.NewEnv(c.env()),
		Logger: logger,
		// The session store's garbage collection never runs, so it can't sweep a copied
		// session file.
		Lottery: lottery.AlwaysLose,
		Users:   []laravel.UserProvider{laravel.Users[User](kitUsers{})},
		Middleware: func(m *laravel.Middleware, _ *config.Config) {
			m.Web.Append(auth.Session[User]{})
		},
		Routes: laravel.Routes{Web: routes},
	})
}

func routes(route *routing.Router, _ *config.Config) {
	route.Get(CookiesPath, func(r *web.Request) *web.Response {
		seen := map[string]string{}
		for _, c := range r.Cookies() {
			seen[c.Name] = c.Value
		}

		return web.JSON(seen)
	})

	route.Get(SetCookiesPath, func(r *web.Request) *web.Response {
		res := web.Text("ok")
		for _, c := range CookieValues {
			res.WithCookie(cookie.Session(c.Name, c.Value))
		}

		return res
	})

	route.Get(SessionPath, func(r *web.Request) *web.Response {
		return web.JSON(viewOf(r))
	})

	route.Get(WriteSessionPath, func(r *web.Request) *web.Response {
		s := r.Session()
		s.Put("theme", "dark")
		s.Put("cart", map[string]any{"items": []int{1, 2, 3}})
		s.Flash("status", "Saved!")

		// A real login: the guard regenerates the session ID and stores the user's ID and
		// password fingerprint (auth/guard.go:654-658).
		user := kitUser()
		if err := auth.Login(r, &user, false); err != nil {
			return web.Fail(err)
		}

		return web.JSON(viewOf(r))
	})
}

func viewOf(r *web.Request) SessionView {
	s := r.Session()

	return SessionView{ID: s.ID(), Token: s.Token(), Data: s.All(), UserID: auth.ID(r), PHPUser: s.Exists(PHPUserKey)}
}

// Get sends a GET request for path to app, with cookieHeader as the Cookie header when it isn't
// empty, and returns the recorded response.
func Get(app http.Handler, path, cookieHeader string) *httptest.ResponseRecorder {
	req := httptest.NewRequest(http.MethodGet, "http://localhost"+path, nil)
	if cookieHeader != "" {
		req.Header.Set("Cookie", cookieHeader)
	}
	rec := httptest.NewRecorder()
	app.ServeHTTP(rec, req)

	return rec
}

// DecodeResponse decodes a 200 response's JSON body into v.
func DecodeResponse(rec *httptest.ResponseRecorder, v any) error {
	if rec.Code != http.StatusOK {
		return fmt.Errorf("compat: the app answered %d: %s", rec.Code, firstBytes(rec.Body.String(), 2000))
	}
	if err := json.Unmarshal(rec.Body.Bytes(), v); err != nil {
		return fmt.Errorf("compat: the app's answer isn't the expected JSON (%w): %s", err, firstBytes(rec.Body.String(), 2000))
	}

	return nil
}

func firstBytes(text string, n int) string {
	if len(text) <= n {
		return text
	}

	return text[:n] + "..."
}

// SetCookieHeader returns the Set-Cookie header of a response that sets the cookie name.
func SetCookieHeader(header http.Header, name string) (string, bool) {
	for _, value := range header.Values("Set-Cookie") {
		if strings.HasPrefix(value, name+"=") {
			return value, true
		}
	}

	return "", false
}

// CookiePair returns the name and value of a Set-Cookie header: what a browser sends back.
func CookiePair(setCookie string) (name, value string) {
	pair, _, _ := strings.Cut(setCookie, ";")
	name, value, _ = strings.Cut(strings.TrimSpace(pair), "=")

	return name, value
}
