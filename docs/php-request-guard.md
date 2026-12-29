# Requests forwarded to PHP

This is the acceptance contract for the PHP request guard. It narrows what PHP receives.
It applies to HTTP forwards, including connector fallbacks and reroutes. Bridge RPC,
downloads, callbacks and requests served by a generated app keep their own contracts.
The [shared cases](../tools/vectors/php-request-guard.json) specify the decisions.

## Settings

The guard defaults to on. Use `COGNATE_BRIDGE_FORWARD_FORM_MAX_BODY` (2097152 bytes,
shared with JSON and field-only multipart) and `COGNATE_BRIDGE_FORWARD_JSON_DEPTH`
(64 containers) to change these positive limits. The outer forward cap always applies.
`COGNATE_BRIDGE_FORWARD_GUARD=false` disables the additional checks. This weakens
protection and is discouraged. It never turns off authentication, routing, transport
filtering or the original size limit. Configure both ends consistently.

For a refused request return only the HTTP status 400, 405, 413, 415 or 501 and at most
its standard reason phrase. Log the rule name and route identifier without client values,
raw paths, queries or bodies. PHP still signs the status.

## Shipping the policy

Generation writes `cognate/forward-guard.json` from php-facts that carry the list, even
when it is empty. Review it and the warnings in `cognate/report.json`. It ships inside
what is generated from it:

- the Rust and Go apps are built with it,
- `cognate/php/cognate-bridge.php` has it as `forward.policy`,
- the connector's signed table has it as `forward_guard`.

`COGNATE_BRIDGE_FORWARD_POLICY` names a file to use in its place. A file that can't be
read stops startup. Keep it in a trusted directory, never in an upload directory.

With no list and no manual body grants, raw bodies and uploads are allowed for
compatibility, and a warning is logged. Method, path, type, size, JSON, multipart and
header checks still apply. An empty list (`{}`) grants neither.

The generated `raw` and `uploads` arrays contain connector IDs, for example
`POST|PUT //{tenant}.example.com/a/{x?}`. For a prefix without a matched ID,
`routes` contains the connector's ordered method, scheme, host and path patterns.
The first matching route decides, even if it has no grant. A pattern marked `approx`
doesn't settle it, so the routes after it count too. A POST without a matched ID also
gets the grants of the PUT, PATCH and DELETE routes, because a form can name its method
in `_method`. A validation rule
accepting a file counts even when the controller uses a validated field or a
request property. Where a dynamic rule or unreadable action makes the decision
uncertain, the report names the permission granted for compatibility.

Use these comma-separated settings for additional grants. A path is matched in
full, without its query. A placeholder matches one nonempty segment. Include the
host when a route belongs to one domain, with the port when the client's host has one: a grant for
`hooks.example.com` doesn't cover `hooks.example.com:8080`, which then gets 415. A generated route
matches its domain on any port. Configure the same grants on each hop.

```dotenv
COGNATE_BRIDGE_FORWARD_HEADERS=X-Region,Stripe-Signature
COGNATE_BRIDGE_FORWARD_RAW="POST /events,POST hooks.example.com/billing"
COGNATE_BRIDGE_FORWARD_UPLOADS="POST /profile/{id}/photo"
```

## Order of checks

1. Refuse a method PHP has no route for with 405: anything but GET, HEAD, POST, PUT, PATCH,
   DELETE and OPTIONS, in capitals, unless a route of the policy names it. Resolve
   ownership and check that the target is eligible for PHP. A permission to accept a body or
   a header never grants a route. Keep the existing refusal for a target outside the
   forwarding rules or inside the bridge itself.
2. Validate the path and all visible header fields, including fields to be removed.
   Apply the header rules below. Reject bad framing before reading the body.
3. Enforce the existing per-forward size cap, the method, the media type and the body
   rules. A front-end refusal sends no request to PHP. It cannot trigger another dispatch.
4. Send the original method, target and accepted body bytes through the existing signed
   forward. Preserve the signed client information. The signature covers the envelope
   and target. Webhook signatures still need verification by the application.
5. PHP checks transport, signature, routing, declared length and the applicable request
   rules **before** entering a tenant context or running application middleware.
   Sign refusals once the request has been authenticated. Never reconstruct a body
   from decoded fields to validate it or pass it on.

