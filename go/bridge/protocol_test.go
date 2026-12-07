package bridge

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// vectors reads the bridge's shared signing vectors (php/tests/fixtures/bridge-vectors.json of
// this repository, or of the checkout COGNATE_FIXTURES_DIR names): the file Cognate's PHP and Rust
// suites read, never a copy. Without either the test is skipped and says so.
func vectors(t *testing.T) map[string]any {
	t.Helper()
	dir := os.Getenv("COGNATE_FIXTURES_DIR")
	if dir == "" {
		dir = repositoryDir(filepath.Join("php", "tests", "fixtures", "bridge-vectors.json"))
	}
	if dir == "" {
		t.Skip("no Cognate checkout: the shared vectors live in php/tests/fixtures/bridge-vectors.json")
	}
	raw, err := os.ReadFile(filepath.Join(dir, "php", "tests", "fixtures", "bridge-vectors.json"))
	if err != nil {
		t.Fatalf("the shared vectors: %v", err)
	}
	var decoded map[string]any
	if err := json.Unmarshal(raw, &decoded); err != nil {
		t.Fatalf("the shared vectors aren't JSON: %v", err)
	}

	return decoded
}

// repositoryDir returns the nearest directory at or above the working directory that holds
// marker, or "" when there is none.
func repositoryDir(marker string) string {
	dir, err := os.Getwd()
	if err != nil {
		return ""
	}
	for {
		if _, err := os.Stat(filepath.Join(dir, marker)); err == nil {
			return dir
		}
		parent := filepath.Dir(dir)
		if parent == dir {
			return ""
		}
		dir = parent
	}
}

// text returns the string at a slash-separated path of the vectors.
func text(t *testing.T, vectors map[string]any, path string) string {
	t.Helper()
	value := lookup(t, vectors, path)
	s, ok := value.(string)
	if !ok {
		t.Fatalf("the shared vectors have no string at %s", path)
	}

	return s
}

func status(t *testing.T, vectors map[string]any, path string) int {
	t.Helper()
	value, ok := lookup(t, vectors, path).(float64)
	if !ok {
		t.Fatalf("the shared vectors have no status at %s", path)
	}

	return int(value)
}

func lookup(t *testing.T, vectors map[string]any, path string) any {
	t.Helper()
	var value any = vectors
	for key := range strings.SplitSeq(path, "/") {
		object, ok := value.(map[string]any)
		if !ok {
			t.Fatalf("the shared vectors have no object above %s", path)
		}
		value = object[key]
	}

	return value
}

func TestSignaturesMatchTheSharedVectors(t *testing.T) {
	v := vectors(t)
	key, err := DeriveKey(text(t, v, "app_key"))
	if err != nil {
		t.Fatal(err)
	}
	nonce, timestamp := text(t, v, "nonce"), text(t, v, "timestamp")

	if got := key.Hex(); got != text(t, v, "derived_key") {
		t.Errorf("derived key %s", got)
	}

	body := []byte(text(t, v, "request/body"))
	payload := RequestPayload(text(t, v, "request/method"), text(t, v, "request/endpoint"), timestamp, nonce, body)
	if want := "cognate-bridge/v1\nPOST\ncall\n" + timestamp + "\n" + nonce + "\n" + SHA256Hex(body); payload != want {
		t.Errorf("request payload %q, want %q", payload, want)
	}
	if got := key.Sign(payload); got != text(t, v, "request/signature") {
		t.Errorf("request signature %s", got)
	}
	if !key.Verify(payload, text(t, v, "request/signature")) {
		t.Error("the request signature doesn't verify")
	}

	response := ResponsePayload(nonce, status(t, v, "response/status"), []byte(text(t, v, "response/body")))
	if got := key.Sign(response); got != text(t, v, "response/signature") {
		t.Errorf("response signature %s", got)
	}
}

