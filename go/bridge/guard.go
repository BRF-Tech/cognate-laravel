package bridge

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"log/slog"
	"net/http"
	"net/url"
	"os"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"unicode/utf8"

	"github.com/brf-tech/cognate-laravel/go/routematch"
	"golang.org/x/net/http/httpguts"
)

// ForwardGuard is applied only to requests bound for PHP. The zero value enables
// the guard. Grants use METHOD /path or METHOD domain/path, with whole segments.
type ForwardGuard struct {
	Disabled    bool
	FormMaxBody int64
	// Policy is the path of a permission list to use in the place of Embedded.
	Policy string
	// Embedded is the permission list a generated app was built with, as JSON
	// (cognate/forward-guard.json).
	Embedded              string
	JSONDepth             int
	Headers, Raw, Uploads []string

	// The generated list: route IDs, and the router's patterns for a request no route is named for.
	rawIDs, uploadIDs []string
	routes            *routematch.Routes
	entries           []guardRoute
	// missing: there is no list of any kind, so files and raw bodies pass on every route.
	missing bool
}

type guardRoute struct {
	ID        string
	Methods   []string
	Scheme    string
	Regex     string
	HostRegex string `json:"host_regex"`
	Approx    bool
}

// permits reports whether the route a request is for is one of ids, or is granted by the settings.
// route is the signed table's decision, or the generated app's. Without one the router's patterns
// decide: a route whose pattern is only an approximation doesn't settle it, so the ones after it
// count as well. A form sent as a POST can name another method (_method), so the routes of those
// methods count too.
func (g ForwardGuard) permits(ids, grants []string, route, method, host, path, rawPath string, secure bool) bool {
	methods := []string{method}
	if method == http.MethodPost {
		methods = append(methods, http.MethodPut, http.MethodPatch, http.MethodDelete)
	}
	for _, m := range methods {
		if granted(grants, m, host, path) {
			return true
		}
	}
	if route != "" {
		return slices.Contains(ids, route)
	}
	normal, ok := routematch.Normalize(rawPath)
	if g.routes == nil || !ok {
		return false
	}
	host = strings.ToLower(strings.TrimSpace(host))
	if at := strings.LastIndexByte(host, ':'); at >= 0 && at+1 < len(host) && strings.Trim(host[at+1:], "0123456789") == "" {
		host = host[:at]
	}
	for _, m := range methods {
		for i := range g.routes.Matching(m, normal, host, secure) {
			if slices.Contains(ids, g.entries[i].ID) {
				return true
			}
			if !g.entries[i].Approx {
				break
			}
		}
	}

	return false
}

// ReadSettings adds the same guard settings to a bridge or a connector.
func (g *ForwardGuard) ReadSettings(get func(string) (string, bool)) {
	value := func(s string) string { v, _ := get("COGNATE_BRIDGE_FORWARD_" + s); return strings.TrimSpace(v) }
	g.Policy = value("POLICY")
	if v, e := strconv.ParseBool(value("GUARD")); e == nil {
		g.Disabled = !v
	}
	if v, e := strconv.ParseInt(value("FORM_MAX_BODY"), 10, 64); e == nil && v > 0 {
		g.FormMaxBody = v
	}
	if v, e := strconv.Atoi(value("JSON_DEPTH")); e == nil && v > 0 {
		g.JSONDepth = v
	}
	for name, to := range map[string]*[]string{"HEADERS": &g.Headers, "RAW": &g.Raw, "UPLOADS": &g.Uploads} {
		for part := range strings.SplitSeq(value(name), ",") {
			if part = strings.TrimSpace(part); part != "" {
				*to = append(*to, part)
			}
		}
	}
}

var missingPolicy sync.Once

// warnMissing says once, when the app starts, that there is no permission list.
func (g ForwardGuard) warnMissing() {
	if g.missing {
		missingPolicy.Do(func() {
			slog.Warn("cognate: no list says which PHP routes take files or raw bodies, so every forwarded route may. Run cognate-facts and generate again, or set COGNATE_BRIDGE_FORWARD_UPLOADS and COGNATE_BRIDGE_FORWARD_RAW.")
		})
	}
}

