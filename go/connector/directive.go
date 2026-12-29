package connector

import (
	"encoding/base64"
	"encoding/json"
	"net/http"
	"strconv"
	"strings"

	"github.com/brf-tech/cognate-laravel/go/bridge"
)

// Directive is what an app tells the connector about routing, in X-Cognate-Directive (base64url
// of its JSON), signed in X-Cognate-Directive-Signature with the answering app's key, bound to
// the forward's nonce and the answer's status. Its keys are in sorted order.
type Directive struct {
	Code     string `json:"code,omitempty"`
	Expected string `json:"expected,omitempty"`
	Kind     string `json:"kind"`
	Matched  string `json:"matched,omitempty"`
	Reason   string `json:"reason,omitempty"`
	To       string `json:"to,omitempty"`
	V        int    `json:"v"`
}

// The directive kinds.
const (
	// KindReroute: the request is PHP's (reason flash_pending or input); answered with an empty
	// 409 before the app's handler ran, or after its first validation refused a form.
	KindReroute = "reroute"
	// KindError: the receiver refused the forward (code route_mismatch or table_unknown).
	KindError = "error"
)

// RouteHeader is a route ID as the X-Cognate-Route value: each byte of its UTF-8 that is `%`,
// below 0x20 or above 0x7e is written %XX (upper-case hex), every other byte stays. The generated
// apps write their own route the same way and compare the two as text.
func RouteHeader(id string) string {
	const hex = "0123456789ABCDEF"
	var b strings.Builder
	for i := 0; i < len(id); i++ {
		c := id[i]
		if c == '%' || c < 0x20 || c > 0x7e {
			b.WriteByte('%')
			b.WriteByte(hex[c>>4])
			b.WriteByte(hex[c&0x0f])

			continue
		}
		b.WriteByte(c)
	}

	return b.String()
}

// RouteMismatch is the X-Cognate-Directive value and its signature with which a generated app
// tells the connector it matched another route than the one named in X-Cognate-Route:
// `{"code":"route_mismatch","expected":...,"kind":"error","matched":...,"v":1}`, both texts always
// present ("" for a missing header or no route of the app's own), signed with the app's peer
// key for a 409, bound to nonce ("" when the request carried none).
func RouteMismatch(key bridge.SigningKey, nonce, expected, matched string) (string, string) {
	text := `{"code":"route_mismatch","expected":` + jsonText(expected) + `,"kind":"error","matched":` + jsonText(matched) + `,"v":1}`
	header := base64.RawURLEncoding.EncodeToString([]byte(text))

	return header, key.Sign(DirectivePayload(nonce, http.StatusConflict, header))
}

// jsonText is s as a JSON string, as the other implementations write it: no HTML escaping.
func jsonText(s string) string {
	var b strings.Builder
	encoder := json.NewEncoder(&b)
	encoder.SetEscapeHTML(false)
	_ = encoder.Encode(s)

	return strings.TrimSuffix(b.String(), "\n")
}

// DirectivePayload is what a directive's signature signs: the context, the forward's nonce, the
// status and the SHA-256 of the X-Cognate-Directive header's value, one per line.
func DirectivePayload(nonce string, status int, header string) string {
	return ContextDirective + "\n" + nonce + "\n" + strconv.Itoa(status) + "\n" + bridge.SHA256Hex([]byte(header))
}

// SignDirective returns a directive's header value and signature, for an answer of status to the
// forward with nonce.
func SignDirective(key bridge.SigningKey, nonce string, status int, directive Directive) (string, string, error) {
	encoded, err := json.Marshal(directive)
	if err != nil {
		return "", "", err
	}
	header := base64.RawURLEncoding.EncodeToString(encoded)

	return header, key.Sign(DirectivePayload(nonce, status, header)), nil
}

// directiveOf reads an answer's directive. None: (nil, nil). A directive that isn't signed by
// one of keys for this nonce and status, or doesn't decode, is an error: something forged it.
func directiveOf(header http.Header, keys []bridge.SigningKey, nonce string, status int) (*Directive, error) {
	values := header.Values(HeaderDirective)
	signatures := header.Values(HeaderDirectiveSignature)
	if len(values) == 0 && len(signatures) == 0 {
		return nil, nil
	}
	if len(values) != 1 || len(signatures) != 1 {
		return nil, errDirective("a directive with more or fewer than one value and one signature")
	}
	signed := false
	for _, key := range keys {
		if key.Verify(DirectivePayload(nonce, status, values[0]), signatures[0]) {
			signed = true
		}
	}
	if !signed {
		return nil, errDirective("a directive that isn't signed for this request")
	}
	raw, err := base64.RawURLEncoding.DecodeString(values[0])
	if err != nil {
		return nil, errDirective("a directive that isn't base64url")
	}
	var directive Directive
	if err := json.Unmarshal(raw, &directive); err != nil || directive.V != 1 {
		return nil, errDirective("a directive that isn't version 1 JSON")
	}

	return &directive, nil
}

type directiveError string

func (e directiveError) Error() string {
	return string(e)
}

func errDirective(reason string) error {
	return directiveError(reason)
}
