package connector

import (
	"bytes"
	"encoding/json"
	"io"
	"mime"
	"mime/multipart"
	"regexp"
	"strconv"
	"strings"
	"unicode/utf8"
)

// The method PHP's router uses for a POST (Symfony 7.4 Request::getMethod, with Laravel's
// Kernel turning the parameter override on): X-HTTP-Method-Override when it is set and not "0",
// otherwise the request bag's _method, otherwise the query's. Laravel's request bag is the JSON
// body for a request whose Content-Type names JSON (Request::createFromBase), and PHP's $_POST
// (urlencoded or multipart) otherwise. A string override must be letters only, uppercased
// (anything else is PHP's 400); a non-string one leaves POST.

// bodyKind is how PHP and Laravel read a POST's body into the request bag.
type bodyKind int

const (
	bodyNone bodyKind = iota
	bodyJSON
	bodyForm
	bodyMultipart
)

// kindOf reads the Content-Type: Laravel's isJson (contains "/json" or "+json", any case), else
// PHP's SAPI post readers (the type lowercased up to the first ';', ',' or space).
func kindOf(contentType string) bodyKind {
	lower := asciiLower(contentType)
	if strings.Contains(lower, "/json") || strings.Contains(lower, "+json") {
		return bodyJSON
	}
	cut := lower
	if i := strings.IndexAny(cut, "; ,"); i >= 0 {
		cut = cut[:i]
	}
	switch cut {
	case "application/x-www-form-urlencoded":
		return bodyForm
	case "multipart/form-data":
		return bodyMultipart
	}

	return bodyNone
}

// override returns the method PHP's router uses for a POST, or why it can't be known.
func (m *Matcher) override(in Request, query, path, host string) (string, string) {
	values := in.Header.Values("X-Http-Method-Override")
	if len(values) > 1 {
		return "", "more than one X-HTTP-Method-Override header (PHP joins them)"
	}
	if len(values) == 1 && values[0] != "" && values[0] != "0" {
		return validMethod(values[0])
	}

	contentTypes := in.Header.Values("Content-Type")
	if len(contentTypes) > 1 {
		return "", "more than one Content-Type header"
	}
	contentType := ""
	if len(contentTypes) == 1 {
		contentType = contentTypes[0]
	}
	kind := kindOf(contentType)
	if kind != bodyNone {
		if m.phpEitherWay(path, host, in.Secure) {
			return "", "every method this POST could be overridden to is PHP's"
		}
		if in.Body == nil {
			return "", "the body can't be read"
		}
		body, whole, err := in.Body.Peek(m.maxBody)
		if err != nil {
			return "", "the body couldn't be read: " + err.Error()
		}
		if !whole {
			return "", "the body is larger than the override limit, so its _method can't be read"
		}
		var value any
		var present bool
		var doubt string
		switch kind {
		case bodyJSON:
			value, present, doubt = jsonMethod(body)
		case bodyForm:
			value, present, doubt = formMethod(body, m.maxInputVars)
		case bodyMultipart:
			value, present, doubt = multipartMethod(body, contentType, m.maxInputVars)
		}
		if doubt != "" {
			return "", doubt
		}
		if present {
			text, ok := value.(string)
			if !ok {
				return "POST", ""
			}

			return validMethod(text)
		}
	}

	value, present, doubt := formMethod([]byte(query), m.maxInputVars)
	if doubt != "" {
		return "", doubt
	}
	if present {
		return validMethod(value.(string))
	}

	return "POST", ""
}

// validMethod is strtoupper and the letters-only check: anything else is PHP's 400.
func validMethod(method string) (string, string) {
	upper := asciiUpper(method)
	if strings.Trim(upper, "ABCDEFGHIJKLMNOPQRSTUVWXYZ") != "" {
		return "", "an override that isn't letters only (PHP refuses it)"
	}

	return upper, ""
}

// surrogate finds a \u escape of a UTF-16 surrogate, which PHP's json_decode refuses alone.
var surrogate = regexp.MustCompile(`\\u[dD][89a-fA-F]`)

// jsonMethod is Laravel's json()->all()['_method']: the top-level object's key, when the body is
// JSON PHP decodes (json_decode with depth 512; an empty body, an invalid one or a list has no
// _method).
func jsonMethod(body []byte) (any, bool, string) {
	trimmed := bytes.Trim(body, " \t\n\r\x00\x0B")
	if len(trimmed) == 0 || !utf8.Valid(body) {
		return nil, false, ""
	}
	if depth, err := jsonDepth(body); err != nil || depth > 512 {
		return nil, false, ""
	}
	decoder := json.NewDecoder(bytes.NewReader(body))
	decoder.UseNumber()
	var document any
	if err := decoder.Decode(&document); err != nil {
		return nil, false, ""
	}
	if _, err := decoder.Token(); err != io.EOF {
		return nil, false, ""
	}
	object, ok := document.(map[string]any)
	if !ok {
		return nil, false, ""
	}
	value, present := object["_method"]
	if !present {
		return nil, false, ""
	}
	if surrogate.Match(body) {
		return nil, false, "a JSON body with a \\u escape of a surrogate (PHP may refuse it)"
	}
	switch value.(type) {
	case map[string]any, []any:
		return nil, false, "a JSON _method that isn't a scalar (PHP's 400)"
	}

	return value, true, ""
}