// load reads the permission list. Without one, an app that worked before the check keeps its
// uploads: files and raw bodies pass on every route. A path that is set must be readable.
func (g *ForwardGuard) load(appKey string) error {
	if g.Disabled {
		return nil
	}
	data := []byte(g.Embedded)
	if g.Policy != "" {
		read, err := os.ReadFile(g.Policy)
		if err != nil {
			return &ConfigError{Reason: "the permission list COGNATE_BRIDGE_FORWARD_POLICY names can't be read: " + err.Error()}
		}
		data = read
	} else if g.Embedded == "" {
		g.missing = g.Raw == nil && g.Uploads == nil

		return nil
	}
	var policy struct {
		Headers, Raw, Uploads []string
		Routes                []guardRoute
	}
	if err := json.Unmarshal(data, &policy); err != nil {
		return &ConfigError{Reason: "the permission list for PHP: " + err.Error()}
	}
	routes := make([]routematch.Route, len(policy.Routes))
	for i, r := range policy.Routes {
		if r.ID == "" || r.Regex == "" {
			return &ConfigError{Reason: "invalid forward route pattern"}
		}
		routes[i] = routematch.Route{Methods: r.Methods, Regex: Keyed(r.Regex, appKey), HostRegex: r.HostRegex, Scheme: r.Scheme}
	}
	compiled, err := routematch.Compile(routes)
	if err != nil {
		return &ConfigError{Reason: "invalid forward route pattern"}
	}
	g.routes, g.entries = compiled, policy.Routes
	g.Headers = slices.Concat(g.Headers, policy.Headers)
	g.rawIDs = policy.Raw
	g.uploadIDs = policy.Uploads
	return nil
}

func granted(grants []string, method, host, path string) bool {
	for _, grant := range grants {
		verb, target, ok := strings.Cut(grant, " ")
		if !ok || verb != method {
			continue
		}
		domain, pattern, ok := strings.Cut(target, "/")
		if !ok || (domain != "" && !strings.EqualFold(domain, host)) {
			continue
		}
		// A route's path and the same path with a slash at the end are one route.
		got := strings.Split(strings.Trim(path, "/"), "/")
		want := strings.Split(strings.Trim(pattern, "/"), "/")
		if len(got) != len(want) {
			continue
		}
		matches := true
		for i, s := range want {
			if s != got[i] && !(strings.HasPrefix(s, "{") && strings.HasSuffix(s, "}") && got[i] != "") {
				matches = false
				break
			}
		}
		if matches {
			return true
		}
	}
	return false
}

var browserFields = strings.Fields(`accept accept-encoding accept-language authorization cache-control content-type cookie dnt origin pragma referer user-agent if-match if-modified-since if-none-match if-range if-unmodified-since range sec-fetch-dest sec-fetch-mode sec-fetch-site sec-fetch-user sec-ch-ua sec-ch-ua-mobile sec-ch-ua-platform access-control-request-headers access-control-request-method x-requested-with x-csrf-token x-xsrf-token x-http-method-override x-socket-id x-livewire x-livewire-navigate x-inertia x-inertia-version x-inertia-partial-component x-inertia-partial-data x-inertia-partial-except x-inertia-reset x-inertia-error-bag x-inertia-infinite-scroll-merge-intent purpose last-event-id`)

func reject(status int, rule string) error { return &RefusedError{Status: status, Reason: rule} }

// A bounded cache prevents a client from growing the process with new names.
var unknownFields struct {
	sync.Mutex
	seen map[string]bool
}

func unknownField(name string) {
	unknownFields.Lock()
	defer unknownFields.Unlock()
	if unknownFields.seen == nil {
		unknownFields.seen = map[string]bool{}
	}
	if len(unknownFields.seen) < 1024 && !unknownFields.seen[name] {
		unknownFields.seen[name] = true
		slog.Warn("forward header dropped", "name", name)
	}
}

// methods are the ones every PHP app knows. A route list adds the ones its routes name.
var methods = []string{"GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"}

// single are the headers that have one value. A web server in front of PHP refuses some of them given
// twice.
var single = []string{
	"Host", "Content-Length", "Content-Type", "Content-Encoding", "Authorization", "If-Modified-Since", "If-Range",
	"If-Unmodified-Since", "Origin", "Range", "Referer", "User-Agent",
}

// checkMethod refuses a method PHP has no route for. A web server in front of PHP can refuse it by
// itself, with an answer the bridge can't verify.
func (g ForwardGuard) checkMethod(method string) error {
	if g.Disabled || slices.Contains(methods, method) ||
		slices.ContainsFunc(g.entries, func(r guardRoute) bool { return slices.Contains(r.Methods, method) }) {
		return nil
	}

	return reject(405, "method")
}

