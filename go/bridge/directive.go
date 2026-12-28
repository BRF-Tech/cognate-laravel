package bridge

import (
	"encoding/base64"
	"net/http"
	"strconv"
)

// A generated app's directive to the connector (docs/connector.md, "Directives"): an
// empty answer whose X-Cognate-Directive tells the connector what to do instead, signed with the
// app's peer key and bound to the connector's nonce for the request. The connector checks it
// (go/connector's DirectivePayload); the shared vectors (php/tests/fixtures/connector-vectors.json,
// signing.directive.flash_reroute and input_reroute) pin both sides.
const (
	// HeaderCognateNonce is the connector's nonce for a request it sends an app.
	HeaderCognateNonce = "X-Cognate-Nonce"
	// HeaderCognateReplayable says the connector holds the request whole ("1"), so it can send
	// it to PHP instead.
	HeaderCognateReplayable = "X-Cognate-Replayable"
	// HeaderCognateDirective and HeaderCognateDirectiveSignature carry a directive.
	HeaderCognateDirective          = "X-Cognate-Directive"
	HeaderCognateDirectiveSignature = "X-Cognate-Directive-Signature"
	// ContextCognateDirective is what a directive's signature signs first.
	ContextCognateDirective = "cognate-connector/v1/directive"
	// RerouteStatus is the status of an answer that carries a reroute.
	RerouteStatus = http.StatusConflict
)

// flashReroute is the reroute that sends a request to PHP because PHP's session holds a flash
// for it, in the connector's canonical JSON (sorted keys).
const flashReroute = `{"kind":"reroute","reason":"flash_pending","to":"php","v":1}`

// inputReroute is the same for a request whose input only PHP can judge.
const inputReroute = `{"kind":"reroute","reason":"input","to":"php","v":1}`

// FlashRerouteDirective returns the X-Cognate-Directive value and its signature that send a
// request to PHP because PHP's session holds a flash for it (flash_pending): the answer to the
// connector's request nonce, of [RerouteStatus], signed with the peer key of audience (such as
// [AudienceGo]) derived from appKey. A nonce that isn't 32 lowercase hex digits is no request of
// the connector's: an error, and the app fails closed (as the Rust crate's
// cognate::protocol::flash_reroute_directive).
func FlashRerouteDirective(appKey, audience, nonce string) (string, string, error) {
	return rerouteDirective(appKey, audience, nonce, flashReroute)
}

// InputRerouteDirective is [FlashRerouteDirective] for a request whose input only PHP can judge
// (input).
func InputRerouteDirective(appKey, audience, nonce string) (string, string, error) {
	return rerouteDirective(appKey, audience, nonce, inputReroute)
}

func rerouteDirective(appKey, audience, nonce, json string) (string, string, error) {
	if !IsCognateNonce(nonce) {
		return "", "", &ConfigError{Reason: "X-Cognate-Nonce isn't 32 lowercase hex digits"}
	}
	key, err := PeerKey(appKey, audience)
	if err != nil {
		return "", "", err
	}
	header := base64.RawURLEncoding.EncodeToString([]byte(json))
	payload := ContextCognateDirective + "\n" + nonce + "\n" + strconv.Itoa(RerouteStatus) + "\n" + SHA256Hex([]byte(header))

	return header, key.Sign(payload), nil
}

// IsCognateNonce reports whether n can be the connector's nonce (X-Cognate-Nonce): 32 lowercase
// hex digits.
func IsCognateNonce(n string) bool {
	if len(n) != 32 {
		return false
	}
	for i := 0; i < len(n); i++ {
		if !(n[i] >= '0' && n[i] <= '9' || n[i] >= 'a' && n[i] <= 'f') {
			return false
		}
	}

	return true
}