func TestForwardSignaturesMatchTheSharedVectors(t *testing.T) {
	v := vectors(t)
	key, _ := DeriveKey(text(t, v, "app_key"))
	nonce := text(t, v, "nonce")

	// The client's own envelope type, filled from the vector's JSON, must write the same text.
	var envelope forwardEnvelope
	if err := json.Unmarshal([]byte(text(t, v, "forward/envelope_json")), &envelope); err != nil {
		t.Fatal(err)
	}
	encoded, err := marshal(envelope)
	if err != nil {
		t.Fatal(err)
	}
	if string(encoded) != text(t, v, "forward/envelope_json") {
		t.Errorf("envelope JSON %s", encoded)
	}
	header := EncodeHeader(encoded)
	if header != text(t, v, "forward/envelope") {
		t.Errorf("envelope header %s", header)
	}

	payload := ForwardPayload(text(t, v, "forward/method"), text(t, v, "forward/target"), text(t, v, "timestamp"), nonce, header)
	if got := key.Sign(payload); got != text(t, v, "forward/signature") {
		t.Errorf("forward signature %s", got)
	}
	if got := key.Sign(ForwardResponsePayload(nonce, status(t, v, "forward_response/status"))); got != text(t, v, "forward_response/signature") {
		t.Errorf("forward response signature %s", got)
	}
}

func TestDownloadAndCallbackSignaturesMatchTheSharedVectors(t *testing.T) {
	v := vectors(t)
	key, _ := DeriveKey(text(t, v, "app_key"))
	nonce := text(t, v, "nonce")

	var meta struct {
		Length int    `json:"length"`
		Name   string `json:"name"`
		Type   string `json:"type"`
	}
	if err := json.Unmarshal([]byte(text(t, v, "download/meta_json")), &meta); err != nil {
		t.Fatal(err)
	}
	encoded, _ := marshal(meta)
	header := EncodeHeader(encoded)
	if header != text(t, v, "download/meta") {
		t.Errorf("download header %s", header)
	}
	bytes := []byte(text(t, v, "download/bytes"))
	if got := key.Sign(DownloadPayload(nonce, status(t, v, "download/status"), header, SHA256Hex(bytes))); got != text(t, v, "download/signature") {
		t.Errorf("download signature %s", got)
	}

	callback := CallbackPayload(text(t, v, "callback/endpoint"), text(t, v, "timestamp"), nonce, []byte(text(t, v, "callback/body")))
	if got := key.Sign(callback); got != text(t, v, "callback/signature") {
		t.Errorf("callback signature %s", got)
	}
	answer := CallbackResponsePayload(nonce, status(t, v, "callback_response/status"), []byte(text(t, v, "callback_response/body")))
	if got := key.Sign(answer); got != text(t, v, "callback_response/signature") {
		t.Errorf("callback answer signature %s", got)
	}
}

