# The connector

> **Status: preview.** CI runs the three layouts below on one test app. Every identifier carries the product's name,
> Cognate for Laravel (`cognate.routes/1`, `X-Cognate-*`, `COGNATE_CONNECTOR_*`, the
> `cognate.bridge/1` protocol, the `Cognate\` namespace, the crates). The table's format, the
> signing contexts and the headers below can still change before 1.0.

The connector is one routing layer for a Laravel app that runs in several languages: the PHP
app as it is, a Laravel Rust app generated from it, a Laravel Go app, and later targets. It is
a small standalone binary, `cognate-connector`, written in Go in this repository
(`go/connector`, `go/cmd/cognate-connector`), that sits behind the web server and in front of
every app. It decides once, before any app's
middleware runs, which app answers a request, from one signed routing table, and it passes the
raw request to that app.

```
browser ── TLS ──▶ web server (Caddy, nginx): TLS, compression, static files
                     └─▶ cognate-connector (Unix socket or loopback; the web server is its one trusted proxy)
                           ├─▶ PHP  (FrankenPHP, php-fpm, a Unix socket)  its routes, everything unmatched, the fallback
                           ├─▶ Rust (loopback)                            the routes the table gives it
                           └─▶ Go   (loopback)                            the routes the table gives it
apps ◀──────────▶ apps: package calls, session/touch, auth/user, ... (direct; the table is the registry)
```

## Install

The connector needs Go 1.27 or newer:

```sh
go install github.com/brf-tech/cognate-laravel/go/cmd/cognate-connector@v0.1.0-beta.2
cognate-connector version
```

`go install` puts it in `$(go env GOPATH)/bin`: add that directory to your `PATH`. From a checkout, run
`go install ./cmd/cognate-connector` in `go/`. [Run the apps together](getting-started.md#run-the-apps-together)
starts PHP, Rust, Go and the connector step by step.

## Contents

- [The three layouts](#the-three-layouts)
- [Why a routing layer](#why-a-routing-layer)
- [Decisions](#decisions)
- [The signed routing table](#the-signed-routing-table)
- [Passing the raw request](#passing-the-raw-request)
- [Directives](#directives)
- [Flash and the session](#flash-and-the-session)
- [Package calls, health and the 502 rule](#package-calls-health-and-the-502-rule)
- [Connector-only mode](#connector-only-mode)
- [Per-request cost](#per-request-cost)
- [Failure modes](#failure-modes)
- [Security](#security)
- [Configuration](#configuration)
- [What a new target implements](#what-a-new-target-implements)
- [The differential test through the connector](#the-differential-test-through-the-connector)
- [Migration path](#migration-path)

## The three layouts

PHP always stands behind the connector: it serves the routes no generated app owns and is the
fallback for the rest. In front of it goes a generated Rust app, a generated Go app, or both. The
steps are the same; only the apps named differ.

| Layout | `connector-table` | `table sign` |
|---|---|---|
| Rust + PHP | `--generated rust-app` | `--app php=.. --app rust=..` |
| Go + PHP | `--generated go-app` | `--app php=.. --app go=..` |
| Rust + Go + PHP | `--generated rust-app --generated go-app` | `--app php=.. --app rust=.. --app go=..` |

```
cargo cognate connector-table --php-facts php-facts.json \
                              --generated rust-app --generated go-app \
                              [--app <the PHP app>] [--placement placement.json] --out routes.json
cognate-connector table sign  --in routes.json --out routes.signed.json \
                              --app php=unix:///run/php/app.sock \
                              --app rust=http://127.0.0.1:8081 --app go=http://127.0.0.1:8082
```

**PHP's settings for both apps.** With two `--generated`, `connector-table` also writes `cognate-bridge.php`
beside the table (`--php-config` names another file): what either app needs of PHP, as one file. Merge that one
into the PHP app's `config/cognate-bridge.php`. With one generated app, merge the app's own
`cognate/php/cognate-bridge.php`.

Which app owns a route:

1. the one generated app that translated it in full;
2. where both did, the one whose `--generated` comes first;
3. where none did, PHP;
4. a route named in `placement.json` goes where the file says, within the limits under
   [Compilation](#compilation):

```json
{"format": "cognate.placement/1",
 "routes": {"GET|HEAD board": "go", "POST board": "rust", "GET|HEAD reports": "php"}}
```

Methods are routed one by one, so a page and the form it posts can belong to two apps. For the
visitor it stays one site:

- **The user.** Every app reads PHP's session through the bridge, so a login or a logout counts
  everywhere. An app with a session of its own can't share it; the table then refuses to split the
  session's routes ([Compilation](#compilation)).
- **The CSRF token** is PHP's in every app: a form shown by one is accepted by another.
- **Flash.** Messages one app leaves are shown by the next page, whoever owns it.
- **An app that is down** answers `502` on its own routes. The request isn't sent to another app, so
  a form can't run twice.

**What goes to PHP is checked first.** The connector checks each such request once, whether its
route is PHP's, nothing matched or an app sent it back, and PHP checks it again. Upload routes and
webhooks have to be listed. The table and PHP's settings carry the list `cognate-facts` found, and you can add to
it on both sides: see [the check before PHP](bridge.md#the-check-before-php). Requests a generated app answers
itself aren't affected.

**Input only PHP can judge.** A generated app looks at a request's input before its code runs, as it does
[in front of PHP by itself](generate.md#routes-left-to-php). When only PHP can judge it, the app sends the request
back, and the connector gives it to PHP. A multipart form, and a body the connector doesn't hold, go to PHP without
asking the app. The table marks these routes (`"input": true`); compile it again after you generate the apps.

Each generated app needs `TRUSTED_PROXIES` set to the connector's address, the PHP app's `APP_KEY`
and `COGNATE_BRIDGE_URL`. The session cookies of the two apps have different names (`app_rust_session`, `app_go_session`), also with PHP's
`SESSION_COOKIE` in `.env`: the cookie carries the app's own framework session, not the visitor's login.

`php/tests/session/run.sh` runs the three layouts in CI (mode `connector`): one app with its login,
forms and flash behind the real connector, with the routes shared out in six ways.

## Why a routing layer

Today the routing decision is made inside the front-door app, after part of its own middleware
has run, and each app keeps its own allow list of what may be forwarded:

| Stack | Decides | Allow list | Where it runs |
|---|---|---|---|
| Rust front door | its router; package prefixes go to `cognate::forward_to_php` ([bridge.md](bridge.md#http_forward-routes-a-package-owns)) | `COGNATE_BRIDGE_FORWARD` | after Laravel Rust's global middleware, outside the `web` group |
| Go front door | `bridge.Client.ForwardRoutes` on bare routes, the forward in route middleware ([go.md](go.md#forwarded-routes-in-laravel-go-v020)) | `Config.Forward` | after Laravel Go's global middleware |
| PHP receiver | `ForwardedRequests`, prepended to the kernel's global middleware | `cognate-bridge.forward.prefixes` | before PHP's routing, then PHP's full kernel |

That breaks down as soon as a decision depends on the session. PHP's flash data (a failed form's
errors and old input) must be shown by the next request that starts the session. When that
request belongs to a generated app, the generated app finds out only inside its `web` group,
after its `EncryptCookies` has decrypted the cookies. A whole-request forward from there carries
decrypted cookies and a route no allow list admits. The routing decision belongs before any
app's middleware, in one place, from one signed source.

## Decisions

Decided on 2026-12-06:

1. **Form.** One repository. The connector is a standalone binary written in Go on
   `go/bridge`'s forward code, released with everything else. An embedded packaging (the
   outermost handler of a Go front door) or a Caddy module may come later from the same package.
   It replaces the "Rust front door by default" plan: no app has to be the front door.
2. **Flash.** A stateless reroute to PHP ([Flash and the session](#flash-and-the-session)).
   Pins (remembering "the next request is PHP's") are out of scope for now.
3. **Table signature.** HMAC-SHA256 under a key derived from `APP_KEY` with a context of its own.
4. **Package calls** go directly from the calling app to the host app; the table is the one
   registry of hosts and addresses.
5. **Language.** Go.
6. **PHP is the universal fallback.** Unmatched requests, doubtful matches and reroutes go to
   PHP, which can serve every route of the app. This lifts the one-target-per-dispatcher limit:
   the connector matches each PHP route on its own.
7. **The session touch** runs on every `web` request a generated app serves; no throttle for now.
8. **Connector-only mode** (an existing PHP app plus hand-written services): hand-written routes
   need no differential-test evidence.
9. **Reading flash from a generated app** (`read.flash`) is dropped from the default plan, kept
   only as an option for a deployment that retires PHP.
10. **WebSockets** are tunnelled by the connector.

## The signed routing table

### Content

```json
{
  "format": "cognate.routes/1",
  "version": 1765022400,
  "issued_at": "2026-12-06T12:00:00Z",
  "apps": {
    "php":  {"via": "forward",  "url": "unix:///run/php/app.sock", "prefix": "_cognate-bridge"},
    "rust": {"via": "upstream", "url": "http://127.0.0.1:8081", "health": "/up", "audience": "laravel-rust"},
    "go":   {"via": "upstream", "url": "http://127.0.0.1:8082", "health": "/up", "audience": "laravel-go"}
  },
  "prefixes": [
    {"prefix": "/admin", "owner": "php", "packages": ["filament/filament"]},
    {"prefix": "{livewire}", "owner": "php", "packages": ["livewire/livewire"]}
  ],
  "routes": [
    {"id": "GET|HEAD things/create", "order": 41, "methods": ["GET", "HEAD"], "domain": null,
     "uri": "things/create", "regex": "(?s)^/things/create$", "host_regex": null,
     "approx": false, "fallback": false, "session": true, "owner": "rust"},
    {"id": "POST things", "order": 42, "methods": ["POST"], "domain": null,
     "uri": "things", "regex": "(?s)^/things$", "host_regex": null,
     "approx": false, "fallback": false, "session": true, "owner": "php"}
  ],
  "unmatched": "php",
  "digest": "sha256:...",
  "signature": "..."
}
```

- `routes` are **every** route of the PHP app, in the order PHP's router tries them, fallback
  routes last. A route's `id` names what Laravel's `RouteCollection` files it under (methods,
  domain, URI): its methods joined by `|`, a space, `//` with its domain and `/` for a domain
  route, then its URI as `route:list` prints it (`GET|HEAD things/{thing}`,
  `GET|HEAD //{account}.example.com/dashboard`). `session` says whether the route's middleware
  starts a session (the `web` group or `StartSession`). `@livewire_key@` in an `id`, `uri` or `regex`
  stands for the part of Livewire's paths that it computes from `APP_KEY`; each side puts in its own.
- `regex` and `host_regex` are Go regular expressions (RE2 syntax) that match exactly what PHP's
  compiled route matches, or, with `approx`, a superset of it.
- `prefixes` carry the package prefixes `http_forward` uses today; `{livewire}` is Livewire 4's
  endpoint prefix, which each side computes from its `APP_KEY`.
- `apps` say how the connector reaches each owner: `forward` is the bridge's signed forward
  (`/{prefix}/forward{target}`), `upstream` a plain HTTP upstream that trusts the connector as its
  proxy. App addresses live in the signed table, not in the connector's configuration, so routing
  can't change without signing a new table.
- `forward_guard` lists what PHP's routes read of a request that
  [the check before PHP](bridge.md#the-check-before-php) doesn't let through by itself: `headers`, and
  the IDs of the routes that take files (`uploads`) or a raw body (`raw`). `connector-table` copies it
  from the generated apps' `cognate/forward-guard.json`. A table without it lets files and raw bodies
  through on every route, and the connector says so when it starts.
- There is no per-route fallback field: PHP is the fallback for everything (`unmatched`).

### Compilation

`cargo cognate connector-table` compiles the table from the generator's inputs and output: PHP's
route list in router order (`php-facts`: domains, methods, URIs, `where()` constraints,
fallbacks), the package prefixes, each generated app's `cognate/report.json` (which target it is and
which routes it generated) and an optional `placement.json`. `--generated` names an app's directory;
give it once for each app, the preferred one first. Two apps of one target are an error. It writes
`cognate/routes.json` in the first app's directory, or `--out`, without
`version`, `issued_at`, `apps`, `digest` and `signature`: deterministic, so it is checked in tests
like any generated file. `cognate-connector table sign` completes and signs it at deploy time,
where `APP_KEY` and the apps' addresses are; `cognate-connector table check` verifies a signed
table.

Ownership: a generated app can own the routes whose report unit is `generated` and not forwarded.
With two apps, the first one given that can own a route gets it. PHP owns everything else, partial
routes (a `501` stub, a stubbed middleware) included, and translated ones that may stop after they did something
that can't be taken back. A generated app follows the same rule without a
connector: see [Routes left to PHP](generate.md#routes-left-to-php). A placement file
(`{"format": "cognate.placement/1", "routes": {"<route id>": "php" | "rust" | "go"}}`)
can give a partial route to an app explicitly, or move a route to the other app or back to PHP; it
can never give an app a route the app didn't register, or name an app the table has no report of.

**A visitor's session has one owner.** An app with a session of its own (`session` in its report is
`own`) owns every route that starts one, or none: when PHP answers a single one of them, PHP gets
them all, and the routes without a session stay where they were. Split, a login on one side would be a
guest on the other, a flashed message would never show, and a form's token would be refused. A
placement that asks for the split is an error. The same holds between two generated apps: the routes
that start a session can't be shared with an app that keeps its own. An app that uses PHP's session through the bridge
(`php`) has no such limit. A report that doesn't name the session comes from an older generator:
the table asks to generate the app again when the routes would be split.

**Throttled routes stay PHP's.** Without PHP, a generated app answers `501` on a throttled route, because its
framework's limiter doesn't count requests as PHP's does ([generate.md](generate.md#routes)).
A route whose resolved middleware (php-facts' `middleware_expanded`) names
`throttle:..`, `ThrottleRequests` or `ThrottleRequestsWithRedis` is PHP's, and a placement can't
move it. With php-facts from before `middleware_expanded`, a route that names a middleware group or
an alias may hide a throttle (`throttleApi()` puts one in the `api` group), so it is PHP's too
("throttle unknown"); only a route whose whole middleware is known and has no throttle can be a
target's. Two routes php-facts lists with the same label but different domains stay PHP's as well:
the report can't tell them apart.

**So do routes that take the session's lock,** with `->block()` on the route or `session.block` in the
configuration (php-facts' `session_lock`; php-facts from before it name none). PHP then runs one visitor's
requests one after the other. The bridge takes no lock, and a flash could show twice or not at all.

**Routes the generated Rust app can't keep in PHP's order aren't its own.** PHP tries routes in the order
they were registered; laravel-rust's router (matchit) tries a literal segment before a parameter
and a parameter before a wildcard, whatever the order. When a route registered earlier has a
parameter (or a wildcard, or an optional parameter) where a later route has a more specific
segment, and the rest of the two can still match one path, the generated Rust app gives the paths
both match a dispatcher that tries the two in PHP's order (docs/generate.md, "PHP's order across
patterns"), and both routes move like any other. So it does where PHP passes over an earlier
route to a later one on a path both match, because the earlier one doesn't take the request's
method (nor does a route before it on the same segments) or one of its constraints fails there,
and matchit would stop at the earlier route's pattern (docs/generate.md, "PHP passing over a
route"). Where a dispatcher can't express the pair (different middleware; an optional parameter,
a wildcard, a constraint the generator can't read or text after a parameter; a domain against none
or another; parameters at one position with different text before them), the generated app answers
with 501 both routes, or, where PHP passes over the earlier route, the later one, and the table
doesn't give it those (`rust-route-order`, with the reason), nor can a placement: they go to the Go
app if it generated them, else to PHP. The
generator and the table compiler decide by one rule (`route_order.rs`). The check fails closed: a
parameter is taken to match any literal, a constraint the regex engine can't read (or one with an
anchor left once Symfony sanitizes it, docs/generate.md) covers the rest of the path, and a route
without a domain overlaps every domain; methods count only for whether
PHP passes over a route. The rule is about matchit, so it doesn't limit a generated Go app, which
keeps PHP's order with its own routing; where it can't, its report has a gap on the route, and the
route isn't its own by default.

Each route's regex is built the way Symfony's `RouteCompiler` builds it (Laravel compiles every
route with it): a parameter's regex is its `where()` constraint, or by default "anything but `/`
and the separator that follows the parameter"; trailing optional parameters are optional groups.
The connector runs Go's regular expressions, so a constraint is written into the table only in a
subset of the syntax whose meaning is the same in PCRE2 (with PHP's UTF and Unicode-property
flags) and in Go's RE2. A constraint outside that subset (look-around, possessive quantifiers,
`\w`, POSIX classes, back-references, ...) makes the route `approx`: its parameters match
anything, and a request it matches goes to PHP.

