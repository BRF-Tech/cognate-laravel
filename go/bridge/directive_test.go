package bridge

import (
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
)

// connectorVectors reads the connector's shared vectors (php/tests/fixtures/connector-vectors.json
// of this repository, or of the checkout COGNATE_FIXTURES_DIR names): the file go/connector's, Cognate's
// PHP and Rust suites read, never a copy. Without either the test is skipped and says so.
func connectorVectors(t *testing.T) map[string]any {
	t.Helper()
	file := filepath.Join("php", "tests", "fixtures", "connector-vectors.json")
	dir := os.Getenv("COGNATE_FIXTURES_DIR")
	if dir == "" {
		dir = repositoryDir(file)
	}
	if dir == "" {
		t.Skip("no Cognate checkout: the shared vectors live in " + file)
	}
	raw, err := os.ReadFile(filepath.Join(dir, file))
	if err != nil {
		t.Fatalf("the connector's vectors: %v", err)
	}
	var decoded map[string]any
	if err := json.Unmarshal(raw, &decoded); err != nil {
		t.Fatalf("the connector's vectors aren't JSON: %v", err)
	}

	return decoded
}

// rerouteMatches: every entry of signing.directive's list name, for each peer audience, signs as
// listed; a nonce that isn't the connector's signs nothing.
func rerouteMatches(t *testing.T, name, json string, sign func(appKey, audience, nonce string) (string, string, error)) {
	t.Helper()
	v := connectorVectors(t)
	appKey := text(t, v, "signing/app_key")
	if got := text(t, v, "signing/directive/context"); got != ContextCognateDirective {
		t.Errorf("the directive context is %q", got)
	}
	list, ok := lookup(t, v, "signing/directive/"+name).([]any)
	if !ok || len(list) == 0 {
		t.Fatalf("no %s directives in the vectors", name)
	}
	audiences := map[string]int{}
	refused := 0
	for _, raw := range list {
		d, _ := raw.(map[string]any)
		field := func(k string) string {
			s, _ := d[k].(string)

			return s
		}
		audience, nonce := field("audience"), field("nonce")
		audiences[audience]++
		key, err := PeerKey(appKey, audience)
		if err != nil || key.Hex() != field("key") {
			t.Errorf("%s: the peer key %v", audience, err)
		}
		header, signature, err := sign(appKey, audience, nonce)
		if d["refused"] == true {
			refused++
			if err == nil || header != "" || signature != "" {
				t.Errorf("%s, nonce %q: signed %q %q, want nothing", audience, nonce, header, signature)
			}

			continue
		}
		if status, _ := d["status"].(float64); int(status) != RerouteStatus {
			t.Errorf("%s: status %v", audience, d["status"])
		}
		if field("json") != json {
			t.Errorf("%s: json %s", audience, field("json"))
		}
		if err != nil || header != field("header") || signature != field("signature") {
			t.Errorf("%s, nonce %q: %q %q %v; want %q %q", audience, nonce, header, signature, err, field("header"), field("signature"))
		}
	}
	if audiences[AudienceGo] < 2 || audiences[AudienceRust] < 1 || refused == 0 {
		t.Errorf("the list covers %v, %d refused", audiences, refused)
	}
}

func TestInputRerouteDirectiveMatchesTheVectors(t *testing.T) {
	rerouteMatches(t, "input_reroute", inputReroute, InputRerouteDirective)
}

func TestFlashRerouteDirectiveMatchesTheVectors(t *testing.T) {
	rerouteMatches(t, "flash_reroute", flashReroute, FlashRerouteDirective)
	v := connectorVectors(t)
	appKey := text(t, v, "signing/app_key")

	// Bound to the nonce and to the audience: another nonce or another audience signs something
	// else.
	nonce := text(t, v, "signing/nonce")
	_, own, _ := FlashRerouteDirective(appKey, AudienceGo, nonce)
	if _, other, _ := FlashRerouteDirective(appKey, AudienceGo, "0123456789abcdef0123456789abcdef"); other == own {
		t.Error("another nonce signs the same")
	}
	if _, other, _ := FlashRerouteDirective(appKey, AudienceRust, nonce); other == own {
		t.Error("another audience signs the same")
	}
	for _, n := range []string{"", "forged", "0123456789ABCDEF0123456789abcdef", "0123456789abcdef0123456789abcde", "0123456789abcdef0123456789abcdef0"} {
		if IsCognateNonce(n) {
			t.Errorf("%q is a connector nonce", n)
		}
	}
}