// clientHost is the host PHP accepts in the envelope (ForwardedRequests::envelope()): a host name or a
// bracketed IPv6 address, with an optional port.
var clientHost = regexp.MustCompile(`^(?:[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)*|\[[0-9A-Fa-f:.]+\])(?::[0-9]{1,5})?$`)

// hostField is what a Host field may be. The proxy in front may name an upstream ("php_app") in it,
// and the client's host elsewhere.
var hostField = regexp.MustCompile(`^[A-Za-z0-9._:\[\]-]*$`)

func (g ForwardGuard) fields(r *http.Request, host string) (http.Header, error) {
	if len(r.Host) > 8192 || !hostField.MatchString(r.Host) || !clientHost.MatchString(host) {
		return nil, reject(400, "host")
	}
	h := http.Header{}
	for name, values := range r.Header {
		if len(name) > 128 || !httpguts.ValidHeaderFieldName(name) {
			return nil, reject(400, "header_name")
		}
		for _, v := range values {
			if len(v) > 8192 || !httpguts.ValidHeaderFieldValue(v) || strings.Contains(v, "\t") {
				return nil, reject(400, "header_value")
			}
			h.Add(name, v)
		}
	}
	for _, name := range single {
		if len(h.Values(name)) > 1 {
			return nil, reject(400, "duplicate_header")
		}
	}
	// net/http's server answers 501 to any other coding before a handler runs.
	for i, coding := range slices.Concat(r.TransferEncoding, h.Values("Transfer-Encoding")) {
		if i > 0 || !strings.EqualFold(strings.TrimSpace(coding), "chunked") {
			return nil, reject(501, "transfer_encoding")
		}
	}
	if lengths := h.Values("Content-Length"); len(lengths) > 0 {
		n, e := strconv.ParseUint(lengths[0], 10, 63)
		if e != nil || len(r.TransferEncoding) > 0 || len(h.Values("Transfer-Encoding")) != 0 || int64(n) != r.ContentLength {
			return nil, reject(400, "length")
		}
	}
	listed := connectionListed(h)
	for _, n := range []string{"Content-Type", "Content-Length", "Content-Encoding"} {
		if listed[n] {
			return nil, reject(400, "connection_framing")
		}
	}
	out := RequestHeaders(h)
	for name := range out {
		lower := strings.ToLower(name)
		if strings.HasPrefix(lower, "x-forwarded-") || strings.ContainsAny(lower, "_.") {
			delete(out, name)
			continue
		}
		if !slices.Contains(browserFields, lower) && !slices.ContainsFunc(g.Headers, func(v string) bool { return strings.EqualFold(v, name) }) {
			unknownField(lower)
			delete(out, name)
		}
	}
	// Lists, which a web server in front of PHP may take in one field only.
	for _, name := range []string{"If-Match", "If-None-Match"} {
		if values := out.Values(name); len(values) > 1 {
			out.Set(name, strings.Join(values, ", "))
		}
	}
	return out, nil
}

// Check syntax without decoding numbers to floats or repairing invalid Unicode.
func validJSON(b []byte, depth int) bool {
	if !utf8.Valid(b) || !json.Valid(b) {
		return false
	}
	quoted := false
	for i := 0; i < len(b); i++ {
		switch b[i] {
		case '"':
			quoted = !quoted
		case '\\':
			i++
			if b[i] == 'u' {
				v, _ := strconv.ParseUint(string(b[i+1:i+5]), 16, 16)
				i += 4
				if v >= 0xdc00 && v <= 0xdfff {
					return false
				}
				if v >= 0xd800 && v <= 0xdbff {
					if i+6 >= len(b) || string(b[i+1:i+3]) != "\\u" {
						return false
					}
					next, err := strconv.ParseUint(string(b[i+3:i+7]), 16, 16)
					if err != nil || next < 0xdc00 || next > 0xdfff {
						return false
					}
					i += 6
				}
			}
		case '[', '{':
			if !quoted {
				depth--
				if depth < 0 {
					return false
				}
			}
		case ']', '}':
			if !quoted {
				depth++
			}
		}
	}
	return true
}