### Matching

1. Strip every client-supplied `X-Cognate-*` header (in a differential-test
   run, after the replay intake has checked and taken the replay's own). Take the client's
   address, scheme and host from the trusted web server only.
2. A path with a `.` or `..` segment, plain or percent-encoded, is refused with `400`, as PHP's
   `ForwardedRequests` refuses it.
3. Prefix entries first, as package routes are matched today: whole segments, after
   percent-decoding.
4. Then the routes in PHP's order, for the method PHP's router would use: the request's method,
   or for a `POST`, the override PHP applies (`X-HTTP-Method-Override`, then a `_method` field of
   the form, multipart or JSON body, then of the query). The path is matched as Laravel matches
   it: percent-decoded with `rawurldecode`, a trailing `/` removed. A domain route's host regex
   is matched against the client's host.
5. **The first match wins**, as in PHP.
6. **No match goes to PHP**, which answers `404` or `405` itself. **An approximate match goes to
   PHP**; so does anything doubtful: a path that isn't valid UTF-8 after decoding, a method
   override that can't be read without reading more than the buffer limit of the body, a body
   whose `_method` PHP might read differently.

Sending a doubtful request to PHP is always correct: the answer is PHP's own. It can only be
slower, never wrong.

### Signing, versions, rotation

```
digest     = "sha256:" hex(SHA-256(canonical JSON of the table without "digest" and "signature"))
key        = HMAC-SHA256(key = APP_KEY bytes, message = "cognate-connector/v1/table")
signature  = lowercase hex HMAC-SHA256(key, "cognate-connector/v1/table\n" digest)
```

Canonical JSON is the bridge's (`Cognate\Bridge\Schema\Canonical`,
`cognate_bridge_gen::canonical_json`): object keys sorted bytewise, no whitespace, `/` and
non-ASCII characters unescaped. `APP_PREVIOUS_KEYS` verify during a key rotation. Every
forwarded request names the table's `version` and `digest`. A deploy rolls by loading the new
table in the apps first, then switching the connector.