Validate the path before the query string, both as received and after one strict
percent decode. Reject malformed escapes, NUL, a single or double dot segment and a
path ending in `.php` (ASCII case insensitive) with 400. An encoded slash separates
segments after decoding. Leave the query, ordinary dotted names and signed target intact.

Answer 400 to a target with a bare `#` or with bytes that aren't UTF-8, also in the decoded path
(`%ff`), whichever app has the route. So does Laravel. A query isn't decoded here. The Rust client can't
see a `#`: the HTTP library under it ends the target there, so what comes before it is what
PHP is asked, and the answer isn't a 400.

Answer 400 to a request line with a whole address (`GET http://app.example.com/ HTTP/1.1`), which
clients send only to a proxy. It names a host next to the Host header, and Go's server drops that
header, so nothing can compare the two. The Rust client has both, and answers 400 unless one Host header
names the same host: requests in a Laravel Rust app's own tests are written that way. It also answers 400
to `https://` there, unless a trusted proxy's `X-Forwarded-Proto` says `https`: the server itself is
plain HTTP, and PHP must not take the client's word. So with an `https://` `APP_URL`, a test of a route
PHP answers trusts `127.0.0.1` as a proxy and sends that header. On the routes the app answers itself, Laravel Rust's
own `is_secure()` stays as it is, and believes the request line.

## Header decisions

Use ASCII case-insensitive field names. Count bytes per field, without the colon or
transport whitespace. Return 400 for a name outside HTTP token syntax, more than
128 name bytes, more than 8192 value bytes, a control byte (0–31 or 127), a non-decimal
or overflowing length, conflicting framing, or a length inconsistent with the received bytes.

Return 400 when a field that has one value comes twice: Host, Content-Type, Content-Length,
Content-Encoding, Authorization, If-Modified-Since, If-Range, If-Unmodified-Since, Origin, Range,
Referer or User-Agent. Equal ones are duplicates too. Cookie and lists such as Accept may repeat.
Send If-Match and If-None-Match on as one field, because nginx refuses two.
An HTTP server can reject or coalesce fields before this code runs. Enforce the duplicate rule at the first parser that still sees both fields.
Do not count a framework's parsed host or length and its single source field twice.

Refuse with 400 a request whose host is missing or isn't a host name or a bracketed IPv6
address with an optional port. This is the client's host, behind a trusted proxy the one it
reports. The Host field itself may name the proxy's upstream, so an underscore is allowed
there, but nothing else a host can't have, such as `/` or `@`.

A Transfer-Encoding must be one field that says `chunked`. Answer 501 to any other. A server
can answer before this code runs: the one under Laravel Rust gives 400 when the last coding
isn't `chunked`.

HTTP/1.0 has no Transfer-Encoding. The server under Laravel Rust answers 400 to such a request. The
one under Laravel Go and the connector ignores the header, so PHP gets the request without a body and
the connection closes.

A header folded over two lines gets 400 from the server under Laravel Rust. The one under Laravel Go
and the connector joins the lines with a space first, as RFC 9112 allows, so what PHP gets has one line.

The following rules have priority over any additions.

- Consume Host and Content-Length as metadata. Use the signed host and the actual
  byte length on the PHP hop. Do not copy Expect.
