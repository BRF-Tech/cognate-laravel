package connector

import (
	"crypto/subtle"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"strings"

	"github.com/brf-tech/cognate-laravel/go/bridge"
)

// The differential test's replay headers (Cognate docs/diff.md, "The contract a candidate
// meets").
const (
	headerReplayToken = "X-Cognate-Replay-Token"
	headerActAs       = "X-Cognate-Replay-Act-As"
	headerNow         = "X-Cognate-Replay-Now"
	headerConfig      = "X-Cognate-Replay-Config"
	headerHTTPFakes   = "X-Cognate-Replay-Http-Fakes"
	headerReconnect   = "X-Cognate-Replay-Reconnect"
	headerDiffError   = "X-Cognate-Replay-Diff-Error"
	// maxReplayText is the longest X-Cognate-Replay-Config or X-Cognate-Replay-Http-Fakes value (the PHP side's
	// ForwardedRequests::MAX_REPLAY_TEXT).
	maxReplayText = 262144
)

// ReplayHeaders and BridgeHeaders are the replay headers the harness sends and the bridge's own:
// only a request that carries one of them is a replay request. The connector's own headers
// aren't among them. The shared vectors (`headers`) pin both lists.
var (
	ReplayHeaders = []string{"X-Cognate-Replay-Config", "X-Cognate-Replay-Now", "X-Cognate-Replay-Http-Fakes", "X-Cognate-Replay-Act-As", "X-Cognate-Replay-Acting-As", "X-Cognate-Replay-Reconnect", "X-Cognate-Replay-Token", "X-Cognate-Replay-Diff-Error", "X-Cognate-Replay-Debug"}
	BridgeHeaders = []string{"X-Cognate-Bridge-Signature", "X-Cognate-Bridge-Nonce", "X-Cognate-Bridge-Timestamp", "X-Cognate-Bridge-Forward", "X-Cognate-Bridge-Download", "X-Cognate-Bridge-Schema", "X-Cognate-Bridge-Callback-Id"}
)

// replayHeader reports whether a header name is a replay or a bridge header.
func replayHeader(name string) bool {
	for _, known := range append(ReplayHeaders[:len(ReplayHeaders):len(ReplayHeaders)], BridgeHeaders...) {
		if strings.EqualFold(name, known) {
			return true
		}
	}

	return false
}

// forwardingHeaders say a proxy stands between the client and the app (the replay shims'
// ReplayGuard::FORWARDING_HEADERS).
var forwardingHeaders = []string{
	"Forwarded", "X-Forwarded-For", "X-Forwarded-Host", "X-Forwarded-Proto", "X-Forwarded-Port",
	"X-Forwarded-Prefix", "X-Forwarded-Server", "X-Real-Ip", "X-Client-Ip", "X-Cluster-Client-Ip",
	"True-Client-Ip", "Cf-Connecting-Ip", "Fastly-Client-Ip", "X-Original-Forwarded-For", "Via",
}

// replayIntake is the connector's replay mode: it checks the replay headers as the generated
// apps' shims do, then hands them on, in the signed envelope to PHP and as headers to an
// upstream (whose own shim checks them again).
type replayIntake struct {
	token string
}

// loadReplay turns replay mode on, as the shims' switch does: APP_ENV set and not production,
// and the replay copy's marker a regular file with a 64-hex-digit token and a workspace that
// holds .cognate-diff-workdir.
func loadReplay(marker, appEnv string) (*replayIntake, error) {
	if appEnv == "" || appEnv == "production" {
		return nil, &ConfigError{Reason: "replay mode needs APP_ENV set and not production"}
	}
	info, err := os.Lstat(marker)
	if err != nil || !info.Mode().IsRegular() {
		return nil, &ConfigError{Reason: "the replay marker isn't a regular file: " + marker}
	}
	raw, err := os.ReadFile(marker)
	if err != nil {
		return nil, &ConfigError{Reason: err.Error()}
	}
	var content struct {
		Token     string `json:"token"`
		Workspace string `json:"workspace"`
	}
	if err := json.Unmarshal(raw, &content); err != nil {
		return nil, &ConfigError{Reason: "the replay marker isn't JSON"}
	}
	if len(content.Token) != 64 || strings.Trim(content.Token, "0123456789abcdef") != "" {
		return nil, &ConfigError{Reason: "the replay marker's token isn't 64 hex digits"}
	}
	workdir, err := os.Lstat(filepath.Join(content.Workspace, ".cognate-diff-workdir"))
	if content.Workspace == "" || err != nil || !workdir.Mode().IsRegular() {
		return nil, &ConfigError{Reason: "the replay marker's workspace has no .cognate-diff-workdir"}
	}

	return &replayIntake{token: content.Token}, nil
}

// take checks a request's replay headers and removes them: no replay or bridge header at all is
// no replay; otherwise the peer must be loopback, with no forwarding header and the marker's token.
// The error is the refusal's reason (403 with X-Cognate-Replay-Diff-Error).
func (ri *replayIntake) take(r *http.Request, p peer) (*bridge.ForwardReplay, error) {
	ours := false
	for name := range r.Header {
		if replayHeader(name) {
			ours = true
		}
	}
	if !ours {
		return nil, nil
	}
	if p.unix || !p.addr.IsLoopback() {
		return nil, fmt.Errorf("the request did not come from a loopback address")
	}
	for _, name := range forwardingHeaders {
		if _, ok := r.Header[name]; ok {
			return nil, fmt.Errorf("the request carries a forwarding header (%s)", strings.ToLower(name))
		}
	}
	given := r.Header.Get(headerReplayToken)
	if given == "" || subtle.ConstantTimeCompare([]byte(given), []byte(ri.token)) != 1 {
		return nil, fmt.Errorf("the replay token is missing or wrong")
	}
	text := func(name string) (*string, error) {
		value := r.Header.Get(name)
		if value == "" {
			return nil, nil
		}
		if len(value) > maxReplayText {
			return nil, fmt.Errorf("%s is longer than %d bytes", name, maxReplayText)
		}

		return &value, nil
	}
	replay := &bridge.ForwardReplay{Token: given, Reconnect: r.Header.Get(headerReconnect) == "1"}
	var err error
	if replay.ActAs, err = text(headerActAs); err != nil {
		return nil, err
	}
	if replay.Now, err = text(headerNow); err != nil {
		return nil, err
	}
	if replay.Config, err = text(headerConfig); err != nil {
		return nil, err
	}
	if replay.HTTPFakes, err = text(headerHTTPFakes); err != nil {
		return nil, err
	}

	return replay, nil
}

// replayHeaders are a replay's headers again, for an upstream whose shim checks them.
func replayHeaders(header http.Header, replay *bridge.ForwardReplay) {
	header.Set(headerReplayToken, replay.Token)
	for name, value := range map[string]*string{
		headerActAs:     replay.ActAs,
		headerNow:       replay.Now,
		headerConfig:    replay.Config,
		headerHTTPFakes: replay.HTTPFakes,
	} {
		if value != nil {
			header.Set(name, *value)
		}
	}
	if replay.Reconnect {
		header.Set(headerReconnect, "1")
	}
}