### What a receiving app checks

A forward is accepted only when all of these hold:

1. the signature is valid, within the allowed clock skew, and the nonce is new (as today);
2. the app knows the table's version and digest;
3. the route the envelope names is the app's own in that table, or the envelope names a
   `fallback` (PHP only: `unmatched`, `approx`, `reroute:flash_pending`, `reroute:input`);
4. **the app's own router matches the rebuilt request to the same route.** A mismatch answers a
   signed `409 route_mismatch`; the connector logs it and answers `502`. A misroute never reaches
   a handler silently.

This replaces the three allow lists (`cognate-bridge.forward.prefixes`, `COGNATE_BRIDGE_FORWARD`,
`Config.Forward`). During the transition PHP still accepts a forward without a table under its
prefix list.

## Passing the raw request

The envelope is the bridge's forward envelope ([bridge.md](bridge.md#signing)), signed the same
way, with new fields that are left out when empty, so today's envelopes keep their bytes:

| Field | |
|---|---|
| `route` | the route ID the connector matched |
| `table` | `{"version", "digest"}` of the table it matched with |
| `fallback` | `unmatched`, `approx`, `reroute:flash_pending` or `reroute:input` |
| `replayable` | whether the connector holds the whole body, so it could replay the request |
| `replay.reconnect` | for differential-test replays: the harness rebuilt the database |

