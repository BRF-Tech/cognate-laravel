# The three-way bridge: PHP, Rust and Go in one app (design)

> **Status: design, decided; step 1 built.** This page is the design of the bridge between three
> live apps: the Laravel PHP app, its Laravel Rust translation and its Laravel Go translation. The
> decisions in [Decided](#decided) are binding. Step 1 (Go as a package host,
> [Phased plan](#phased-plan)) is built: [the Go package host](#the-go-package-host), and
> [PHP and Rust calling it](#calling-a-package-host), proven end to end by the medialibrary
> example. Everything else here is still a plan. The protocol it extends is
> [`cognate.bridge/1`](bridge.md#protocol-cognatebridge1).

## Contents

- [In brief](#in-brief)
- [Step 0: does Go pass anything Rust doesn't?](#step-0-does-go-pass-anything-rust-doesnt)
- [Architecture: three apps, one front door](#architecture-three-apps-one-front-door)
- [Placement: the user's choice](#placement-the-users-choice)
- [Package calls across all three](#package-calls-across-all-three)
- [The Go package host](#the-go-package-host)
- [Calling a package host](#calling-a-package-host)
- [Split web flows and PHP's session](#split-web-flows-and-phps-session)
- [Signing and transport](#signing-and-transport)
- [Failure semantics](#failure-semantics)
- [Phased plan](#phased-plan)
- [Decided](#decided)

## In brief

**Production, three ways.** One live app uses PHP, Rust and Go at once. Besides routes,
**packages** that exist in only one language are usable from the other two through the bridge, in
every direction: PHP→Go, PHP→Rust, Rust→Go and Go→Rust, next to today's Rust→PHP and Go→PHP.
Function-level calls between pieces of *converted app code* stay deferred; package calls don't.

- **Three roles.** The **front door** (Rust or Go) receives every request and routes it by the
  placement: to its own handler, to the **peer** (the other generated target) or to **PHP**, each
  as a whole request. Any code, in any of the three, can call a package in another language: the
  call goes to the package's **host**, the app written in the package's language, through
  `POST call`. Every other app is a **caller** of that package.
- **Package adapters are declared once**, in a language-neutral manifest
  (`cognate.bridge-adapters/2`, a superset of [`/1`](bridge.md#the-adapter-manifest-cognatebridge-adapters1)).
  The generator writes the host-side adapter, the host's schema (today's JSON Schema format, with
  the same digest), and a typed client for each calling language. Every adapter declares what it
  touches (the user, the tenant, the database), its timeout, whether it is idempotent, and its
  errors.
- **Errors cross as what they mean.** A validation failure, an HTTP error, a missing model or a
  refusal becomes the caller's own equivalent. Anything else is a `500` with no message unless the
  host marks it public. "No answer" is a `502`.
- **No cross-target transaction.** A package call that touches the database (`db: read|write`) is
  refused inside an open transaction, in every language. A `db: none` package may run inside one,
  because nothing is shared.
- **PHP stays the source of truth** for the session, the user, CSRF and tenant resolution.

## Step 0: does Go pass anything Rust doesn't?

Before designing calls between converted app code, the Rust and the Go differential reports were
matched request by request on every recording of two real apps (7 runs; method, URI, recorded
status, source and test name identical for every pair). Requests were classified with the rules
of the harness's own classifier ([diff.md](diff.md)): a success-path pass (the PHP primary answers
`2xx`/`3xx`), an error-path pass (the primary answers `4xx`), both `5xx`, a setup gap, or a fail.

- **Go passes no request that Rust doesn't** (Go-only = 0 in every run).
- **No judged request fails in both targets.** The requests neither target passes are ones the
  PHP primary itself answers with a `5xx`, or setup gaps.

So, on today's recordings, mixing converted app code between Rust and Go adds no passing request
over Rust alone, and function-level app-code calls have no candidate: they stay deferred. The
three-way bridge earns its place through **packages**, **user-chosen placement** and the **PHP
fallback** for routes neither target serves. Step 0 is run again after each Go-parity round; its
result decides when function-level calls come back.

## Architecture: three apps, one front door

```
browser ──▶ front door (Rust by default, or Go)
              ├─ route placed here ............▶ its own pipeline (middleware, handler, views)
              ├─ route placed in the peer .....▶ peer forward ──▶ the other target, whole request
              ├─ route placed in PHP, or a
              │  package prefix (http_forward) ▶ forward ──▶ PHP, whole request
              └─ unplaced route ...............▶ PHP (production) or 501 (measurement)

any code in any of the three ──▶ a package hosted elsewhere ──▶ its host: POST call
each target ──▶ PHP: auth/user, session/touch, session/write, context/resolve
```

- The front door registers every PHP route in PHP's order; the placement only changes which
  handler a route has. A forward (to the peer or to PHP) is registered outside every middleware
  group, as package forwards are ([`http_forward`](bridge.md#http_forward-routes-a-package-owns)).
- A target with no routes placed in it still runs when it **hosts** a package another app uses: a
  Go-only package under the `full-rust` preset needs a Go app.

| Endpoint | PHP | Rust app | Go app |
|---|---|---|---|
| `GET health` | yes | yes | yes |
| `GET schema` | yes (reflection) | yes (its hosted packages, from the manifest) | yes (likewise) |
| `POST call` | yes | yes, as a package host | yes, as a package host |
| `forward{target}` | yes: package prefixes, and routes placed in PHP | when Go is the front door | when Rust is the front door |
| `POST batch`, `POST queue/dispatch` | yes | later | later |
| `auth/user`, `session/touch`, `session/write`, `context/resolve` | **only PHP** | no | no |
| `callback/{name}` | — | yes | later |

## Placement: the user's choice

`cargo cognate place` writes `cognate/placement.json` from a preset and the evidence; the user edits
it; `cargo cognate generate --targets rust,go --placement cognate/placement.json` renders both apps
from one analysis, checks the placement and embeds its digest in both apps.

```json
{
  "format": "cognate.placement/2",
  "front_door": "rust",
  "preset": "best",
  "prefer": ["rust", "go"],
  "unplaced": "php",
  "routes": [
    {"route": "GET|HEAD /things/create", "target": "go",   "source": "user"},
    {"route": "POST /things",            "target": "rust", "source": "preset"}
  ],
  "digest": "sha256:..."
}
```

| Preset | Rule |
|---|---|
| `full-rust` | Every route whose closure qualifies in Rust → `rust`; the rest → `unplaced` |
| `full-go` | The same for Go |
| `best` | Every route → a target where its closure qualifies. Tie-break: the front door's target first (one hop less), then the other. Neither qualifies → `unplaced` |

A route **qualifies** in a target when every unit of its closure (middleware, handler, the
functions and services it calls, its views, jobs, sync listeners, policies) is `generated` there,
every recorded request of the route passes in that target's diff report, and the refusals below
don't apply. `generate` refuses a placement with reasons per route, and writes nothing:

- **not judged**: no recorded request reaches the route. Refused by default; an explicit
  per-route acknowledgement in `placement.json` allows it, and the report lists such routes in a
  section of their own;
- a `web` route in a target without the session support of [the next section](#split-web-flows-and-phps-session);
- routes one generated dispatcher matches go to one target together;
- a route the front door can't register (laravel-rust leaves out `QUERY`).

`unplaced` is `php` in production (the route is forwarded to PHP whole, through a per-route
forward allow list on the PHP side) and `501` in a measurement build.

## Package calls across all three

### Directions

| Caller → host | Client | Server |
|---|---|---|
| Rust → PHP | `PhpBridge::call_with` and typed clients | PHP `POST call` |
| Go → PHP | `bridge.Client.Call` / `CallAs[T]` | PHP `POST call` |
| PHP → Go | `Cognate\Bridge\Peer\PeerClient` and typed PHP stubs (**step 1**) | the Go host's `POST call` (**step 1**) |
| Rust → Go | `HttpBridge` toward the peer, with the peer key, and typed Rust clients (**step 1**) | the Go host's `POST call` (**step 1**) |
| PHP → Rust, Go → Rust | `PeerClient`; `bridge.Client` toward the peer | a Rust `call` endpoint (step 4) |

The caller's code can be generated (a converted handler whose PHP called the package) or written
by hand (the user's own code calling the typed stub).

### Declaring an adapter: `cognate.bridge-adapters/2`

A superset of `/1`. A `/1` file is a `/2` file whose adapters all have `host: "php"` and the
defaults below, so today's manifests keep working.

```json
{
  "format": "cognate.bridge-adapters/2",
  "adapters": [
    {
      "service": "barcode",
      "host": "go",
      "package": {"module": "example.com/acme/barcode", "version": "v1.4.0"},
      "imports": {"barcode": "example.com/acme/barcode"},
      "methods": [
        {
          "name": "encodePng",
          "description": "A PNG barcode for an order code.",
          "idempotent": true,
          "acting_as": "none",
          "context": "none",
          "db": "none",
          "timeout_ms": 2000,
          "params": [
            {"name": "text", "type": "string"},
            {"name": "size", "type": "int", "default": 256}
          ],
          "call": {"function": "barcode.EncodePNG", "ctx": true,
                   "args": [{"param": "text"}, {"param": "size"}], "returns_error": true},
          "returns": {"kind": "download", "name": {"value": "code.png"}, "type": {"value": "image/png"}},
          "errors": [
            {"is": "barcode.ErrTooLong", "code": "validation_failed", "field": "text",
             "message": "The text is too long for a barcode."}
          ]
        }
      ]
    }
  ]
}
```

| Key | Rule |
|---|---|
| `host` | `php` (default), `rust` or `go`: who serves the call |
| `package` | The Composer name (`php`), crate and version (`rust`), module and version (`go`); pinned, recorded in the report |
| `imports` | `go` only: package names to import paths |
| `call` | **`php`**: as in `/1`. **`go`**: `function` (`pkg.Func`) or `new` (`pkg.NewX`), followed by `chain`; `ctx: true` passes the call's `context.Context` (deadline, user, tenant) first; `returns_error` when the last result is an `error`. **`rust`**: `function` (`crate::path::func`) or `new` (`crate::Type::new`), followed by `chain`; `async: true` awaits; `returns_result` for `Result<T, E>` |
| `args[]` | As in `/1` (`param`, `value`, `named` for PHP), plus `{"user": "id"}`, `{"user": "attributes.<name>"}` and `{"tenant": "id"}`: the call's user and tenant passed as plain arguments, since a Go or Rust package doesn't know Laravel's user |
| `acting_as` | `none`, `optional` or `required`; `none` is the default for `rust` and `go` hosts |
| `context` | `none` or `tenant`: the call runs in the caller's tenant |
| `db` | `none`, `read` or `write`: whether the package touches the app's database. Default `write` for `php` hosts, `none` for `rust` and `go` |
| `timeout_ms` | The call's budget, end to end; at most the host's own cap |
| `idempotent` | As in `/1`: retried by clients; `true` only for reads |
| `errors[]` | Host errors mapped to a bridge code, a message and the PHP exception class callers see. `is` is `pkg.ErrX` (Go, `errors.Is`) or a type path (Rust) |

What the grammar can't say, the generator can't write: names only, no expressions. Each host
language has a deny list next to PHP's: Go refuses `os/exec`, `syscall`, `unsafe`, `plugin` and
`reflect`; Rust refuses `std::process` and `unsafe` paths.

**Types across languages.**

| Bridge type | PHP | Rust | Go |
|---|---|---|---|
| `int`, `float`, `string`, `bool` | same | `i64`, `f64`, `String`, `bool` | `int64`, `float64`, `string`, `bool` |
| `?T` | `?T` | `Option<T>` | `*T` |
| `list<T>` | `list<T>` | `Vec<T>` | `[]T` |
| `array<string, T>` | `array<string, T>` | `BTreeMap<String, T>` | `map[string]T` |
| data class | promoted-property class | struct | struct |
| backed enum | enum | enum | `type E` with constants |
| model | Eloquent model (loaded by PHP) | `<Model>Ref` | `bridge.ModelRef` |
| date | `DateTimeInterface` | `String` (RFC 3339) | `string` (RFC 3339) |
| `upload` | `UploadedFile` | `cognate::Upload` | `bridge.Upload` |
| `download` | `Cognate\Bridge\Download` | `cognate::Download` | `bridge.Download` |

A map's key order isn't part of the contract. A model parameter reaches a Rust or Go host as its
`{type, id}` reference.

### Generating

| Command | Writes |
|---|---|
| `cargo cognate bridge adapters --manifest M --host php --out app/Cognate/Adapters` | PHP adapter classes with `#[Expose]` (exists; `php` is the default host) |
| `... --host go --out <go app>/adapters` | Go functions that make exactly the manifest's calls, the registry the `call` endpoint dispatches from, and `schema.json` |
| `... --host rust --out <rust app>/src/adapters` | the same in Rust (step 4) |
| `cargo cognate bridge generate --schema S --lang rust --out DIR` | typed Rust clients (exists; `--lang` is new) |
| `... --lang php` | typed PHP stubs over `Cognate\Bridge\Peer\PeerClient` |
| `... --lang go` | typed Go clients over `Client.CallAs[T]` |
| every command with `--check` | no write; fails when stale |

A Rust or Go host's schema is written **from the manifest**, not reflected, in PHP's format and with
the same canonical digest ([Schema](bridge.md#schema)). The host serves it at `GET schema` and
returns its digest in `health`; every generated call sends the digest (`X-Cognate-Bridge-Schema`), so a
host built from another manifest answers `409 schema_mismatch`.

### Who serves `call`

The host's app, with the checks every bridge endpoint makes ([Security model](bridge.md#security-model)):

- an unsigned request answers the same `404` as an unknown path;
- only a Unix socket, loopback or a listed CIDR, and never a request with a forwarding header;
- size limits;
- a signature within ±30 s, and a nonce used once, in a store **shared across the host's
  processes**: a host refuses to boot on a per-process store;
- a signed answer bound to the request's nonce;
- strict argument decoding: unknown or missing arguments and wrong types are
  `422 invalid_arguments`.

Only the registry's methods exist: anything else is `404 not_exposed`, the same answer whether the
name exists or not.

### Errors and exceptions across languages

On the wire, the error envelope and codes are the bridge's ([Responses](bridge.md#responses)):
`{"ok": false, "error": {code, message, exception, trace_id, details}}`. The envelope gains
`exception_chain`: the PHP class, its parents and its interfaces. Two new codes:
`deadline_exceeded` (`504`) and `peer_loop` (`508`).

| Raised in the host | PHP host | Go host | Wire |
|---|---|---|---|
| validation failure | `ValidationException` | `bridge.ValidationError`, or a manifest `errors` entry | `422 validation_failed`, `details.errors` |
| HTTP error | `abort()`, `HttpExceptionInterface` | `bridge.HTTPError{Status, Message}` | its status, `http_error`, its message |
| missing model | `ModelNotFoundException` | the adapter's model load | `404 model_not_found` |
| refusal | `AuthorizationException` | `bridge.Forbidden` | `403 forbidden` |
| a declared error | (none needed) | `errors.Is(err, pkg.ErrX)` | the declared code, message and PHP class |
| a public message | `PublicException` | an error with `PublicMessage() string` | `500 application_error` with the message |
| anything else | any `Throwable` | a returned `error`; a **panic**, recovered at the adapter boundary only | `500 application_error`, a trace ID, no message |

The Go adapter boundary is the host's single recover point for *package* code; the full panic and
stack go to the host's log, and the caller gets a signed `500` instead of a torn connection.

**In the caller**, a code becomes the caller's own equivalent, the same in all three languages:

| Wire | PHP caller | Rust caller | Go caller |
|---|---|---|---|
| `validation_failed` | `ValidationException` with the bag | the target's validation error | `*php.Exception` of `Illuminate\Validation\ValidationException` |
| `http_error` | `abort($status, $message)` | the target's abort | `php.HTTP(status, message)` |
| `model_not_found`, `forbidden`, `unauthenticated` | Laravel's exceptions | the target's equivalents | `*php.Exception` of those classes |
| `application_error` | `500` | `500` | `500` |
| no usable answer (transport, timeout, unsigned, `deadline_exceeded`, `schema_mismatch`) | `502` | `502` | `502` |

A host's uncaught error is `500` in every caller, as if the package had thrown locally. This
changes the Rust client's answer to a PHP method that threw, which was `502`.

### Timeouts, deadlines, retries, idempotency

- **One budget per call**: the manifest's `timeout_ms`, at most the client's own timeout. The
  host stops before the caller gives up: Go hands the call's `context.Context`, which carries the
  deadline, to the package (`ctx: true`).
- **Deadlines propagate.** The signed call body carries `scope.deadline` (absolute, Unix
  milliseconds). A nested call gets the smaller of its own budget and what is left. A host refuses
  a call whose deadline has passed with `504 deadline_exceeded`, before the package runs.
- **Retries** only for `idempotent: true` methods or calls with an `Idempotency-Key`, with a new
  nonce each time.
- **Idempotency keys.** The host keeps outcomes in its shared store, scoped to the acting user and
  the tenant. A repeat while the first runs gets `409 idempotency_in_progress`; the same key with
  other arguments gets `422 idempotency_key_reused`.
- Queued package calls for Go- or Rust-hosted packages are not in this design yet.

### The user and the tenant

- **User** (`acting_as`). The caller passes the user it already resolved from PHP (a target's
  `PhpUser`, or PHP's current user). It travels in the signed body: `{guard, id}` for a PHP host;
  `{guard, id, attributes}` for a Rust or Go host, which hands it to the adapter through
  `{"user": ...}` arguments or the context. `required` without a user is `401 unauthenticated` at
  the host and refused by the generated client before sending. No user ever comes from a header.
- **Tenant** (`context: tenant`). The body carries `{"tenant": {"id", "data"}}`, where `data`
  never holds credentials. A Rust or Go host with `db: none` passes the ID on (`{"tenant": "id"}`).
  An adapter can't start a tenant for its caller.

### No cross-target transaction

A host runs on its own connections, and a transaction lives in one process. So:

- **`db: none`: allowed inside a transaction.** The package shares nothing with it. A Go host
  enforces the declaration by giving the adapter a context without a database: any use panics,
  and the boundary turns that into a `500`. A Rust host relies on the manifest.
- **`db: read` or `write`: refused inside a transaction, before sending**, in every caller: a
  read wouldn't see the caller's uncommitted rows, and a write wouldn't roll back with it. PHP
  checks the connections' transaction level, Rust whether a transaction frame is open, Go
  `db.InTransaction(ctx)`. The refusal is a loud `500`.

### Call chains

The signed body carries `scope.chain`: the apps already waiting on this call, outermost first
(`php`, `rust`, `go`). A host whose name is already in the chain refuses with `508 peer_loop`, and
so does a caller that would send to one (`php` → `go` → `php`): the waiting app's workers may all be
busy waiting, so the loop could deadlock. At most one hop per app.

### Files

Uploads and downloads work as between Rust and PHP today: the signed JSON names each part with its
size and SHA-256, and a download's bytes are signed with their metadata.

## The Go package host

Step 1's host, as built: `bridge.Host` in the Go module (`go/bridge`), an `http.Handler` for a
listener of its own (a Unix socket or loopback), never a route of the app's router, so no
middleware runs before it.

```go
host, err := bridge.NewHost(bridge.HostConfig{
    Store:      dbCacheStore,      // shared by every process of the host: database or redis
    AppContext: app.Context,       // only for methods with db: read or write
}, os.Getenv("APP_KEY"), adapters.Adapters())   // written by `cargo cognate bridge adapters --host go`
listener, _ := net.Listen("unix", "/run/app/go-packages.sock")
http.Serve(listener, host)
```

| `HostConfig` | Default | |
|---|---|---|
| `Name` | `go` | the host's name in call chains |
| `Audience` | `laravel-go` | the key audience callers sign for |
| `Prefix` | `_cognate-bridge` | the routes' prefix |
| `Allow` | `unix`, `loopback` | who may call: a Unix socket's peer, loopback, CIDRs |
| `MaxBody` | 1 MiB | the largest request body |
| `MaxSkew` | 30 s | how far a request's timestamp may be from the clock |
| `Timeout` | 10 s | a call's budget when its method declares none |
| `MaxTimeout` | 60 s | the cap on every budget |
| `IdempotencyTTL` | 10 min | how long an `Idempotency-Key`'s outcome is kept |
| `Store` | none (required) | nonces and `Idempotency-Key` outcomes |
| `PreviousKeys` | none | earlier `APP_KEY` values that still verify |
| `AppContext` | none | the app's scope for methods that touch the database |
| `Logger` | `slog.Default()` | what the host withholds from callers: package errors, panics with their stacks |

**It refuses to start** without a store shared by its processes (Laravel Go's database and Redis
stores are; the memory and discard stores aren't; a failover store can't be told, and an unknown
type isn't trusted: `bridge.SharedStore(store)` declares one, for a store that really is shared or
a host that runs as one process), with a schema whose digest doesn't match its content, with a
registry and a schema that name different methods, and with a method that touches the database
but no `AppContext`.

**Endpoints.** `GET health` answers `{protocol, host, audience, schema_digest,
max_execution_time: 0, max_timeout_ms, session_cookie: ""}`; `GET schema` the schema; `POST call`
the call, as below. Any other path is `404 not_found`, the same answer as a request without the
signature headers; a wrong method is `405`.

**A call's body**: `{service, method, args, acting_as?, tenant?, scope?}`.

- `args`: the method's arguments by name, decoded strictly: an `int` takes a JSON integer only
  (not `2.0` or `"2"`), a `float` any number, a nullable type `null` too, lists and maps their
  item type; an unknown, a missing or a mistyped argument is `422 invalid_arguments`, naming it.
- `acting_as`: `{guard?, id, attributes?}` (attributes are scalars). Refused for a method with
  `acting_as: none` (`422 invalid_acting_as`); required by one with `required`
  (`401 unauthenticated`).
- `tenant`: `{id, data?}` (`data` holds scalars only). Required by a method with
  `context: tenant` (`422 invalid_context`); dropped for one with `none`. PHP's `context` map is
  refused (`422 invalid_context`): a Go host knows only the caller's tenant.
- `scope`: `{deadline?, chain?}`. A deadline (Unix milliseconds) already passed is
  `504 deadline_exceeded` before the package runs; a chain that names the host is
  `508 peer_loop`. Chain entries are plain lowercase names, at most 16.
- An `X-Cognate-Bridge-Schema` other than the host's digest is `409 schema_mismatch`. Files (multipart
  calls) aren't carried to Go hosts yet (`422`).

**Running.** Each call runs in its own goroutine with a context whose deadline is the smallest of
the method's budget (`timeout_ms`, else `Timeout`), `MaxTimeout` and the caller's
`scope.deadline`; the context also ends when the caller goes away. A call that doesn't finish in
time answers `504 deadline_exceeded`, even when its package ignores the context. A method with
`db: none` gets a context without the app's scope, so any database use panics in Laravel Go
(`db.From`) and fails the call; `db: read` and `write` get `AppContext`. A panic in the package is
recovered there, logged with its stack and a trace ID, and answered as a signed
`500 application_error` with the trace ID and no message.

**Errors** cross as the table of [Errors and exceptions](#errors-and-exceptions-across-languages)
says: a declared error (`errors.Is`), then `*bridge.ValidationError`, `*bridge.HTTPError`,
`bridge.ErrForbidden`, `bridge.ErrModelNotFound`, `bridge.ErrUnauthenticated`, then an error with
`PublicMessage()`, else a `500 application_error` whose message is withheld. Every error answer
has `exception_chain`: the PHP class callers see, its parents and its interfaces (empty when the
host names no class).

**Idempotency keys** are kept in the store for `IdempotencyTTL`, scoped to the service, the
method, the key, the acting user and the tenant, and matched on the call without its `scope` (a
retry carries a new deadline). Successes and `application_error` outcomes are kept, refusals
aren't. A download can't carry a key.

**Inside a call**, `bridge.UserFrom(ctx)`, `bridge.TenantFrom(ctx)` and `bridge.ChainFrom(ctx)`
tell the user, the tenant and the chain (the caller's, then the host). A call the package makes to
PHP with the Go client carries that scope on (the chain, the deadline) and is refused before
sending when PHP is already in the chain (`*bridge.LoopError`, `508`).

## Calling a package host

### Generating the host's files and the callers' clients

```sh
# the Go host: adapters.go (the calls and the registry) and schema.json, in the Go package adapters
cargo cognate bridge adapters --manifest cognate/bridge-adapters.json --host go --out go/adapters
# the callers: typed PHP stubs and a typed Rust module, from the host's schema
cargo cognate bridge generate --schema go/adapters/schema.json --lang php --namespace 'App\Cognate\Peers\Go' --out app/Cognate/Peers/Go
cargo cognate bridge generate --schema go/adapters/schema.json --out src/textkit
# in CI, each with --check
```

The generated Go code reads each argument strictly (`bridge.Arg[T]`), makes exactly the
manifest's call, and assigns the result to a variable of its declared type, so a package whose
signature differs from the manifest doesn't compile. A method's budget, its database rule and its
tenant rule travel in the schema (`timeout_ms`, `db`, `context`), and both callers' generated
clients apply them. The end-to-end test's package, manifest, generated files and host command
are in `go/bridge/peertest`.

### From PHP: `PeerClient`

```php
// config/cognate-bridge.php
'peers' => [
    'go' => ['url' => 'unix:///run/app/go-packages.sock', 'audience' => 'laravel-go'],
],
```

```php
$badge = app(\App\Cognate\Peers\Go\TextkitClient::class)->badge('ORDER-7');   // a Download
$total = $textkit->with((new PeerOptions)->idempotencyKey('order-7'))->tally('orders');
```

`Cognate\Bridge\Peer\PeerClient` follows `CallbackClient`'s transport rules (the same
`Cognate\Bridge\Transport\Destination` and curl settings: a Unix socket, plain HTTP to loopback
only, HTTPS elsewhere, no redirects).

- **Signing.** Every call is signed with the host's audience key and carries `scope`: the
  deadline (the smaller of its budget and what is left of the call PHP is serving) and the chain
  (PHP last). The answer must be signed for the call's nonce.
- **Refused before sending:**
  - a call to an app already in the chain (`PeerLoop`, 508);
  - a `db: read|write` call while any open connection's `transactionLevel()` is above 0
    (`TransactionOpen`, 500);
  - a call that needs a user without one (`AuthenticationException`);
  - a call that needs a tenant outside one.
- **The user** is the guard's current user, unless the options name one. It is sent as
  `{guard, id, attributes}`, with only `cognate-bridge.auth.attributes` and never `$hidden`.
- **The tenant** is the options' one, or stancl/tenancy's current tenant.
- **Answers** become PHP's own exceptions. PHP never instantiates a class a host names:
  `application_error` is a `PeerCallFailed` (500) whose `isA($class)` matches the host's
  `exception_chain`.
- **Retries.** Only idempotent calls and calls with an `Idempotency-Key` are repeated, after a
  transport failure or a 503, with a new nonce each time.
- **On the PHP host,** `POST call` reads a caller's `scope` too: it refuses a passed deadline
  (504) and a chain that names PHP (508), and its own package calls carry the scope on.

### From Rust: `HttpBridge::peer`

```rust
let go = HttpBridge::peer(BridgeConfig::new("unix:///run/app/go-packages.sock"), &app_key, cognate::protocol::AUDIENCE_GO)?;
go.check_host(textkit::SCHEMA_DIGEST).await?;               // the boot check: protocol and schema
let shouted = textkit::textkit(&go).shout("hi", Some(2)).await?;
```

The generated typed client takes it like any bridge.

- **What a call carries.** The client signs with the audience's key, and sends the caller's
  tenant (`with_context`, the only context a package host takes), the acting user with its
  attributes, and `scope` (deadline, chain `["rust"]`).
- **What it refuses before sending:**
  - a `db: read|write` call inside an open transaction (`BridgeError::TransactionOpen`). This
    needs cognate's `database` feature; without it such a call is refused outright, because the
    client can't tell;
  - files;
  - batches and queued calls.
- **Behaviour change:** a host's uncaught error is `BridgeError::Application`. In a Laravel Rust
  app it renders 500, as `TransactionOpen` does; every other bridge error stays 502. PHP's
  `application_error` counts too: a PHP method that threw was 502 before.

## Split web flows and PHP's session

A `web` route can be placed in a target only when the target speaks PHP's session through the
bridge (`session/touch`, `session/write`). Decided for now: `session/touch` never ages a non-empty
flash, and answers only a `flash_pending` bit; with it set, the front door forwards that request
whole to PHP over `http_forward`, so PHP renders and consumes the flash itself. No session attribute
leaves PHP for this. A later `read` extension of `session/touch` (the flash keys, the previous URL
and the intended URL a route proves it uses) remains the path for split web flows that must render
flash in a converted page; a synthetic end-to-end test of validation errors, old input, `with()`,
named bags and `intended()` across placements is the release gate for any release that places
`web` routes in two apps.

## Signing and transport

- **Keys.** Calls and forwards to a Rust or Go app use a key of their own audience:
  `HMAC-SHA256(APP_KEY bytes, "cognate-bridge/v1/peer/<audience>")`, with audience `laravel-rust`
  or `laravel-go`. Calls to PHP keep `cognate-bridge/v1`. Every key derivation takes the context
  text as a parameter; the payloads signed under a key are the ones of [Signing](bridge.md#signing).
  A key of one audience signs nothing for another.
- **Vectors.** The shared vectors file (`php/tests/fixtures/bridge-vectors.json`) has a `peer`
  section: both derived keys and, per audience, a request, a response, a forward, a forward answer,
  a call with `scope` and a download. The PHP, Rust and Go suites all check it.
- **Nonces.** Each server refuses to boot on a per-process store.
- **Transport**: a Unix socket or loopback HTTP/1.1. `COGNATE_PEER_*` variables configure the
  peer; `COGNATE_BRIDGE_*` keep meaning PHP. PHP's `PeerClient` follows `CallbackClient`'s rules: a
  Unix socket, plain HTTP to loopback only, HTTPS elsewhere, no redirects.

## Failure semantics

A peer that is down gives `502`, with no failover; digest mismatches stop the boot; re-entry is
refused. For package calls:

| Situation | Behaviour |
|---|---|
| Host down, timeout, unsigned or cut-short answer | the caller's "no answer" error, `502` |
| Deadline passed before the host starts | `504 deadline_exceeded`, nothing run |
| `db: read`/`write` call inside an open transaction | refused before sending, a loud `500` |
| A chain loop | `508 peer_loop`, refused before sending where the caller sees it |
| A schema digest mismatch | `409 schema_mismatch` → the caller's `502`; the boot check catches it earlier |
| A Go or Rust package panics | `500 application_error` with a trace ID, the stack in the host's log |
| A host error the manifest doesn't declare | `500`, message withheld unless public |

## Phased plan

| Step | What | Done when |
|---|---|---|
| 0. Measurement | Done; re-run after each Go-parity round | — |
| **1. Go as a package host** | Peer keys and vectors in all three signers. In Go: `health`, `schema`, `call` on its own listener, refusing a per-process nonce store. `bridge adapters --host go` and manifest `/2`. `bridge generate --lang php`, PHP's `PeerClient` and stub; Rust's generator on a Go host's schema. Scope (`chain`, `deadline`, user, tenant), the error mapping, the transaction refusals. A synthetic Go package fixture | PHP→Go and Rust→Go calls pass: results, every error kind, timeout and deadline, idempotency, a user, a tenant, refusal inside a transaction for `db: write` and success for `db: none`, a chain loop refused |
| 2. Session | `session/touch`'s `flash_pending`; the Go target's session support | the split-web-flow e2e green |
| 3. Placement and forwarding | `place`, presets, refusals; the peer receivers; PHP's per-route forward allow list; `unplaced: php` | a mixed app passes `cargo cognate diff` with no regression against pure Rust |
| 4. Rust as a package host, Go as a front door | Rust `call`/`schema`, `--host rust`, `--lang go` | PHP→Rust and Go→Rust calls as in step 1 |
| 5. Later | queued package calls, `batch` to peers, transaction checks in generated Rust adapter calls, app-code calls between targets if a later step 0 shows any | each with its own gate |

## Decided

1. **Routes no recording reaches** are refused by default. An explicit per-route acknowledgement in
   `placement.json` allows one; the report lists such routes in a section of their own.
2. **Unplaced routes in production** are forwarded to PHP, which keeps a per-route forward allow
   list.
3. **A host's uncaught error** is `500` in every caller, as if the package had thrown locally. This
   changes Rust's `502` for PHP adapter errors.
4. **Go and Rust package panics** are recovered at the adapter boundary into a signed `500`.
5. **`db: none` inside a transaction** is allowed (enforced in Go, trusted from the manifest in
   Rust); `db: read|write` calls inside a transaction are refused in every language.
6. **Readable flash keys**: `errors`, `_old_input` and generator-proved keys such as `status`.
7. **Dispatcher groups**: one target per dispatcher for now.
8. **First host direction**: the Go host first (PHP→Go, Rust→Go).
9. **The split-web-flow e2e is a release gate** for any release that places `web` routes in two
   apps.
10. Also decided: a front door, Rust by default; a peer that is down gives `502` with no
    failover; per-audience peer keys, with PHP's own audience binding left to a later bridge
    version; no server boots without a shared nonce store.
