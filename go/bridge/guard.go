package bridge

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"log/slog"
	"mime"
	"mime/multipart"
	"net/http"
	"net/url"
	"os"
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

func (g ForwardGuard) fields(r *http.Request) (http.Header, error) {
	if len(r.Host) > 8192 || !httpguts.ValidHeaderFieldValue(r.Host) || strings.Contains(r.Host, "\t") {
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
	for _, name := range []string{"Host", "Content-Length", "Content-Type", "Content-Encoding"} {
		if len(h.Values(name)) > 1 {
			return nil, reject(400, "duplicate_header")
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
	if strings.ContainsRune(path, 0) || strings.HasSuffix(strings.ToLower(path), ".php") {
		return nil, nil, nil, reject(400, "path")
	}
	fields, err := g.fields(r)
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
	media, params, parseErr := mime.ParseMediaType(r.Header.Get("Content-Type"))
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
	if parseErr != nil && r.Header.Get("Content-Type") != "" {
		return nil, nil, reject(400, "media_parameters")
	}
	src := io.MultiReader(bytes.NewReader(first[:]), input)
	if multi {
		allowed := g.missing || permits(g.uploadIDs, g.Uploads)
		return spool(ctx, src, r.ContentLength, cap, g.FormMaxBody, params["boundary"], allowed)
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
	if (jsonBody || form) && params["charset"] != "" && !strings.EqualFold(params["charset"], "utf-8") {
		return nil, nil, reject(415, "charset")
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
	if multipart.NewWriter(io.Discard).SetBoundary(boundary) != nil {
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
	reader := multipart.NewReader(io.NewSectionReader(f, 0, n), boundary)
	hasFile := false
	for {
		part, e := reader.NextRawPart()
		if e == io.EOF {
			break
		}
		if e != nil || part.FormName() == "" || len(part.Header.Values("Content-Disposition")) != 1 {
			return nil, nil, reject(400, "multipart")
		}
		_, params, e := mime.ParseMediaType(part.Header.Get("Content-Disposition"))
		if e != nil {
			return nil, nil, reject(400, "disposition")
		}
		size, e := io.Copy(io.Discard, part)
		if e != nil {
			return nil, nil, reject(400, "multipart")
		}
		if filename, present := params["filename"]; present && (filename != "" || size > 0) {
			if !allowed {
				return nil, nil, reject(415, "upload_route")
			}
			hasFile = true
		}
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
