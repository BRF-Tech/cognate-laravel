package bridge

import (
	"bytes"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"strconv"
	"strings"
)

// The protocol and its signing contexts (Phrust docs/bridge.md, "Signing"). Each kind of
// signature has its own context string, so a signature of one kind is useless as another.
const (
	// Protocol is the protocol name and major version the health endpoint reports.
	Protocol = "phrust.bridge/1"

	// ContextRequest signs requests, and is the input of the key derivation.
	ContextRequest = "phrust-bridge/v1"
	// ContextResponse signs PHP's answers to verified requests.
	ContextResponse = "phrust-bridge/v1/response"
	// ContextForward signs forwarded requests, whose body is streamed.
	ContextForward = "phrust-bridge/v1/forward"
	// ContextForwardResponse signs PHP's answers to forwarded requests.
	ContextForwardResponse = "phrust-bridge/v1/forward-response"
	// ContextDownload signs a call's binary result (a PHP Download).
	ContextDownload = "phrust-bridge/v1/download"
	// ContextCallback signs a PHP to app callback.
	ContextCallback = "phrust-bridge/v1/callback"
	// ContextCallbackResponse signs the app's answer to a callback.
	ContextCallbackResponse = "phrust-bridge/v1/callback-response"
)

// The protocol's headers (Phrust docs/bridge.md, "Signing").
const (
	HeaderTimestamp       = "X-Phrust-Timestamp"
	HeaderNonce           = "X-Phrust-Nonce"
	HeaderSignature       = "X-Phrust-Signature"
	HeaderSchema          = "X-Phrust-Schema"
	HeaderIdempotencyKey  = "Idempotency-Key"
	HeaderReplayed        = "Idempotent-Replayed"
	HeaderForward         = "X-Phrust-Forward"
	HeaderDownload        = "X-Phrust-Download"
	HeaderCallbackID      = "X-Phrust-Callback-Id"
	headerPrefixLowercase = "x-phrust-"
)

// A SigningKey is the bridge's 32-byte key, derived from APP_KEY. Its String and GoString
// never show the key.
type SigningKey struct {
	key [32]byte
}

// DeriveKey derives the bridge's signing key from an APP_KEY value: HMAC-SHA256 of
// "phrust-bridge/v1" under the key's bytes, which are the base64 decoding after a "base64:"
// prefix and the raw string otherwise.
func DeriveKey(appKey string) (SigningKey, error) {
	raw := []byte(appKey)
	if encoded, ok := strings.CutPrefix(appKey, "base64:"); ok {
		decoded, err := base64.StdEncoding.DecodeString(encoded)
		if err != nil {
			return SigningKey{}, &ConfigError{Reason: "APP_KEY has a base64: prefix but isn't valid base64"}
		}
		raw = decoded
	}
	if len(raw) == 0 {
		return SigningKey{}, &ConfigError{Reason: "the bridge needs APP_KEY to sign requests"}
	}

	var key SigningKey
	copy(key.key[:], mac(raw, []byte(ContextRequest)))

	return key, nil
}

// Hex returns the key as lowercase hex, for test vectors only.
func (k SigningKey) Hex() string {
	return hex.EncodeToString(k.key[:])
}

// String hides the key.
func (k SigningKey) String() string {
	return "bridge.SigningKey([redacted])"
}

// GoString hides the key.
func (k SigningKey) GoString() string {
	return k.String()
}

// Sign returns the lowercase hex HMAC-SHA256 of payload.
func (k SigningKey) Sign(payload string) string {
	return hex.EncodeToString(mac(k.key[:], []byte(payload)))
}

// Verify reports whether signature (hex) is payload's signature, compared in constant time.
func (k SigningKey) Verify(payload, signature string) bool {
	decoded, err := hex.DecodeString(signature)
	if err != nil {
		return false
	}

	return hmac.Equal(mac(k.key[:], []byte(payload)), decoded)
}