func (c *Client) checkedForward(ctx context.Context, r *http.Request, client ClientInfo, path, route string) (http.Header, io.ReadCloser, *int64, error) {
	g := c.cfg.ForwardGuard
	if g.Disabled {
		body, n, err := c.forwardBody(r)
		return RequestHeaders(r.Header), body, n, err
	}
	if !utf8.ValidString(path) || strings.ContainsRune(path, 0) || strings.HasSuffix(strings.ToLower(path), ".php") {
		return nil, nil, nil, reject(400, "path")
	}
	fields, err := g.fields(r, client.Host)
	if err != nil {
		return nil, nil, nil, err
	}
	copy := r.WithContext(ctx)
	copy.Header = fields.Clone()
	if v := r.Header.Get("Content-Encoding"); v != "" {
		copy.Header.Set("Content-Encoding", v)
	}
	if v := r.Header.Get("Content-Length"); v != "" {
		copy.Header.Set("Content-Length", v)
	}
	permits := func(ids, grants []string) bool {
		return g.permits(ids, grants, route, r.Method, client.Host, path, r.URL.EscapedPath(), client.Secure)
	}
	body, n, err := c.checkedBody(ctx, copy, permits)
	return fields, body, n, err
}

func (c *Client) checkedBody(ctx context.Context, r *http.Request, permits func(ids, grants []string) bool) (io.ReadCloser, *int64, error) {
	g := c.cfg.ForwardGuard
	cap := c.cfg.ForwardMaxBody
	if g.FormMaxBody <= 0 {
		g.FormMaxBody = 2 << 20
	}
	if g.JSONDepth <= 0 {
		g.JSONDepth = 64
	}
	tooLarge := reject(413, "body_limit")
	if r.ContentLength > cap {
		return nil, nil, tooLarge
	}
	input := r.Body
	if input == nil {
		input = http.NoBody
	}
	media, params, typed := mediaType(r.Header.Get("Content-Type"))
	jsonBody := media == "application/json" || strings.HasPrefix(media, "application/") && strings.HasSuffix(media, "+json")
	form := media == "application/x-www-form-urlencoded"
	multi := media == "multipart/form-data"
	raw := permits(g.rawIDs, g.Raw)
	if (jsonBody || form) && !raw {
		cap = min(cap, g.FormMaxBody)
	}
	if r.ContentLength > cap {
		return nil, nil, tooLarge
	}
	// Check for an empty stream even with unknown length.
	var first [1]byte
	n, err := io.ReadFull(input, first[:])
	if n == 0 && err == io.EOF {
		if r.ContentLength > 0 {
			return nil, nil, reject(400, "length")
		}
		if r.ContentLength < 0 || len(r.Header.Values("Content-Length")) != 0 {
			return http.NoBody, new(int64), nil
		}
		return http.NoBody, nil, nil
	}
	if err != nil {
		return nil, nil, readFailure(err)
	}
	if r.Method == "GET" || r.Method == "HEAD" || r.Method == "OPTIONS" || r.Method == "TRACE" {
		return nil, nil, reject(400, "method_body")
	}
	if enc := r.Header.Get("Content-Encoding"); enc != "" && !strings.EqualFold(enc, "identity") {
		return nil, nil, reject(415, "content_encoding")
	}
	if !typed {
		return nil, nil, reject(400, "media_parameters")
	}
	if charset, named := params["charset"]; (jsonBody || form) && named && !strings.EqualFold(charset, "utf-8") {
		return nil, nil, reject(415, "charset")
	}
	src := io.MultiReader(bytes.NewReader(first[:]), input)
	if multi {
		allowed := g.missing || permits(g.uploadIDs, g.Uploads)
		return spool(ctx, src, r.ContentLength, cap, g.FormMaxBody, boundaryOf(r.Header.Get("Content-Type"), params), allowed)
	}
	if !jsonBody && !form && !g.missing && !raw {
		if r.ContentLength < 0 {
			if _, e := io.CopyN(io.Discard, src, cap+1); e == nil {
				return nil, nil, tooLarge
			} else if e != io.EOF {
				return nil, nil, readFailure(e)
			}
		}
		return nil, nil, reject(415, "media_type")
	}
	data, err := io.ReadAll(io.LimitReader(src, cap+1))
	if err != nil {
		return nil, nil, readFailure(err)
	}
	size := int64(len(data))
	if size > cap {
		return nil, nil, tooLarge
	}
	if r.ContentLength >= 0 && size != r.ContentLength {
		return nil, nil, reject(400, "length")
	}
	if jsonBody && !validJSON(data, g.JSONDepth) {
		return nil, nil, reject(400, "json")
	}
	if form {
		value, e := url.QueryUnescape(string(data))
		if e != nil || !utf8.ValidString(value) || strings.ContainsRune(value, 0) {
			return nil, nil, reject(400, "form")
		}
	}
	return io.NopCloser(bytes.NewReader(data)), &size, nil
}

