package bridge

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"slices"
	"strconv"
	"unicode/utf8"
)

// SchemaDigest returns a schema document's digest as every side of the bridge computes it
// (Cognate docs/bridge.md, "Schema"): "sha256:" and the SHA-256 of the canonical JSON of the
// document without its "digest" key and without any "description" key, at any depth.
func SchemaDigest(schema []byte) (string, error) {
	document, err := decodeJSON(schema)
	if err != nil {
		return "", err
	}
	object, ok := document.(map[string]any)
	if !ok {
		return "", fmt.Errorf("the schema isn't a JSON object")
	}
	delete(object, "digest")
	canonical := canonicalJSON(stripDescriptions(object))
	sum := sha256.Sum256(canonical)

	return "sha256:" + hex.EncodeToString(sum[:]), nil
}

// DecodeJSON decodes one JSON value as the canonical form needs it: numbers kept as their text
// ([json.Number]), anything after the value refused.
func DecodeJSON(raw []byte) (any, error) {
	return decodeJSON(raw)
}

// CanonicalJSON writes a value [DecodeJSON] gave as the bridge's canonical JSON: the same bytes
// as Cognate's Canonical::encode and cognate_bridge_gen::canonical_json (see canonicalJSON).
func CanonicalJSON(value any) []byte {
	return canonicalJSON(value)
}

// decodeJSON decodes one JSON value, keeping numbers as their text ([json.Number]), and refuses
// anything after it.
func decodeJSON(raw []byte) (any, error) {
	decoder := json.NewDecoder(bytes.NewReader(raw))
	decoder.UseNumber()
	var value any
	if err := decoder.Decode(&value); err != nil {
		return nil, err
	}
	if decoder.More() {
		return nil, fmt.Errorf("more than one JSON value")
	}
	if _, err := decoder.Token(); err == nil {
		return nil, fmt.Errorf("more than one JSON value")
	}

	return value, nil
}

func stripDescriptions(value any) any {
	switch value := value.(type) {
	case map[string]any:
		stripped := make(map[string]any, len(value))
		for key, item := range value {
			if key != "description" {
				stripped[key] = stripDescriptions(item)
			}
		}

		return stripped
	case []any:
		stripped := make([]any, len(value))
		for i, item := range value {
			stripped[i] = stripDescriptions(item)
		}

		return stripped
	}

	return value
}

// canonicalJSON writes value (as decodeJSON gives it) as canonical JSON: object keys sorted
// bytewise, no whitespace, numbers as written, strings escaped as Rust's serde_json and PHP's
// Canonical write them ('"', '\' and control characters only; "/" and non-ASCII as they are).
// The same bytes as Cognate's Canonical::encode and cognate_bridge_gen::canonical_json.
func canonicalJSON(value any) []byte {
	var out bytes.Buffer
	writeCanonical(&out, value)

	return out.Bytes()
}

func writeCanonical(out *bytes.Buffer, value any) {
	switch value := value.(type) {
	case map[string]any:
		keys := make([]string, 0, len(value))
		for key := range value {
			keys = append(keys, key)
		}
		slices.Sort(keys)
		out.WriteByte('{')
		for i, key := range keys {
			if i > 0 {
				out.WriteByte(',')
			}
			writeString(out, key)
			out.WriteByte(':')
			writeCanonical(out, value[key])
		}
		out.WriteByte('}')
	case []any:
		out.WriteByte('[')
		for i, item := range value {
			if i > 0 {
				out.WriteByte(',')
			}
			writeCanonical(out, item)
		}
		out.WriteByte(']')
	case string:
		writeString(out, value)
	case json.Number:
		out.WriteString(value.String())
	case bool:
		out.WriteString(strconv.FormatBool(value))
	case nil:
		out.WriteString("null")
	default:
		out.WriteString("null")
	}
}

func writeString(out *bytes.Buffer, text string) {
	out.WriteByte('"')
	for i := 0; i < len(text); {
		r, size := utf8.DecodeRuneInString(text[i:])
		switch {
		case r == '"':
			out.WriteString(`\"`)
		case r == '\\':
			out.WriteString(`\\`)
		case r == '\n':
			out.WriteString(`\n`)
		case r == '\r':
			out.WriteString(`\r`)
		case r == '\t':
			out.WriteString(`\t`)
		case r == '\b':
			out.WriteString(`\b`)
		case r == '\f':
			out.WriteString(`\f`)
		case r < 0x20:
			fmt.Fprintf(out, `\u%04x`, r)
		default:
			out.WriteString(text[i : i+size])
		}
		i += size
	}
	out.WriteByte('"')
}