Each app runs its full kernel on the raw request: the browser's own cookies and body, with the
client's address, scheme and host from the envelope. So cookies, CSRF and sessions work natively.

A generated app, Rust or Go, isn't a signed receiver yet: it is a plain upstream that listens on
loopback only and trusts only the connector's address as a proxy (`TRUSTED_PROXIES`), so it
reads the client from `X-Forwarded-For`, `X-Forwarded-Proto` and `X-Forwarded-Host`.

### The generated app's route check

PHP checks the route the connector names against its own router. A generated app does the same
with `X-Cognate-Route`, which the connector sets on every request it sends one (a WebSocket upgrade
too): the route ID it chose, written as text the apps compare byte for byte (each byte of the ID's
UTF-8 that is `%`, below 0x20 or above 0x7e becomes `%XX`; `tools/vectors` has examples).

- **Where.** First in the `web` and `api` groups, before sessions, CSRF and PHP's session touch, and
  as the first middleware of every route outside them. The app finds its own route for the request
  in a generated table (the PHP route's ID, from the same `route_id` the table compiler writes).
  On a pattern that serves several PHP routes, the generated dispatcher's selection function
  decides which one, before any middleware runs; the dispatcher calls the same function to pick
  its candidate.
- **The answer.** When the app's route isn't the named one, an empty `409` with a signed
  `error` directive, `{"code":"route_mismatch","expected":...,"kind":"error","matched":...,"v":1}`
  (both texts as header values, `""` for none), signed with the app's peer key and bound to the
  request's `X-Cognate-Nonce`, or to `""` when it carried none. The connector answers `502` and
  never replays a mismatch to PHP; only a `reroute` is replayed, and the two are told apart by
  their kind.
- **Behind the connector.** The app is behind the connector when `TRUSTED_PROXIES` is set: the
  same switch that makes it trust the connector's forwarding headers. Behind the connector
  (`TRUSTED_PROXIES` set), a generated app refuses every request that doesn't carry
  `X-Cognate-Route` with `409`, whatever it matches: the global half of the check does it before
  routing, so an unmatched path gets the same `409` instead of a `404`. `matched` is empty when
  the request carries no header (`"expected": ""`, `"matched": ""`): no route is known before
  routing. Such a request reached the app another way, or the connector lost the header. The
  connector's own health probe names the table's route for the health path (Laravel's `/up` is a
  PHP route, so it is in the table). When the table has no route there, the probe goes without
  the header, the connector logs a warning at start, and the app's `409` still counts as alive
  (the first one is logged). Outside that mode, no header means no check, as before. A
  PHP-to-app bridge callback (`cognate::callback_routes`, which no generated app registers) carries
  no header, so behind the connector it is refused too.
- **A route the app doesn't check.** A request that names a route but meets no route check (no
  route of the app matches its path, only another method's does, or the route is one the app
  registers for itself, such as the bridge's callbacks) is refused too, with `"matched": ""`.
- **Why the header isn't signed.** The generated app listens on loopback and trusts only the
  connector; the connector strips every `X-Cognate-*` header a client sends, so a client's copy
  never reaches an app; a forged header from someone who reaches the app another way only earns
  that sender a `409`; and behind the connector a missing header is refused, not skipped.
- **The Laravel Go target** runs the same check (`php/cognate.go`, with `TRUSTED_PROXIES` as its
  switch and its trusted proxies). A route the generator gave a dispatcher for its constraints
  alone (one PHP route, each parameter a whole segment, each constraint one the generator writes
  as RE2, with no anchor left once Symfony sanitizes it) is that route, checked by `php.Match`; any other dispatcher's route answers `501` and
  names no PHP route, so a request named for one of its PHP routes is a mismatch.

Answers stream back with every `Set-Cookie`. The connector strips signatures and directives
before the browser sees an answer. A body for a generated app streams; the connector holds one only when it may
have to replay it (a generated app's route with a session, or whose input it looks at first, under `COGNATE_CONNECTOR_REPLAY_MAX_BODY`)
or to read a `POST`'s method override. A body for PHP is read whole before it is sent, because
[the check](bridge.md#the-check-before-php) comes first; a multipart form waits in a temporary file.

## Directives

An app tells the connector something about routing in a response header that the connector
verifies and strips:

```
X-Cognate-Directive:           base64url({"kind":"reroute","reason":"flash_pending","to":"php","v":1})
X-Cognate-Directive-Signature: hex HMAC-SHA256(the answering app's key,
                                   "cognate-connector/v1/directive\n" NONCE "\n" STATUS "\n" hex(SHA-256(directive header)))
```

- **Bound to the forward's nonce** (`X-Cognate-Nonce`, set by the connector on every forward to
  an upstream; PHP's forward has its own), so it can't be moved onto another request, and signed
  with the answering app's own key (a generated app's bridge audience key, such as
  `cognate-bridge/v1/peer/laravel-rust`; PHP's the bridge key), so a browser can't forge one. The
  connector strips any copy a client sends.
- **Kinds.** `reroute` (to `php`, reason `flash_pending`, or `input` for a request only PHP can
  answer), answered with an empty `409` before
  the app's handler ran, once its code stopped and it had done nothing, or once its first validation refused a form and nothing had been written
  ([below](#a-form-the-generated-app-refuses)), by a generated Rust or Go app (the shared vectors list each audience's:
  `signing.directive.flash_reroute` and `input_reroute`, with nonces that sign nothing). Unknown kinds are ignored and logged: no routing change is the safe
  default. A badly signed directive is a `502`.

## Flash and the session

PHP's rule: flash data is consumed by the next request that starts the session. The connector
keeps that rule without any state of its own:

1. `POST /things` goes to PHP, its owner. Validation fails; PHP flashes and redirects natively.
2. `GET /things/create`, owned by Rust, goes to Rust. Rust's session middleware touches PHP's
   session (`POST session/touch`), which sees pending flash, ages nothing, saves nothing, and
   answers `flash_pending`.
3. Rust answers `409` with a signed `reroute` to PHP. Its handler and route middleware haven't
   run.
4. The connector replays the raw request to PHP with `fallback: reroute:flash_pending`.
5. PHP renders the form with the errors and old input, and consumes the flash.

Pending flash always lives in PHP's session, whoever wrote it, so a reroute target always
exists and is always right. When a request can't be replayed (its body was too large to hold),
the generated app answers its loud `500` instead of a directive: fail closed, on the rare path of
a large upload posted while a flash is pending. Two tabs behave as in PHP: whichever session
request comes first consumes the flash.

### A form the generated app refuses

A form that fails validation goes back to its page with the messages and the old input in the
session. When a generated app owns the form's route but the page is PHP's, they belong in PHP's
session, which the app can't write. It decides by the page (`Referer`):

- **A page the app itself served this browser** is its own: its own session carries the messages to
  it. The session keeps the last 20, so a second tab changes nothing. That the app has a route for
  the page wouldn't be enough: the placement given to `table compile` may leave that route to PHP,
  and the generated app doesn't know it.
- **Any other page**: the app answers the same signed `reroute`, and PHP runs the request again,
  redirects and flashes natively. It does so only when the connector holds the body, and the
  request's first validation refused it on a route that validates before anything else (no write in
  the handler or in the route's middleware before it), so nothing happens twice.
- **Everything else** (no connector, a body it doesn't hold, a later validation or a
  `ValidationException` the app throws itself) answers `501`.

The touch stays on every `web` request a generated app serves. It is `StartSession`: it keeps
PHP's session alive, gives PHP's CSRF token to the converted views, keeps PHP's previous URL, and
carries the flash bit at no extra cost.

## Package calls, health and the 502 rule

- **Package calls** go directly from the calling app to the host app; the table's `apps` are the
  registry.
- **Health.** The connector probes each app: PHP through the bridge's signed `GET health`, a plain
  upstream with a `GET` of its `health` path (naming the table's route for that path in
  `X-Cognate-Route`, like every request; any HTTP answer is alive) or, without one, a connection
  to its address. After `COGNATE_CONNECTOR_DOWN_AFTER` failed probes an app is down and
  its routes answer `502` at once, with no failover; a request that can't reach its app is `502`
  too. The connector serves `/_cognate/health` (its table and each app's state) for the web
  server and monitoring.
- **Placement presets** (`full-rust`, `full-go`, `best`, per-route edits) are inputs to the
  table, and their refusals stay at generation time. The connector only enforces what the signed
  table says.

## Connector-only mode

An existing PHP app plus hand-written Go or Rust services, with no converter: the table comes
from the PHP app's route list plus the user's entries (`{"prefix": "/reports", "owner": "go"}`,
`{"exact": "POST /webhooks/stripe", "owner": "rust"}`), and PHP owns everything else.
Hand-written routes need no diff evidence. The services use the bridge's libraries (the forward
receiver, the PHP user, contexts, PHP's session and CSRF middleware, package calls).

## Per-request cost

| Cost | When | Size |
|---|---|---|
| The connector's hop | every request | one loopback round trip, an HMAC over ~200 bytes, a regex scan of the table; expected near `http_forward`'s own overhead ([bridge.md](bridge.md#performance)); measured in step A |
| Forward headers | every forwarded request | the envelope, timestamp, nonce and signature: ~0.3-0.4 KB |
| `session/touch` | every `web` request a generated app serves | one bridge request to PHP |
| Reroute | the one session request after a flash, when its owner isn't PHP | the generated app's pipeline up to its session middleware, one touch, one forward to PHP |

## Failure modes

| Failure | Behaviour |
|---|---|
| Connector down | Everything is down: it is the entry. It is stateless (the table is a file, nonces are in flight), so run two behind the web server; a restart loses nothing |
| App down | `502` for its routes, at once after the failed probes; no failover |
| A connection that breaks after the request | `502`, and the request isn't sent again: the app may have run it. Only a request without a body of which not one byte was written takes another connection. The connector closes a connection after 4 idle seconds, before the servers behind it do: Apache's `KeepAliveTimeout` is 5 by default, nginx's 75. Give a server with a shorter one more time |
| A `TRACE` request | `405`: it isn't forwarded |
| PHP down | every route of every app that needs PHP's session fails too: `502` |
| Table missing or badly signed | the connector doesn't start; an app refuses every forward that names it |
| Mixed versions while deploying | an app that doesn't know the table answers a signed `409 table_unknown`; the connector answers `502` and logs it |
| Route mismatch | signed `409 route_mismatch` → `502`, logged with both route IDs |
| Reroute without a replayable body | the generated app's loud `500` |
| Reroute loop | only a non-PHP owner may send `reroute`, its target is always PHP, and PHP never reroutes: a directive in PHP's answer to a reroute is a `502` |
| Body too large | `413`, before anything is sent |
| Forwarding headers from the web server | read only from the configured trusted proxy; apps keep refusing them and read the client only from the envelope |

## Security

- **What the signed table protects.** Ownership is the same everywhere: a tampered or stale table
  on one host can't make PHP serve forwards it isn't assigned. It doesn't protect against a holder
  of `APP_KEY`, who can sign anything; the apps and the connector share `APP_KEY` for cookies
  already, so they are one trust domain.
- **What directives protect.** Routing changes come only from an app that answered this very
  request: the directive is bound to the forward's nonce, signed with the app's key, of an
  allow-listed kind, and a `reroute` can only name PHP.
- **The trust boundary** runs between the network and the browser on one side, and the connector
  plus the apps on the other. The connector trusts forwarding headers only from its configured web
  server; apps trust only signed envelopes (or, in step A, a plain upstream only the connector's
  loopback address). The connector holds keys derived from `APP_KEY` but never sees session
  contents: it neither decrypts cookies nor reads the session.

## Configuration

Environment variables (`APP_KEY` and `APP_PREVIOUS_KEYS` as for the apps):

| Variable | Default | |
|---|---|---|
| `COGNATE_CONNECTOR_LISTEN` | none | `unix:///path.sock` or `127.0.0.1:port` |
| `COGNATE_CONNECTOR_TABLE` | none | the signed table |
| `COGNATE_CONNECTOR_TRUSTED_PROXIES` | none | the web server: `unix`, addresses or CIDRs, the only peers whose forwarding headers count |
| `COGNATE_CONNECTOR_TIMEOUT` | `10` | seconds to an app's answer headers |
| `COGNATE_CONNECTOR_HEALTH_INTERVAL` | `2` | seconds between probes |
| `COGNATE_CONNECTOR_DOWN_AFTER` | `3` | failed probes before an app is down |
| `COGNATE_CONNECTOR_MAX_BODY` | `67108864` | the largest request body, in bytes |
| `COGNATE_CONNECTOR_REPLAY_MAX_BODY` | `1048576` | the largest body held for a reroute or a method override |
| `COGNATE_CONNECTOR_PHP_CONCURRENCY` | `64` | forwards to PHP in flight at once |
| `COGNATE_CONNECTOR_PHP_MAX_INPUT_VARS` | `1000` | PHP's `max_input_vars`: a form with as many fields is doubtful |
| `COGNATE_CONNECTOR_REPLAY` | off | `1`: the differential test's replay intake, refused when `APP_ENV` is empty or `production` |
| `COGNATE_CONNECTOR_REPLAY_MARKER` | none | the replay copy's `.cognate-diff-replay` (its token; its workspace holds `.cognate-diff-workdir`) |
| `COGNATE_CONNECTOR_LOG_LEVEL` | `info` | `debug` logs every routing decision |

A value that doesn't parse stops the connector at start; it never falls back to a default.

```
cognate-connector serve
cognate-connector table sign  --in cognate/routes.json --out routes.signed.json \
                              --app php=unix:///run/php/app.sock \
                              [--app rust=http://127.0.0.1:8081] [--app go=http://127.0.0.1:8082] \
                              [--prefix php=_cognate-bridge] [--health rust=/up] [--audience rust=laravel-rust] [--version n]
cognate-connector table check --table routes.signed.json
```

The PHP app loads the same signed table: `COGNATE_CONNECTOR_TABLE` (`cognate-bridge.connector.table`),
and `COGNATE_CONNECTOR_PREVIOUS_TABLE` while a deploy rolls. A generated app behind the
connector listens on loopback only and sets `TRUSTED_PROXIES` to the connector's address.

## What a new target implements

To receive routes:

1. **The protocol core:** key derivation with a context, the payload builders, and every section
   of the shared vectors ([`php/tests/fixtures/bridge-vectors.json`](../php/tests/fixtures/bridge-vectors.json)).
2. **A forward receiver,** the outermost layer of its app: the checks above, the client from the
   envelope, `X-Cognate-*` stripped, forwarding headers refused, signed answers and directives.
3. **`GET health`.**
4. **A session client of PHP:** `auth/user`, `session/touch` (with `flash_pending` answered as a
   `reroute`), `session/write`, `context/resolve`, and the session and CSRF middleware.
5. **The replay shim** of the differential test.

The matching rules are shared too:
[`php/tests/fixtures/connector-vectors.json`](../php/tests/fixtures/connector-vectors.json) holds
routes and requests with the route PHP's router picks for each; the PHP suite checks them against
Laravel's router, the generator's tests against the compiled table, and the connector's tests
against its matcher.

## The differential test through the connector

The candidate URL is the connector's. With the replay intake on (and the replay copy's marker,
never in production), the connector checks the replay headers as a generated app's shim does
([diff.md](diff.md#5-the-contract-a-candidate-meets)): a loopback peer, no forwarding header, the
marker's token. Then it hands them on: in the signed envelope to PHP, as headers to a plain
upstream. Every app's shim applies them. In replay mode only, the connector adds
`X-Cognate-Served-By` (the app, and the reroute reason) for the report.

## Migration path

The table compiler and the end-to-end tests cover Go-owned routes, and both apps at once, with the
apps as plain upstreams ([The three layouts](#the-three-layouts)); signed receivers and placement
presets are what is left of step B.

| Step | What | Done when |
|---|---|---|
| **A. The connector in front of PHP + Rust** | The connector: matching, envelope signing, streaming, WebSocket tunnel, health, `502`, the replay intake. The table compiled from the generator's analysis: Rust owns the routes it generated, everything else is PHP's. PHP checks the table (its prefix list still accepted). Rust a plain upstream on loopback trusting only the connector. The session touch answers `flash_pending` without ageing; Rust answers it with a signed `reroute` behind the connector | A PHP form failure renders on a Rust-owned page byte-equal to the all-PHP app; package prefixes work as today; differential replays through the connector show no regression; the failure tests pass |
| **B. Signed receivers, Go routes** | Rust and Go receivers; the Go target's session middleware; Go-owned routes; placement presets compiled into the table; flash writes from a generated app's own forms | The split web-flow end-to-end tests with each step's app recorded; the mixed differential test with no regression |
| **C. Retire the old paths** | Remove `forward.prefixes`, `COGNATE_BRIDGE_FORWARD`, `Config.Forward` and the generated front doors' forward routes; package prefixes live on as PHP-owned table entries | No allow list left in any stack |
| **D. Options** | Pins in a signed cookie, the embedded Go packaging, a Caddy module, touch throttling, reading flash from a generated app: each only with a measurement or a stated need | Per option |

### Step A as built

- **What PHP does without a table:** a forward that names no table goes through
  `cognate-bridge.forward.prefixes` as before; the old Rust and Go front doors keep working.
- **Where the connector's answer differs from a front door's:** a path with a `.` or `..` segment
  is `400` (PHP's `ForwardedRequests` refuses it on every forward); a method that isn't uppercase,
  a target with `#`, a path under `index.php` or starting with `//`, and a `POST` whose method
  override can't be read exactly go to PHP; a request target Go's HTTP server can't parse (an
  invalid `%` escape) is Go's own `400`.
- **WebSockets** go to a generated app's upstream as a tunnel, with the route, a nonce and
  `X-Cognate-Replayable: 0`; a directive in answer to the upgrade is a `502`. An `Upgrade` to a
  PHP-owned route goes as a plain request, as `http_forward` sends it.
- **The flash reroute.** A generated app's session middleware peeks only for a request the
  connector sent and holds whole (`X-Cognate-Nonce`, `X-Cognate-Replayable: 1`) on a route that may
  show the flash; the session touch then reports `flash_pending` without ageing the flash
  ([bridge.md](bridge.md)), and the app answers an empty `409` with the signed reroute. The
  connector logs it (`rerouted`) and replays the held request to PHP, which renders the page with
  its flash: a failed form on a generated page comes back byte for byte as PHP alone renders it.
  A bad signature, a reroute PHP sends, which would loop, or one for a body the connector didn't
  hold is a `502`; a request the connector doesn't hold, or one that didn't come through it, keeps
  the generated app's `500` on such a page (never the page without the flash). A route that
  doesn't show the flash is answered by the generated app as before.