func readFailure(err error) error {
	if _, ok := errors.AsType[*http.MaxBytesError](err); ok {
		return reject(413, "body_limit")
	}
	return reject(400, "body_read")
}

type spoolFile struct {
	*os.File
	once sync.Once
}

func (f *spoolFile) Close() error {
	var err error
	f.once.Do(func() {
		err = f.File.Close()
		if e := os.Remove(f.Name()); err == nil {
			err = e
		}
	})
	return err
}

// The caller already holds a forward permit. No file exceeds maxBody.
func spool(ctx context.Context, src io.Reader, declared, maxBody, formCap int64, boundary string, allowed bool) (io.ReadCloser, *int64, error) {
	if boundary == "" {
		return nil, nil, reject(400, "boundary")
	}
	file, err := os.CreateTemp("", "cognate-upload-*")
	if err != nil {
		return nil, nil, errors.New("creating upload spool")
	}
	f := &spoolFile{File: file}
	keep := false
	defer func() {
		if !keep {
			f.Close()
		}
	}()
	n, err := io.Copy(f, io.LimitReader(src, maxBody))
	if err != nil {
		return nil, nil, readFailure(err)
	}
	if n == maxBody {
		if more, e := io.CopyN(io.Discard, src, 1); more > 0 {
			return nil, nil, reject(413, "body_limit")
		} else if e != io.EOF {
			return nil, nil, readFailure(e)
		}
	}
	if declared >= 0 && n != declared {
		return nil, nil, reject(400, "length")
	}
	if ctx.Err() != nil {
		return nil, nil, ctx.Err()
	}
	hasFile, err := scanMultipart(io.NewSectionReader(f, 0, n), boundary)
	if err != nil {
		return nil, nil, err
	}
	if hasFile && !allowed {
		return nil, nil, reject(415, "upload_route")
	}
	if !hasFile && n > formCap {
		return nil, nil, reject(413, "form_limit")
	}
	if _, err = f.Seek(0, io.SeekStart); err != nil {
		return nil, nil, errors.New("rewinding upload spool")
	}
	keep = true
	return f, &n, nil
}