// jsonDepth is the deepest nesting of arrays and objects.
func jsonDepth(body []byte) (int, error) {
	decoder := json.NewDecoder(bytes.NewReader(body))
	depth, deepest := 0, 0
	for {
		token, err := decoder.Token()
		if err == io.EOF {
			return deepest, nil
		}
		if err != nil {
			return 0, err
		}
		if delim, ok := token.(json.Delim); ok {
			switch delim {
			case '{', '[':
				depth++
				deepest = max(deepest, depth)
			default:
				depth--
			}
		}
	}
}

// formMethod is $_POST['_method'] (or $_GET's) of an urlencoded body (or a query): PHP's parser,
// splitting on "&", decoding "+" and "%XX", and naming each variable as php_register_variable
// does (leading spaces dropped, " " and "." as "_", an array from the first "["). The last
// plain _method wins; one that is an array, or a body with max_input_vars fields or more, is
// doubtful.
func formMethod(body []byte, maxInputVars int) (any, bool, string) {
	var value string
	present := false
	fields := 0
	for _, pair := range bytes.Split(body, []byte("&")) {
		if len(pair) == 0 {
			continue
		}
		fields++
		if fields >= maxInputVars {
			return nil, false, "max_input_vars fields or more (PHP drops the rest)"
		}
		name, raw, _ := bytes.Cut(pair, []byte("="))
		base, array := phpVariableName(urlDecode(name))
		if base != "_method" {
			continue
		}
		if array {
			return nil, false, "a _method that is an array (PHP's 400)"
		}
		value, present = string(urlDecode(raw)), true
	}
	if !present {
		return nil, false, ""
	}

	return value, true, ""
}

// multipartMethod is $_POST['_method'] of a multipart body. Go's parser and PHP's must read the
// part the same way: a part whose Content-Disposition mentions "method" with a backslash or an
// RFC 2231 parameter (which PHP doesn't read), or which Go can't parse, is doubtful.
func multipartMethod(body []byte, contentType string, maxInputVars int) (any, bool, string) {
	_, params, err := mime.ParseMediaType(contentType)
	if err != nil || params["boundary"] == "" {
		return nil, false, "a multipart Content-Type Go can't read"
	}
	reader := multipart.NewReader(bytes.NewReader(body), params["boundary"])
	var value string
	present := false
	parts := 0
	for {
		part, err := reader.NextRawPart()
		if err == io.EOF {
			break
		}
		if err != nil {
			return nil, false, "a multipart body Go can't read: " + err.Error()
		}
		parts++
		if parts >= maxInputVars {
			return nil, false, "max_input_vars parts or more"
		}
		// PHP names a part _method only when its name holds "_method" or ".method" (multipart
		// names aren't decoded, and leading spaces are dropped).
		raw := part.Header.Get("Content-Disposition")
		if !strings.Contains(raw, "_method") && !strings.Contains(raw, ".method") {
			continue
		}
		if strings.ContainsAny(raw, "\\*") {
			return nil, false, "a part naming a method field in a way PHP may read differently"
		}
		disposition, dparams, err := mime.ParseMediaType(raw)
		if err != nil || disposition != "form-data" {
			return nil, false, "a part naming a method field that Go can't read"
		}
		base, array := phpVariableName([]byte(dparams["name"]))
		if base != "_method" {
			continue
		}
		if _, file := dparams["filename"]; file {
			continue
		}
		if array {
			return nil, false, "a _method that is an array (PHP's 400)"
		}
		content, err := io.ReadAll(part)
		if err != nil {
			return nil, false, "a multipart part Go can't read"
		}
		value, present = string(content), true
	}
	if !present {
		return nil, false, ""
	}

	return value, true, ""
}

// phpVariableName is how php_register_variable names a variable: up to a NUL byte, leading
// spaces dropped, " " and "." turned into "_" up to the first "[", which starts an array.
func phpVariableName(name []byte) (string, bool) {
	if i := bytes.IndexByte(name, 0); i >= 0 {
		name = name[:i]
	}
	name = bytes.TrimLeft(name, " ")
	out := make([]byte, 0, len(name))
	for _, c := range name {
		switch c {
		case ' ', '.':
			out = append(out, '_')
		case '[':
			return string(out), true
		default:
			out = append(out, c)
		}
	}

	return string(out), false
}

// urlDecode is PHP's urldecode: "+" is a space and "%XX" a byte; any other "%" stays.
func urlDecode(s []byte) []byte {
	out := make([]byte, 0, len(s))
	for i := 0; i < len(s); i++ {
		switch {
		case s[i] == '+':
			out = append(out, ' ')
		case s[i] == '%' && i+2 < len(s) && isHexDigit(s[i+1]) && isHexDigit(s[i+2]):
			n, _ := strconv.ParseUint(string(s[i+1:i+3]), 16, 8)
			out = append(out, byte(n))
			i += 2
		default:
			out = append(out, s[i])
		}
	}

	return out
}

func isHexDigit(c byte) bool {
	return ('0' <= c && c <= '9') || ('a' <= c && c <= 'f') || ('A' <= c && c <= 'F')
}