- Remove Connection, Keep-Alive, Proxy-Connection, Proxy-Authenticate,
  Proxy-Authorization, TE, Trailer, Transfer-Encoding, Upgrade and every field named
  by Connection ([HTTP connection options](https://www.rfc-editor.org/rfc/rfc9110.html#section-7.6.1)).
  Never let Connection suppress a required body check or reinterpret a payload.
- Remove Forwarded, X-Forwarded-*, X-Real-IP, X-Client-IP, True-Client-IP,
  CF-Connecting-IP, X-Cognate-* and names containing underscores or periods that
  can alias PHP server variables. Only the bridge creates its transport fields.
  Keep existing PHP refusals for forbidden client claims on the internal hop.
  Strip browser fields from both the header bag and server variables when rebuilding.
  Keep verified bridge metadata separate.

Pass these fields by default. Preserve their values and the order of repeated values.

| Purpose | Names |
| --- | --- |
| Browser | Accept, Accept-Encoding, Accept-Language, Authorization, Cache-Control, Last-Event-ID, Content-Type, Cookie, DNT, Origin, Pragma, Referer, User-Agent |
| Conditional and range | If-Match, If-Modified-Since, If-None-Match, If-Range, If-Unmodified-Since, Range |
| Browser context | Sec-Fetch-Dest, Sec-Fetch-Mode, Sec-Fetch-Site, Sec-Fetch-User, Sec-CH-UA, Sec-CH-UA-Mobile, Sec-CH-UA-Platform, Access-Control-Request-Headers, Access-Control-Request-Method |
| Laravel and Livewire | X-Requested-With, X-CSRF-Token, X-XSRF-Token, X-HTTP-Method-Override, X-Socket-Id, X-Livewire, X-Livewire-Navigate |
| Inertia | X-Inertia, X-Inertia-Version, X-Inertia-Partial-Component, X-Inertia-Partial-Data, X-Inertia-Partial-Except, X-Inertia-Reset, X-Inertia-Error-Bag, X-Inertia-Infinite-Scroll-Merge-Intent, Purpose |

Add literal field names read by the application as discovered by PHP facts, and
explicit operator additions. A dynamic lookup grants nothing by itself. Additions
are exact names, never globs. For example, a webhook can require an application-specific
signature field. Drop everything else. Report only the lower-case name of each unknown
field once, without retaining an unbounded set of client names. Never log values,
bodies, query strings or credentials. A malformed field gets a fixed diagnostic.

On PHP answers, keep the existing transport and signature filtering. Remove
X-Powered-By and X-PHP-Version, and remove Server when its value identifies PHP
(case insensitive). Preserve every Set-Cookie, Location and ordinary Server value.

## Body decisions

The byte limit is the configured forward limit (default 64 MiB). JSON and forms
also have a 2 MiB limit, except on a route granted a raw body (a webhook that reads
its JSON itself). The smaller cap wins. A size violation is 413, including
when the length is unknown at entry. Enforce the cap while reading. Use 400 for
malformed data of an accepted type and 415 for an unsupported representation.

| Input | Decision |
| --- | --- |
| Zero bytes | Pass. A length of zero is valid. |
| Nonempty GET, HEAD, OPTIONS or TRACE | 400. Check the wire method before any form override. |
| Non-identity Content-Encoding | 415. Do not decompress or reinterpret the bytes. |
| application/json or application/*+json | One UTF-8 JSON value, including scalars. No BOM, stray bytes, unpaired surrogate escapes or invalid UTF-8. At most 64 nested objects and arrays, excluding delimiters inside strings. Validate number syntax without a floating point conversion. |
| application/x-www-form-urlencoded | Validate each percent escape and the decoded UTF-8, reject NUL. Preserve repeated keys, brackets, plus signs, bare names, empty values and order. |
| multipart/form-data | Require a valid boundary and complete framing (400 on failure). Ordinary FormData is allowed everywhere up to the form limit. A file part requires upload permission (415). A missing filename or an empty filename with zero bytes counts as a field. A named empty file or an empty filename with data counts as a file. |
| Missing type, application/octet-stream or another unsupported type | 415 unless the route explicitly accepts raw bytes. |

Compare media types and parameter names without regard to ASCII case. A type is `type/subtype`
with `name=value` parameters after semicolons, no space around the `=` and each name once.
Anything else, such as two types with a comma between them or a second charset, is 400. For
JSON and forms only UTF-8 is supported when a charset is specified (415).
A raw grant allows an opaque representation. It does not excuse malformed declared
JSON, forms, multipart, content encoding, method, length or path errors. So it doesn't let a
GET with a body through: send a POST.

### Uploads and raw routes

Scope permission to the effective route, including method, domain and whole path
pattern. Query parameters cannot widen permission. A substring, path prefix, upload
filename or browser header never grants access. Preserve recognized package upload
routes (including the resolved Livewire upload endpoint used by Filament), routes
identified as accepting files and explicit upload grants. A raw grant is separate. PHP facts scan application code and the vendor packages
behind PHP routes for header reads and raw body access (`getContent()` or
`php://input`). Report inferred raw grants by route. Warn about unresolved dynamic
lookups instead of granting arbitrary names. A package webhook can for example
read Stripe-Signature.

The three checks read multipart with the same rules, so that PHP's own parser can't find a
file they didn't. Each of these is 400:

- a boundary that is missing, longer than 70 bytes or has a byte
  [RFC 2046](https://www.rfc-editor.org/rfc/rfc2046.html#section-5.1.1) doesn't allow, or another
  `boundary` in the header before it,
- a line that starts with the delimiter and isn't one, a delimiter without CRLF before and
  after it, or anything but line breaks after the last one or before the first,
- a part whose header lines have more than 16384 bytes together, counted with their line
  breaks and without the empty line,
- a header line with a NUL, a bare CR or bytes that aren't UTF-8, a folded one, or one without
  a name of token characters,
- a part without exactly one `Content-Disposition: form-data` that has a nonempty `name`, or
  with a parameter twice. `filename` and `filename*` together are allowed.

In quoted text a backslash escapes a quote and nothing else, as in PHP. So
`name="a; filename=b"` is a field, and so is `name="a\"; filename=\"b"`. Text without quotes can't
have a `'`, which PHP would take for a quote.

The checks don't limit how many fields or files a request has, or how deep a name is nested.
PHP does, and says nothing to the visitor: it drops the fields after `max_input_vars` (1000), the
files after `max_file_uploads` (20) and names nested deeper than `max_input_nesting_level` (64).
It also drops the bytes of a file with an empty filename, a file whose field a later one of the same
name replaces, and everything in a body whose header has a space after a boundary without quotes
(`boundary=Box ; charset=UTF-8`). Only the Rust or Go app sees those, and it decides. On a route
that takes files PHP's check then doesn't mistake such an upload for a form over the form limit.
Raise those settings when a form needs more.

Scan multipart incrementally with bounded buffers. Keep the original stream in a
private temporary file while checking its delimiters and part headers. Rewind and
send that file with its exact length only after successful validation. Clean up
on errors, cancellation and success. Acquire a slot before spooling. Bound total
temporary file bytes by the forward cap times the forward concurrency limit. This includes unknown lengths and boundaries
split across reads. Do not collect files in memory or re-encode a part. Follow
[the multipart boundary rules](https://www.rfc-editor.org/rfc/rfc7578.html#section-4.1).
The [PHP input stream](https://www.php.net/manual/en/wrappers.php.php) may already
have been consumed by PHP's multipart parser. In that case recheck policy, type,
boundary, envelope length and parsed upload state. Do not require the raw stream
or infer that a valid empty file is missing. A POST can leave neither a field nor a file, for
example a form with one file input and no file chosen.

## Reading the cases

The JSON file is hand-authored input, independent of the signing vector generator.
All names and values are synthetic. A decision of `0` means continue, with the
application choosing the response. A nonzero decision is the required HTTP refusal.
The fixture's paths are eligible for forwarding unless a case specifies otherwise.

- `requests` use literal UTF-8 `body` or hex bytes in `hex`, empty if neither is present.
  `type` and `encoding` supply Content-Type and Content-Encoding when present.
  `targetHex` replaces a target that isn't text. `only` names the sides that can receive the
  request: an HTTP library or a web server settles it before the others.
- `hosts` give the client's host, and `transfer` the Transfer-Encoding fields in order.
- `headers` and `responses` use ordered name/value pairs in `fields`. Compare
  `keep` and `drop` case insensitively, including multiplicity and order.
- `policies` with `missing` exercise the no-policy compatibility mode. The other
  policies use an upload grant for POST /panel/upload and the test Livewire
  POST /livewire-12345678/upload-file, a raw grant for POST /panel/hook, or
  `extra` with discovered X-App-Region and configured X-Hook-Signature. Include
  the two reserved names in that last attempted extension. The other policies disable the guard, set depth to one or set the form limit to one byte. The reserved names still drop.
  `chunked` means the input length is unknown and `chunkBytes` is the read size.
- `limits` describe exact sizes to generate. Use an Accept value of repeated
  `a`, a quoted JSON string, a form starting with `a=`, or the file-route
  multipart case with file payload resized to reach the specified total length.
  For `fields` resize the ordinary FormData field instead. `partHeader` is the size of the only
  header line of a field, with its line break.
- `discovery` describes PHP fragments in routed handlers. `refusals` requires
  route and rule diagnostics in the log only.