// parameters returns a header's value before its parameters, in lower case, and the parameters, each
// at most once. Quoted text is read as PHP reads it: a backslash escapes a quote and nothing else. PHP
// also takes ' for a quote in a part's header, so apostrophe says whether plain text may have one.
func parameters(text string, apostrophe bool) (string, map[string]string, bool) {
	first, rest, _ := strings.Cut(text, ";")
	found := map[string]string{}
	for {
		rest = strings.TrimLeft(rest, " \t")
		if rest == "" {
			return strings.ToLower(strings.Trim(first, " \t")), found, true
		}
		key, after, ok := strings.Cut(rest, "=")
		key = strings.ToLower(key)
		if _, twice := found[key]; !ok || twice || !httpguts.ValidHeaderFieldName(key) {
			return "", nil, false
		}
		var value strings.Builder
		if quoted, is := strings.CutPrefix(after, `"`); is {
			i := 0
			for ; i < len(quoted) && quoted[i] != '"'; i++ {
				if strings.HasPrefix(quoted[i:], `\"`) {
					i++
				}
				value.WriteByte(quoted[i])
			}
			if i == len(quoted) {
				return "", nil, false
			}
			rest = quoted[i+1:]
		} else {
			end := strings.IndexAny(after, " \t;")
			if end < 0 {
				end = len(after)
			}
			value.WriteString(after[:end])
			if end == 0 || strings.ContainsAny(after[:end], `",\`) ||
				!apostrophe && key != "filename*" && strings.Contains(after[:end], "'") {
				return "", nil, false
			}
			rest = after[end:]
		}
		found[key] = value.String()
		rest = strings.TrimLeft(rest, " \t")
		if rest != "" {
			if rest, ok = strings.CutPrefix(rest, ";"); !ok {
				return "", nil, false
			}
		}
	}
}

// mediaType returns the media type and its parameters. No type at all is an empty one.
func mediaType(text string) (string, map[string]string, bool) {
	if strings.ContainsFunc(text, func(r rune) bool { return r > '~' }) {
		return "", nil, false
	}
	media, params, ok := parameters(text, true)
	kind, sub, typed := strings.Cut(media, "/")
	if !ok || typed && (!httpguts.ValidHeaderFieldName(kind) || !httpguts.ValidHeaderFieldName(sub)) ||
		!typed && (media != "" || len(params) != 0) {
		return "", nil, false
	}

	return media, params, true
}

// boundaryOf returns the boundary of a multipart body, "" for none that is valid. PHP takes the first
// "boundary" anywhere in the header for the parameter's name.
func boundaryOf(contentType string, params map[string]string) string {
	before, after, _ := strings.Cut(strings.ToLower(contentType), "boundary")
	value := params["boundary"]
	if !strings.HasPrefix(after, "=") || !strings.HasSuffix(strings.TrimRight(before, " \t"), ";") ||
		len(value) > 70 || strings.HasSuffix(value, " ") ||
		strings.ContainsFunc(value, func(r rune) bool {
			return !(r >= '0' && r <= '9' || r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || strings.ContainsRune("'()+_,-./:=? ", r))
		}) {
		return ""
	}

	return value
}

// partHeaders is the most bytes of one part's header lines, with their line breaks and without the
// empty line.
const partHeaders = 16384

// scanMultipart reports whether the body has a file. PHP ends a part at any line that starts with the
// delimiter, takes a lone line feed for a line break, joins folded header lines and reads on after the
// closing delimiter. A body where that makes a difference is refused, so that PHP can't find a file
// this didn't.
func scanMultipart(src io.Reader, boundary string) (bool, error) {
	delimiter := []byte("--" + boundary)
	broken := reject(400, "multipart")
	r := bufio.NewReaderSize(src, partHeaders+3)
	hasFile, inPart, start := false, false, true
	// The part being read: whether it has a file name and a nonempty one, its bytes with the final line
	// break, and the last two of them.
	var filename, named bool
	var size int64
	var tail [2]byte
	for {
		line, err := r.ReadSlice('\n')
		if err != nil && err != io.EOF && err != bufio.ErrBufferFull {
			return false, readFailure(err)
		}
		if len(line) == 0 {
			return false, broken
		}
		rest, isDelimiter := bytes.CutPrefix(line, delimiter)
		isDelimiter = isDelimiter && start
		start = err == nil
		if !isDelimiter {
			if !inPart && len(bytes.Trim(line, "\r\n")) == 0 {
				// Only line breaks may come before the first part.
				continue
			}
			if !inPart {
				return false, broken
			}
			size += int64(len(line))
			if len(line) > 1 {
				tail[0] = line[len(line)-2]
			} else {
				tail[0] = tail[1]
			}
			tail[1] = line[len(line)-1]

			continue
		}
		if inPart {
			if string(tail[:]) != "\r\n" {
				return false, broken
			}
			hasFile = hasFile || filename && (named || size > 2)
		}
		if after := string(rest); after == "--" || after == "--\r\n" {
			break
		} else if after != "\r\n" {
			return false, broken
		}
		if filename, named, err = partHeader(r); err != nil {
			return false, err
		}
		inPart, size, tail = true, 0, [2]byte{}
	}
	// Only line breaks may follow.
	for {
		b, err := r.ReadByte()
		if err == io.EOF {
			return hasFile, nil
		}
		if err != nil {
			return false, readFailure(err)
		}
		if b != '\r' && b != '\n' {
			return false, broken
		}
	}
}

// partHeader reads the headers of a part: whether it has a file name, and one that isn't empty.
func partHeader(r *bufio.Reader) (filename, named bool, err error) {
	left, found := partHeaders, false
	for {
		line, _ := r.ReadSlice('\n')
		if string(line) == "\r\n" {
			break
		}
		text, whole := strings.CutSuffix(string(line), "\r\n")
		left -= len(line)
		name, value, ok := strings.Cut(text, ":")
		if !whole || left < 0 || !ok || !httpguts.ValidHeaderFieldName(name) || !utf8.ValidString(text) || strings.ContainsAny(text, "\x00\r") {
			return false, false, reject(400, "part_header")
		}
		if !strings.EqualFold(name, "Content-Disposition") {
			continue
		}
		kind, params, ok := parameters(value, false)
		if !ok || found || kind != "form-data" || params["name"] == "" {
			return false, false, reject(400, "disposition")
		}
		found = true
		plain, a := params["filename"]
		extended, b := params["filename*"]
		filename, named = a || b, plain != "" || extended != ""
	}
	if !found {
		return false, false, reject(400, "disposition")
	}

	return filename, named, nil
}