func TestPeerKeysAndSignaturesMatchTheSharedVectors(t *testing.T) {
	v := vectors(t)
	appKey, nonce, timestamp := text(t, v, "app_key"), text(t, v, "nonce"), text(t, v, "timestamp")
	contexts, ok := lookup(t, v, "peer/contexts").(map[string]any)
	if !ok || len(contexts) != 2 || contexts[AudienceGo] == nil || contexts[AudienceRust] == nil {
		t.Fatalf("the shared vectors' peer contexts: %v", contexts)
	}

	keys := map[string]bool{}
	for audience := range contexts {
		context := text(t, v, "peer/contexts/"+audience)
		if got, err := PeerContext(audience); err != nil || got != context {
			t.Errorf("%s: context %q, %v", audience, got, err)
		}
		key, err := PeerKey(appKey, audience)
		if err != nil {
			t.Fatal(err)
		}
		if got := key.Hex(); got != text(t, v, "peer/"+audience+"/key") {
			t.Errorf("%s: key %s", audience, got)
		}
		if derived, _ := DeriveKeyFor(appKey, context); derived.Hex() != key.Hex() {
			t.Errorf("%s: DeriveKeyFor differs from PeerKey", audience)
		}
		if key.Hex() == text(t, v, "derived_key") {
			t.Errorf("%s: the peer key is PHP's", audience)
		}
		keys[key.Hex()] = true

		signed := map[string]string{
			"request":          RequestPayload(text(t, v, "request/method"), text(t, v, "request/endpoint"), timestamp, nonce, []byte(text(t, v, "request/body"))),
			"response":         ResponsePayload(nonce, status(t, v, "response/status"), []byte(text(t, v, "response/body"))),
			"forward":          ForwardPayload(text(t, v, "forward/method"), text(t, v, "forward/target"), timestamp, nonce, text(t, v, "forward/envelope")),
			"forward_response": ForwardResponsePayload(nonce, status(t, v, "forward_response/status")),
			"call":             RequestPayload(text(t, v, "peer/call/method"), text(t, v, "peer/call/endpoint"), timestamp, nonce, []byte(text(t, v, "peer/call/body"))),
			"download":         DownloadPayload(nonce, status(t, v, "download/status"), text(t, v, "download/meta"), SHA256Hex([]byte(text(t, v, "download/bytes")))),
		}
		for name, payload := range signed {
			if got := key.Sign(payload); got != text(t, v, "peer/"+audience+"/"+name) {
				t.Errorf("%s %s: signature %s", audience, name, got)
			}
		}
	}
	if len(keys) != 2 {
		t.Error("the two audiences share a key")
	}
}

func TestAnAudienceIsAPlainName(t *testing.T) {
	if got, err := PeerContext("laravel-zig"); err != nil || got != "cognate-bridge/v1/peer/laravel-zig" {
		t.Errorf("laravel-zig: %q, %v", got, err)
	}
	for _, audience := range []string{"", "Laravel-Go", "laravel-go/x", "laravel go", "-go", "go-", "a--b", "9go", strings.Repeat("a", 65)} {
		if _, err := PeerContext(audience); err == nil {
			t.Errorf("%q was accepted as an audience", audience)
		}
		if _, err := PeerKey("secret", audience); err == nil {
			t.Errorf("%q has a peer key", audience)
		}
	}
}

func TestVerificationRejectsAnythingElse(t *testing.T) {
	key, _ := DeriveKey(testAppKey)
	other, _ := DeriveKey(otherAppKey)
	payload := RequestPayload("GET", "health", "1", "nonce-nonce-nonce", nil)
	signature := key.Sign(payload)

	for name, check := range map[string]bool{
		"the right one":        key.Verify(payload, signature),
		"another key":          !other.Verify(payload, signature),
		"another endpoint":     !key.Verify(strings.Replace(payload, "health", "schema", 1), signature),
		"a truncated one":      !key.Verify(payload, signature[:62]),
		"not hex":              !key.Verify(payload, "not hex"),
		"uppercase hex":        key.Verify(payload, strings.ToUpper(signature)),
		"an empty one":         !key.Verify(payload, ""),
		"the response context": !key.Verify(ResponsePayload("nonce-nonce-nonce", 200, nil), signature),
	} {
		if !check {
			t.Errorf("%s: wrong verdict", name)
		}
	}
}

func TestKeysAndNonces(t *testing.T) {
	if _, err := DeriveKey("a raw key works too"); err != nil {
		t.Error(err)
	}
	for _, bad := range []string{"", "base64:", "base64:!!!"} {
		if _, err := DeriveKey(bad); err == nil {
			t.Errorf("%q: no error", bad)
		}
	}
	key, _ := DeriveKey("secret")
	for _, shown := range []string{fmt.Sprint(key), fmt.Sprintf("%v %+v %#v %s", key, key, key, key)} {
		if strings.Contains(shown, key.Hex()) || !strings.Contains(shown, "redacted") {
			t.Errorf("the key shows: %s", shown)
		}
	}

	a, b := NewNonce(), NewNonce()
	if len(a) != 32 || a == b || strings.Trim(a, "0123456789abcdef") != "" {
		t.Errorf("nonces %s %s", a, b)
	}
}