func mac(key, message []byte) []byte {
	h := hmac.New(sha256.New, key)
	h.Write(message)

	return h.Sum(nil)
}

// SHA256Hex returns the lowercase hex SHA-256 of b.
func SHA256Hex(b []byte) string {
	sum := sha256.Sum256(b)

	return hex.EncodeToString(sum[:])
}

// RequestPayload is what a request signs: the context, the method in uppercase, the endpoint
// (the path after the bridge's prefix, such as "call" or "auth/user"), the timestamp, the
// nonce and the body's SHA-256, one per line.
func RequestPayload(method, endpoint, timestamp, nonce string, body []byte) string {
	return lines(ContextRequest, strings.ToUpper(method), endpoint, timestamp, nonce, SHA256Hex(body))
}

// ResponsePayload is what PHP signs on its answer: the context, the request's nonce, the
// status and the body's SHA-256.
func ResponsePayload(nonce string, status int, body []byte) string {
	return lines(ContextResponse, nonce, strconv.Itoa(status), SHA256Hex(body))
}

// ForwardPayload is what a forwarded request signs: the context, the method in uppercase, the
// target (the path and query as the browser sent them), the timestamp, the nonce and the
// SHA-256 of the X-Phrust-Forward header's value. The body is streamed, so it isn't signed:
// its length is in the envelope.
func ForwardPayload(method, target, timestamp, nonce, envelope string) string {
	return lines(ContextForward, strings.ToUpper(method), target, timestamp, nonce, SHA256Hex([]byte(envelope)))
}

// ForwardResponsePayload is what PHP signs on a forwarded request's answer: the context, the
// request's nonce and the status. The body is streamed to the browser as PHP writes it.
func ForwardResponsePayload(nonce string, status int) string {
	return lines(ContextForwardResponse, nonce, strconv.Itoa(status))
}

// DownloadPayload is what PHP signs on a binary result: the context, the request's nonce, the
// status, the SHA-256 of the X-Phrust-Download header's value and the bytes' SHA-256 (hex).
func DownloadPayload(nonce string, status int, meta, bodySHA256 string) string {
	return lines(ContextDownload, nonce, strconv.Itoa(status), SHA256Hex([]byte(meta)), bodySHA256)
}

// CallbackPayload is what a callback from PHP signs: like a request, under the callback
// context, with "callback/<name>" as the endpoint and POST as the method.
func CallbackPayload(endpoint, timestamp, nonce string, body []byte) string {
	return lines(ContextCallback, "POST", endpoint, timestamp, nonce, SHA256Hex(body))
}

// CallbackResponsePayload is what the app signs on its answer to a callback: the context, the
// callback's nonce, the status and the body's SHA-256.
func CallbackResponsePayload(nonce string, status int, body []byte) string {
	return lines(ContextCallbackResponse, nonce, strconv.Itoa(status), SHA256Hex(body))
}

func lines(parts ...string) string {
	return strings.Join(parts, "\n")
}

// EncodeHeader encodes a JSON text for the X-Phrust-Forward and X-Phrust-Download headers:
// base64url without padding. The signature covers the header's bytes, so the JSON's key order
// is the sender's to choose.
func EncodeHeader(text []byte) string {
	return base64.RawURLEncoding.EncodeToString(text)
}

// NewNonce returns a fresh nonce: 16 random bytes as 32 hex characters.
func NewNonce() string {
	var b [16]byte
	rand.Read(b[:])

	return hex.EncodeToString(b[:])
}

// marshal encodes v as compact JSON without HTML escaping, as PHP's and Rust's encoders write
// it: the bytes are what gets signed.
func marshal(v any) ([]byte, error) {
	var buf bytes.Buffer
	enc := json.NewEncoder(&buf)
	enc.SetEscapeHTML(false)
	if err := enc.Encode(v); err != nil {
		return nil, err
	}

	return bytes.TrimSuffix(buf.Bytes(), []byte("\n")), nil
}
