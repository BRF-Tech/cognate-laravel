# The Go target: Laravel PHP → Laravel Go

`cargo cognate-go generate` writes a [Laravel Go](https://laravel.com/go/docs) app from a Laravel PHP
app. It uses the same facts, rules and report as the [Laravel Rust generator](generate.md): no LLM is
involved, what can't be translated answers `501 Not Implemented`, and a translated route is a candidate
until the [comparison with PHP](diff.md) passes.

This page describes what is particular to Go. The rules both targets share are in
[generate.md](generate.md). Go covers less than Rust today:
[what it doesn't render yet](#what-the-laravel-go-target-doesnt-render-yet).

## Contents

1. [Using it](#using-it)
2. [How it differs from the Rust target](#how-it-differs-from-the-rust-target)
3. [The pinned target](#the-pinned-target)
4. [How the Go target uses Cognate](#how-the-go-target-uses-cognate)
5. [The Laravel Go target](#the-laravel-go-target)
6. [IR → Laravel Go](#ir--laravel-go)
7. [What Laravel Go doesn't have](#what-laravel-go-doesnt-have)
8. [Where Laravel Go's defaults differ from PHP](#where-laravel-gos-defaults-differ-from-php)
9. [The services and the islands in Go](#the-services-and-the-islands-in-go)
10. [What the Laravel Go target doesn't render yet](#what-the-laravel-go-target-doesnt-render-yet)
11. [Compatibility kit, Go side](#compatibility-kit-go-side)
12. [The bridge's Go client](#the-bridges-go-client)

## Using it

[Getting started](getting-started.md) builds the command and translates a sample app. For your own
app, collect the facts and the audit first, then:

```sh
cargo cognate-go generate path/to/app \
  --php-facts php-facts.json \
  --audit audit.json \
  --database pgsql:app_db \
  --php=8.4 \
  --out ../app-go

cd ../app-go
go mod download github.com/brf-tech/cognate-laravel/go   # once; not when go.mod doesn't require it
go build ./...
```

The inputs and options are those of [`cargo cognate generate`](generate.md#inputs), with these
differences:

| Option | What it does |
|---|---|
| `--cognate-go-path <DIR>` | Takes the bridge client from this path (the repository's `go/`), written into `go.mod` as a `replace`. Without it, `go.mod` requires the module at the command's own version, and `go.sum` needs [one more command](#the-laravel-go-target). It replaces `--cognate-path`. |
| `--all-gaps` | Lists every statement's gap of a body in the report, not only the first. The generated code is the same. |
| `--out <DIR>` | Defaults to `./cognate-go-generated`. |

A route that may answer 501 [is left to PHP](generate.md#routes-left-to-php), as in Rust, unless the app is
generated with `--untranslated=501`.

Read `cognate/report.json` first: it names what was generated, what answers 501 and why. Then compare
the app with PHP. `cargo cognate diff` takes a base URL as the candidate, so it judges a Go app with
the same recordings as a Rust one ([Differential testing](diff.md)).

## How it differs from the Rust target

Both targets render the same analysis of the PHP app. They differ in what they can render, and in the
shape of the code:

- **Coverage.** Console commands, policy classes and config sections aren't rendered in Go, nor are
  morph relations. [Queued jobs](#queued-jobs) and the HTTP client are rendered in part. A many-to-many relation is written, loaded and shown in
  JSON.
- **JSON bytes.** The Go app writes PHP's JSON escapes. The Rust app writes the same values with
  literal slashes and UTF-8 ([JSON response bytes](#json-response-bytes)).
- **Exceptions.** A PHP throwable is a panic recovered at one boundary, not a `Result`
  ([Throwables](#throwables-are-panics-at-one-boundary)).
- **Objects and arrays.** An object is a pointer, which gives PHP's identity and in-place writes. An
  array is never changed once built, so a copy costs nothing.
- **Expressions.** PHP's `?:`, `??` and `match` become function literals called in place, because Go
  has no block expressions.
- **Names.** Go has one namespace per type for methods, so interface methods are `I_<name>` wrappers.
  An enum is `type E int` with methods, and an optional scalar is a pointer.
- **Unused variables** are compile errors in Go, so a declaration is followed by `_ = x`.
- **Request state**, such as attributes, the tenant and the clock, rides on the request's context.

## The pinned target

| | |
|---|---|
| Module | `go.laravel.com` |
| Version | **v0.5.0** (`require go.laravel.com v0.5.0` in every generated `go.mod`) |
| Source | `github.com/laravel/go-framework` at tag `v0.5.0` |
| Checksums | `crates/cognate-go-gen/templates/laravel-go/go.sum` contains checksums for the module and its `go.mod`. |
| Go | The framework requires Go 1.27 (`go.mod`). The build image uses Go 1.27.4 (`docker/cognate-go-dev/Dockerfile`). |
| Target ID | `laravel-go` |

`cargo cognate-go version` prints the CLI version followed by `laravel-go (go.laravel.com v0.5.0)`.
The generator uses `LARAVEL_GO` in `crates/cognate-go-gen/src/target/laravel_go.rs` for the
framework release in the generated module and the report.

**Reading a generation report.** In `cognate/report.json`, `schema` is `cognate.generate/2`.
Use `target.id` to identify the target and `target.version` to check the exact dependency.
The Go target serializes as `{"id": "laravel-go", "version": "go.laravel.com v0.5.0"}`.
For `cognate.generate/1`, recognize both `laravel-go-0.2` and `laravel-go-0.4` and read
the original release from `target.laravel_rust`. See the [report migration table](generate.md#the-report-cognategenerate2).

**Upgrading to v0.5.0.** Regenerate the app and its `go.sum` together. Generated code needs no
edits. A query outside a transaction now runs once more when its connection was lost, so a write can
apply twice, as in PHP. Starting a transaction isn't repeated. See
[Lost database connections](generate.md#lost-database-connections).

## How the Go target uses Cognate

The Go target is a second renderer over the same analysis. It has no copy of the shared parts:

| Shared part | Where it lives | How the Go target uses it |
|---|---|---|
| PHP facts (`cognate.php-facts/1`) and `audit.json` | `php/bin/cognate-facts`, `crates/cognate-audit` | the same files are its input |
| PHP parsing, the schema, the decisions, `--decisions`, `--diff`, the report | `crates/cognate-gen` | `analyze` builds a target-neutral IR; `crates/cognate-go-gen` implements `cognate_gen::target::Target` over it. The report counts the code each target wrote |
| Recording and comparison (`cognate.diff/1`) | `crates/cognate-diff`, `php/bin/cognate-diff` | as is: a candidate is a base URL, and the generated app implements the replay headers (`X-Cognate-Replay-*`) |
| The bridge's PHP package and protocol `cognate.bridge/1` | `php/src`, [bridge.md](bridge.md) | the same Composer package, called by a Go client |
| The compatibility kit's PHP harness and fixtures | `compat/` | read by the Go tests as they are |

Some decisions in the IR follow what Laravel Rust can do, such as which routes share a dispatcher and
which bodies stop at a run-time gap. The Go target takes them as they are and adds its own gaps where
Laravel Go can do less.

## The Laravel Go target

The generated app follows the Laravel Go skeleton (`docs/structure.md`): module path `app`
(`docs/structure.md`), `main.go` calling `laravel.Run(bootstrap.Options())`
(`docs/structure.md`, `command.go`), explicit registration lists in `bootstrap.Options` (no
directory scanning, `docs/structure.md`), views embedded from `resources/views`
(`laravel.go`). No code generation step and no cgo: the module has no `go:generate`
directive and no `import "C"`; SQLite is `modernc.org/sqlite` (`db/sqlite/sqlite.go`), pure Go.

`cargo cognate-go generate` (`crates/cargo-cognate-go`) takes `cargo cognate generate`'s inputs and options
(`--php-facts --audit --database/--schema/--pg-schema/--tenant-database --out --name --decisions --diff`) plus
`--cognate-go-path`. It runs `cognate_gen`'s `load` and `analyze`, renders the analysis with
`cognate_go_gen::LaravelGo` (a `cognate_gen::target::Target`, id `laravel-go`), adds the target's
own gaps and review entries to the report (`cognate_go_gen::notes`), and writes with `cognate_gen::write`
(`cognate/report.json`, `cognate/schema.json`, `cognate/review.json`), so the report has the same
format for both targets.

Rust callers can import `cognate_go_gen::LaravelGo` or `cognate_go_gen::target::laravel_go::LaravelGo`.
Both `cognate_go_gen::LaravelGo02` and `cognate_go_gen::target::laravel_go_0_2::LaravelGo02`
temporarily alias the current target. Import `cognate_gen::target::Target` to call
`target.version()`. For a Rust report value, call `report.target.version()`.
Custom targets still implement `laravel_rust()` during the transition.

Below, `templates/..` is `crates/cognate-go-gen/templates/laravel-go/..` and `golden/<app>/..` is
`crates/cognate-go-gen/tests/golden/<app>/..`.

| Path | What |
|---|---|
| `go.mod` | `module app`, `go 1.27`, `require go.laravel.com v0.5.0`. With the bridge, also `require github.com/brf-tech/cognate-laravel/go` at the command's own version, or `v0.0.0` and a `replace` directive with `--cognate-go-path`. |
| `go.sum` | the pinned module set (a template, checked once against sum.golang.org; builds run with `GOFLAGS=-mod=readonly`). It has no checksum for `github.com/brf-tech/cognate-laravel/go`: without `--cognate-go-path`, add it once with `go mod download github.com/brf-tech/cognate-laravel/go` |
| `main.go` | `laravel.Run(bootstrap.Options())` (`command.go`) |
| `bootstrap/app.go` | `Options()`: routes, the IR's driver, `migrations.All`, `models.Morphs`, `Configure`, the middleware stacks, `Errors.Render = php.Render`; the replay shim's act-as loader |
| `routes/{web,api,bare}.go` | `Routes.Web/API/Bare` (`laravel.go`); `php.Params(handler, names...)` adapts a generated handler to Laravel Go's path values |
| `handlers/*.go` | one file per PHP controller; `func(r *web.Request, params []string) *web.Response` |
| `handlers/{health,storage,route_redirects}.go` | PHP's `/up` page, the served local disks and `Route::redirect()`, when the app has them |
| `routes/{cognate,flash}.go` | each route's PHP route ID, for the connector, and the routes that may show PHP's flash |
| `handlers/app_code.go` | the app's own methods its handlers call (`app_fns`): `App<Name>(r, params...) (T, error)`; one that may start a tenant returns the request first, `(*web.Request, T, error)` ([below](#the-bridge-and-tenants-in-the-generated-app)) |
| `handlers/middleware.go` | the app's own middleware whose `handle()` was translated: `Middleware<Module>` (a `web.Middleware`), or `Middleware<Module>(params ...string)` for one with parameters |
| `services/<module>.go` | the application services (php_ir, [below](#the-services-and-the-islands-in-go)), package `services` |
| `phprt/*.go` | PHP's value semantics for the services (templates; `phprt/config_app.go` is generated from the app's config) |
| `bridgeapp/{bridge,tenancy,guards}.go` | the bridge's client; stancl/tenancy's tenants; PHP-only session guards |
| `inputs/*.go` | per inline `validate()`, its rules as PHP wrote them (`php.RuleSet`) and `Validate<Name>(r)`, which returns the validated array (`php.Validated`) |
| `models/*.go` | one model each: `db` tags, `TableName()`, relation fields, `PHPArray()` (Eloquent's toArray()) |
| `database/migrations/migrations.go` | the base schema as the live DDL |
| `resources/{views,errors}/*.tmpl`, `resources/resources.go` | converted Blade views, embedded |
| `php/*.go` | the PHP-behaviour runtime for handlers (templates, not per app); `php/error_callbacks.go` is generated ([below](#the-apps-withexceptions-callbacks-error_ir)) |
| `cognate/php/cognate-bridge.php` | the PHP configuration for the generated Go application, including services only for emitted adapter calls |
| `cognate/cognate-diff.toml` | `clock = "recorded"` |

## IR → Laravel Go

The tables compare each IR construct (`crates/cognate-gen/src/ir.rs`, `body.rs`) with its Laravel Go
API, and say how the generated code handles differences the comparison sees: the status, some headers
(`content-type`, `location`, `content-disposition`, `www-authenticate`, `set-cookie`), the body and
the database changes per table. File names such as `web/response.go` are in the framework's source.

### App, configuration, database

| IR | Laravel Go | Where PHP differs, and what the generated code does |
| --- | --- | --- |
| `App` | `main.go`: `laravel.Run(bootstrap.Options())` (`command.go`); `laravel.Options` (`laravel.go`); `Routes{Web, API, APIPrefix, Bare, Health}` (`laravel.go`) | `.env` is loaded by `Run`, process variables take precedence (`config/env.go`) |
| `Driver` | `Options.Drivers` opt-in (`laravel.go`): `db/postgres` (pgx v5.12, `db/postgres/postgres.go`), `db/sqlite` (`modernc.org/sqlite`, `db/sqlite/sqlite.go`), `db/mysql` for MySQL 8.4 | Laravel Go reads `DATABASE_URL`, `DB_CONNECTION`, `DB_TIME_PRECISION`, ... and never `DB_HOST`/`DB_DATABASE` (`config/database.go`): the generated config builds the URL from PHP's `DB_*` names. Timestamps are written to the second, as PHP writes them (default: microseconds). Laravel Go enables sticky reads by default. For a split connection, the generated app [defaults to replica reads or requires an explicit `DB_STICKY`](generate.md#reads-after-writes) according to the PHP configuration. |
| `timezone` | none: Laravel Go uses the server's zone (`docs/time.md`, `internal/scope/clock.go`) | the generated clock carries `app.timezone` itself (`php.Zone`) |
| `Migration` | `db.Migration{Name, Run, NoTransaction}` (`db/migrate.go`) in `Options.Migrations`; `migrations(id, migration, batch)`, the same table as PHP (`db/migrate.go`); no down migrations (`docs/migrations.md`) | a PHP migration name counts as run on both sides, as with Laravel Rust; `migrate:fresh` drops `current_schema()`'s tables (`db/schema.go`), so the generated app refuses it on [PHP's database](generate.md#the-base-migration); PostgreSQL `timestamps()` is `timestamp(6)` (`db/schema_grammar.go`), PHP `timestamp(0)`: the base migration writes the live column types |

### MySQL connections

The [MySQL 8.4 base migration](generate.md#mysql-84-base-migrations) uses the same statements
as the Rust target. Laravel Go 0.5.0 sets `time_zone` to UTC in `db/mysql/mysql.go:56`.
The generated bootstrap restores the PHP connection's setting or the server default through
`Database.Init` on every physical connection (`db/db.go:254`), including after a reconnect.

For MySQL, the generated app counts changed rows on update. To return a newly inserted
model it calls `InsertGetID` and reads the row by that ID. The ID comes from the insert
result itself, so the read does not depend on session state in the connection pool.
Laravel Go 0.5.0's `InsertReturning` requires a database that supports `RETURNING`
(`db/write.go`).

### Models and queries

| IR | Laravel Go | Where PHP differs, and what the generated code does |
| --- | --- | --- |
| `Model` | a struct with an `ID` field, `db:"col"` tags, `TableName()` (`model/model.go`) | composite keys are unsupported (`model/model.go`) and reported as a gap; UUID/ULID keys (`model/model.go`) |
| `Field` nullable | pointer fields (`docs/models.md`); NULL into a non-pointer fails the scan (`db/values.go`) | — |
| `Field` default | `db:",default"` (zero value left to the database, `model/write.go`) | without it `Create` writes Go's zero value over the column default: every column with a database default gets the tag |
| casts | `bool`, `db.JSON[T]` (`db/json_column.go`), `time.Time`, `date.Date` (`date/civil.go`), `numeric.Decimal` (`numeric/numeric.go`), named string types as enums (`docs/models.md`), `crypt.Encrypted[T]` (`crypt/encrypted.go`) | no `hashed` cast: the generated write is `php.HashedCast` (php/casts.go), PHP's `castAttributeAsHashedString` (a hash PHP recognizes kept when its bcrypt cost is within `BCRYPT_ROUNDS`, else `hash.Make`, `hash/hash.go`). The model holds an `encrypted` (text) cast's stored payload as a string: a write encrypts it (`php.Encrypt`, `crypt.EncryptString`) and a read decrypts it (`php.Decrypt`), as the Rust target does; the compatibility kit's vectors prove both formats (PHP's payloads and hashes in php_test.go). A payload Laravel Go can't decrypt, a value longer than bcrypt's 72 bytes (Laravel Go refuses it, PHP's hasher may not) and a missing key fail closed (501). `Encrypted[T]` isn't used: it refuses JSON (`crypt/encrypted.go`); an encrypted field stays out of the model's JSON on both targets; a JSON column with an `array` or `json` cast is written with `json_encode()`'s bytes (`php.JSONCast`), and any other cast of one leaves the column out |
| timestamps | only columns named `created_at`/`updated_at` (`model/model.go`), written in UTC from the application clock (`model/model.go`) | the application clock can't be frozen per request: the generated code sets both from its own clock on every write PHP stamps, as the Rust target does; a row of a model PHP doesn't stamp is updated through its table (`db.Table`), since a model query sets `updated_at` itself (`model/query.go`); custom timestamp names are a gap |
| JSON of a model | `json` tags, `json:"-"` hides (`docs/models.md`); `time.Time` prints RFC 3339 without trailing zeros (`docs/model-relationships.md`) | PHP prints `2024-01-01T00:00:00.000000Z`: a generated time type with PHP's `MarshalJSON`; no `$appends`/accessors (`docs/models.md`): a column with an accessor or a mutator is left out, and a model's JSON that shows an appended attribute, goes through the model's own `serializeDate()`/`toArray()` (or another `Arrayable` method) or whose own code hides or shows a column makes the statement a 501; a column the model leaves out (a PostgreSQL `timestamp with time zone` outside a fixed-UTC app, an unmapped type) makes the statement a 501 unless PHP's JSON hides it too ([Models](generate.md#models)); a relation PHP loads with a statement (`$post->load('comments');`), by reading it or inside another function answers 501 ([Relations in a model's JSON](generate.md#relations-in-a-models-json)) |
| `Relation` | `model:"belongs_to\|has_many\|..."` tags (`model/model.go`), `With`/`Load` (`model/load.go`) | no lazy loading, an unloaded relation is just nil: the generated code eager-loads every relation a body reads. It loads belongs-to, has-one, has-many and many-to-many relations without an order of their own; reading any other kind answers 501 |
| `E::Query` | `model.Query[T]()` (`model/query.go`): `Where*`, `OrderBy`, `Limit`, `First`/`Find`, `Count`, `Exists`, `Pluck`, `LockForUpdate` (a no-op on SQLite, `db/query.go`) | `First` returns `*db.NotFoundError` (a 404 with "Not Found", `web/error.go`) where PHP's `first()` returns null and `firstOrFail()` says "No query results for model [App\Models\X] 1": the generated code maps both. A filter with an optional value on a NOT NULL column (PHP's `where($col, null)` matches no row there) runs the query only when the value is there; otherwise the result is the empty one (no rows, null, 0, false, `[]`), and `firstOrFail()`/`findOrFail()` throw the same ModelNotFoundException as without a row (without a key for `firstOrFail()` and `findOrFail(null)`, whose key is bound before the guards, as on the Rust target) |
| writes | `model.Create` reloads the row (`RETURNING *`, `model/write.go`); `Save` writes every column and always touches `updated_at` (`model/write.go`); `Update` skips a no-op (`model/write.go`); `Increment` (`model/write.go`); no mass-assignment rules (the generator applies the PHP model's), an unknown column panics (`model/model.go`) | PHP's `save()` on a clean model runs no query: the generated code checks the dirty set it tracks. A write to a model variable (`AppS::Write`: `update([...])` where every value is written, `increment()`/`decrement()`) is a keyed `Update` with `updated_at` from the request's clock and an increment as `"column" + n` (`php.Adding`, so NULL stays NULL), then the same values on the variable (a time as Eloquent reads it back), as the Rust target's `keyed_update`. `fresh()` and `refresh()` read the row again by its key, [on the writer](generate.md#reads-after-writes) (`db.Writer`). `fresh()` gives a copy without relations (`php.Find`), or null once the row is gone. `refresh()` puts the row into the variable (`php.FirstOrFail`: a row that is gone is ModelNotFoundException without a key), then loads the top-level relations the variable had again (`php.Load`), by the new row's keys and with ordinary read routing, as PHP and the Rust target do. `$m->attr = ..; $m->save()` (`AppS::Snapshot`, `SetField`, `Save`) holds each attribute's original before its first change and writes only when one differs from it (isDirty(): `php.Changed`, `PtrChanged`, and `TimeChanged` in whole seconds as originalIsEquivalent() compares dates), the changed attributes and `updated_at` by the model's key, then runs the `updated` observers, as the Rust target does; getChanges() in an observer and the change check of a JSON attribute fail closed. An array value bound to an integer column is `php.BindInt`, as Connection::prepareBindings() and PDO bind it |
| find-or-create | `FirstOrCreate` (sorts its where clauses, reads from the writer, `model/write.go`), `UpdateOrCreate` (`model/write.go`); **no `FirstOrNew`** | `firstOrCreate()` and `updateOrCreate()` go through `php.FirstOrCreate`, with PHP's timestamps; `updateOrCreate()` then writes a found row only when a value differs. On a model with observers `php.FirstOrCreateWith` runs a create's inside `createOrFirst()`'s savepoint and `catch`, as PHP does. An upsert that finds by a JSON column, or on a model whose observers read the changes, answers 501 |
| model events | hooks `Creating`, `Updating`, `Deleting` (`model/hooks.go`); events `Created`, `Updated` (with `Changes`), `Deleted` (`model/events.go`); listeners run after the commit by default (`docs/events.md`), `laravel.ListenAtDispatch` runs them in place (`docs/events.md`) | no `saving`/`saved`/`retrieved`, no observer classes, no `getOriginal`/`isDirty`/`wasChanged`: the generated code calls the translated observer methods itself at PHP's points, as the Rust target does |
| `DB::transaction` | `php.Transaction` over `db.Transaction` (`db/tx.go`): a `BEGIN` on a lost connection runs once more, nested = savepoint (`db/tx.go`), `db.AfterCommit` (`db/tx.go`) | — |
| `E::Island`, `E::Service`, `ServiceModule` | — | a typed tree (`php_ir`) that the Go target prints over its own PHP runtime (`app/phprt`), see [The services and the islands in Go](#the-services-and-the-islands-in-go) |

### HTTP

| IR | Laravel Go | Where PHP differs, and what the generated code does |
| --- | --- | --- |
| `Route` | `Get` (answers HEAD) / `Post` / ... / `Match` / `Any` (`routing/router.go`), `Prefix`, `Name`, `Middleware`, `Without`, `Group` (`routing/router.go`); web group, `/api` group with a JSON 404, bare (`router.go`) | PHP's API routes have no session; Laravel Go's API stack is empty too (`laravel.go`) |
| route parameters | `{x}`, `{x?}` (trailing only), `{x...}`, `{x:column}` (`internal/routepattern/routepattern.go`); a parameter must fill a whole segment, `{name}.js` is a boot error (`routepattern.go`) | such a route needs a dispatcher, which this target doesn't render: 501 |
| `where()` | `Where`/`Number`/`Matches`... (`routing/constraint.go`); a failed constraint is a 404, it never falls through (`constraint.go`) | the generated route checks the constraint itself (`php.Match`), where the constraint covers whole parameters and can be written as a Go regular expression; otherwise the path answers 501 |
| route order | `http.ServeMux`: the most specific pattern wins, ambiguous ones fail at boot (`routing/router.go`, `table.go`) | PHP: the first registered wins. Routes whose order can't be kept answer 501 |
| 404 / 405 | `web.Abort(404)` (`table.go`); 405 with `Allow` and "Method Not Allowed" (`table.go`) | PHP's 405 says "The X method is not supported for route Y. Supported methods: ..."; the generated fallback answers PHP's text |
| `RedirectRoute` | `Redirect`/`PermanentRedirect` (`router.go`) | answered by the generated handler as PHP's `RedirectController` (relative `Location`, Symfony's HTML body) |
| redirects in bodies | `web.Redirect`: `Location` verbatim, no body, no content type (`web/response.go`) | A generated helper reproduces the absolute URL from PHP's `url()->to()` and Symfony's HTML redirect page. |
| route model binding | none implicit; `model.FromRoute[T]` (`model/route.go`) | PHP's 404 message, as above |
| `MiddlewareStub` | `web.Middleware{Handle(r, next)}` (`web/web.go`); the response stays mutable after `next` (`web/response.go`); stacks `Global`/`Web`/`API` with `Replace`/`Remove` (`laravel.go`) | Laravel Go's defaults (`laravel.go`) differ from PHP's: `TrustHosts` answers 400 for any host but `APP_URL`'s outside local/testing (`middleware/hosts.go`), `TrimStrings` uses `strings.TrimSpace` (`middleware/input.go`); the generated stacks are PHP's (Laravel Go's removed, PHP's translated) |
| request accessors | `r.PathValue`, `r.Query[T]`, `r.Bind[T]`, `r.JSON[T]`, headers, cookies (`web/request.go`); attributes through `context.WithValue` (`docs/context.md`) | **no merged `$request->input()`** (`web/bind.go`, `web/validate.go`): a generated helper merges query and body as PHP does; body limit 2 MiB (`web/kernel.go`) where PHP's `post_max_size` is 8M |
| `Input` (its `PhpRules`) | `Rules()` + `rule.Field` (`web/validate.go`), `Authorize` hook (`validate.go`); 422 `{"message": "... (and N more errors)", "errors": {...}}` (`web/error.go`); PHP's English messages (`validation/messages.go`) | an int field rejects text without any rule (`validate.go`), PHP doesn't: the generated app runs PHP's rules on the values as the request sent them, and a validated value stays in that type (`"7"` passes `integer` as text) |
| body `S`/`E` | `func(r *web.Request) *web.Response` (`web/web.go`); `web.JSON` (json/v2, `web/response.go`), `web.Error{Status, Message}` (`web/error.go`) | json/v2 doesn't write `\/` or `\uXXXX`: JSON responses go through a generated PHP `json_encode` (Laravel's `JsonResponse` flags); `abort(s, msg)` becomes a generated error type that answers PHP's envelope (`Responder`, `web/error.go`). See [JSON response bytes](#json-response-bytes) |
| errors, `withExceptions` | `Options.Errors = web.Errors{Ignore, Report, Render, Respond, DontFlash}` (`web/error.go`); JSON when the route is JSON, the first `Accept` is JSON, or AJAX (`web/request.go`) | production 5xx "Server Error" as PHP; the generated `Render` answers PHP's envelopes and error pages |
| `ErrorPages`, Blade views | `html/template` only (`internal/viewset/viewset.go`); `errors.404`/`4xx`/`5xx` views get `web.ErrorPage` (`web/view.go`) | `html/template` escapes `"` as `&#34;` and `'` as `&#39;`, Blade as `&quot;` and `&#039;`; no raw output without `template.HTML`: converted Blade views render with `text/template` and generated PHP escaping functions, served with `web.HTML` |
| `Lang` | `lang.Get`, `lang.Choice` and JSON language files (`lang/`), since v0.5.0 | the generated app has its own translator with the rules of Laravel's `Translator` (`php/lang.go`), and the app's lines in `php/lang_lines.go` |
| `Health` | `Routes.Health` (`laravel.go`) | PHP's `/up` page is generated |
| replay shim | global middleware, prepended | `X-Cognate-Replay-Now`: Laravel Go's clock is one per application, and only tests can stop it (`internal/scope/clock.go`, `laraveltest/clock.go`): the generated clock is a per-request `context.Context` value. `X-Cognate-Replay-Http-Fakes` is read and kept with the request. On an authenticated replay with `X-Cognate-Replay-Reconnect: 1`, the shim drains idle connections in the default writer pool through `DB.Pool()` and in each cached PostgreSQL tenant schema pool. See [pooled candidates](diff.md#pooled-candidates) |

#### JSON response bytes

If you sign or hash a response body, check its bytes before switching targets.
Two JSON documents can decode to the same values and still produce different signatures.

We compared the `parent` and `reload` responses in `tx-app` with plain ASCII, a slash,
non-ASCII text and a mix of the two. Laravel PHP 12 and 13 returned identical bodies in
all eight cases. The generated Go app matched those bytes in all eight. The generated
Rust app returned the same JSON values in the same key order, with identical bytes in
the two plain ASCII cases. In the other six it wrote literal slashes and UTF-8 characters
where PHP used escapes such as `\/` and `\u0130`. These measurements cover the response
body before transport or compression.

### Sessions, auth and the bridge

A native session keeps its ID while the store has a live entry. For a missing or expired
entry, Laravel Go issues a new ID even when the cookie contained a well-formed one. PHP can
keep that ID. The compatibility tests check this difference and verify that stale user data
does not survive. The generator reports unsupported reads of the session ID and the affected
handler returns 501. PHP still owns sessions handled through the bridge.

The v0.5.0 session guard requires `auth.Authenticatable` (`auth/users.go`). An eligible
user model implements `AuthIdentifier`, `AuthPassword` and `AuthRememberToken`. The
identifier preserves text keys, including leading zeros, and formats integer keys in base ten.
The session guard needs an unambiguous, non-null integer or text key (including UUIDs).
If the model cannot provide it or a field conflicts with a required authentication method,
the report identifies the affected routes. Their guards return 501. Public routes that do
not use the guard keep working.

| IR | Laravel Go | Where PHP differs, and what the generated code does |
| --- | --- | --- |
| session | `StartSession` (`middleware/session.go`); `SESSION_DRIVER` defaults to `cookie` (`config/config.go`), PHP 13 to `database`; payload `{"token","data","flash_new","flash_old","previous_url"}` (`session/session.go`) | the two apps keep separate sessions under different cookie names ([why](#compatibility-kit-go-side)) |
| PHP guards, `PhpUser` | one session guard, `auth.Session[U]` (`auth/guard.go`); one guard per context (`internal/authguard/authguard.go`); a user without a login: `auth.Via` (`auth/middleware.go`), `auth.WithUser` (`auth/auth.go`) | the PHP user comes through the bridge (`auth/user`), and `auth.WithUser` makes it the request's user |
| `BridgeWiring.forward` | bare routes `{path...}` per prefix | the Go client's forward handler |
| `BridgeWiring.tenant` | per-connection `search_path` (`config/database.go`, `db/db.go`), `db.Open` + `conn.Context` (`docs/database.md`) | PHP resolves the tenant through the bridge; the request's queries run on the tenant's connection |

**PHP's flash on the web routes.** PHP's StartSession ages the flash on every web request
(`Store::save`, `Session/Store.php`), and so does the session touch: the request after a
redirect with a flash consumes it (`flash_consumed` in the touch's answer). A PHP page there shows
it; the Go page can't, since no session value leaves PHP. So a route that may show it answers
`500 Server Error` when PHP's flash was there, never a page without it; every other route drops
the flash, as PHP does on a page that doesn't show it. The routes that may show it are the IR's
flash readers (cognate-gen's `flash.rs`, the analysis the Rust target's `FLASH_READERS` come from:
a route is one unless the generator proves its page doesn't read the flash), written to
`routes/flash.go` by PHP route ID. `php.ReadsFlash` reads the request's PHP route as the
connector's route check does, a `php.Match` cover's matched route included, and a route without
one (a dispatcher's) counts as a reader. Behind the connector, for a request it holds whole
(`X-Cognate-Nonce`, `X-Cognate-Replayable: 1`) on such a route, `bridgeapp.PhpSession` asks the
touch only to peek (`peek_flash`): a pending flash stays in PHP's session, and the answer is an
empty `409` with the reroute directive (`go/bridge.FlashRerouteDirective`), signed with the app's
`laravel-go` peer key and bound to the connector's nonce. The connector sends the same request to
PHP, which renders the page with its flash, byte for byte as PHP alone does; a nonce that isn't
the connector's signs nothing (`500`). A form PHP refuses is the other direction: its messages
belong in PHP's session unless this app served the browser the form's page (`php.InvalidForm`,
`routes.ValidatesFirst`; [the rule](connector.md#a-form-the-generated-app-refuses)). A form this app
serves has the token of PHP's session (`php.WithPageToken`), so either app accepts it. Tests: `templates/php/php_test.go`
(`TestOnlyAHeldRequestOnAFlashReaderBehindTheConnectorPeeks`, `TestAFlashNeverRendersSilently`,
`TestAFlashReaderIsItsPHPRoute`), `tests/bridge-tests` (a refused form, and the token its page has), `tests/forward-tests` (the forwarded routes), go/bridge's `TestSessionTouch` and
`TestFlashRerouteDirectiveMatchesTheVectors`.

## What Laravel Go doesn't have

The generated code builds the PHP behaviour itself where it can. What it can't is reported.

| Missing | Evidence | Generated code |
| --- | --- | --- |
| a per-request clock | `internal/scope/clock.go`, `laraveltest/clock.go` | own clock in the context; the framework's own uses (sessions, signed URLs, rate limits, model timestamps: `middleware/session.go`, `laravel.go`, `rate/rate.go`, `model/model.go`) stay on the system time |
| Blade | `web/view.go` | Blade → `text/template` |
| mixed path segments, regex routes, fall-through constraints | `routepattern.go`, `constraint.go` | constraints on whole parameters are checked in the route; the rest answers 501 |
| merged request input | `web/bind.go`, `web/validate.go` | generated helper |
| several guards in one request | `internal/authguard/authguard.go` | other guards through the bridge |
| soft deletes | `db/schema_blueprint.go` (column only) | the condition written into [each query](generate.md#soft-deletes); a statement that can't be shown to have it answers 501 |
| global scopes | `model/query.go` (local scopes only) | the model stays in PHP: the report names it, and code that queries it answers 501 |
| observers, `saving`/`saved`/`retrieved`, dirty tracking | `model/hooks.go`, `model/events.go` | generated calls |
| a null-returning `first()` | `model/query.go` | `php.First` |
| `firstOrNew` | `model/write.go` | not rendered yet |
| composite keys, custom timestamp columns | `model/model.go` | none: reported as a gap |
| configurable JSON flags | `web/response.go` | generated encoder |

Laravel Go v0.5.0 has translations of its own. The generated app doesn't use them: it follows the
rules of Laravel PHP's `Translator`.

## Where Laravel Go's defaults differ from PHP

The table compares the framework defaults with PHP and describes what the generated
application does when the difference affects a response or a database write.

| Laravel Go | PHP (Laravel 13) | Generated |
| --- | --- | --- |
| `web.JSON` writes encoding/json/v2's text (`web/response.go`): no `\/`, raw non-ASCII, `1e25` as `1e+25` | `json_encode` with JsonResponse's flags 0: `\/`, `\uXXXX` (lower-case, UTF-16), `1e25` as `1.0e+25` | `php.JSONEncode` / `php.JSONResponse` (`templates/php/json.go`) |
| `web.Redirect`: Location only, no body, no content type (`web/response.go`) | Symfony's RedirectResponse page, `text/html; charset=utf-8` | `php.RedirectResponse`; `redirect($path)` absolute via `url()->to` (`php.URL`) |
| error JSON `{"message"}` through json/v2 (`web/error.go`); router 404 "Not Found" (`routing/table.go`), 405 "Method Not Allowed" (`routing/table.go`) | "The route x could not be found.", "The GET method is not supported for route x. Supported methods: POST.", PHP's envelopes, `errors::` views, the app's `withExceptions` render callbacks first | `Errors.Render = php.Render` (`templates/php/errors.go`): the app's render callbacks first ([below](#the-apps-withexceptions-callbacks-error_ir)), then every error as PHP's handler answers it: JSON with `prepareJsonResponse`'s flags (`php.ErrorJSONResponse`: `JSON_PRETTY_PRINT \| JSON_UNESCAPED_SLASHES`), a validation error and an unauthenticated request without flags (`php.JSONResponse`); an `OPTIONS` answer of Laravel Go's own router gets PHP's (`Allow` in `Router::$verbs` order joined by `,`, `php.RouteClaim`), and a `405`'s `Allow` is PHP's on Laravel Go's own page too |
| no `Cache-Control` unless the handler sets one | Symfony's `ResponseHeaderBag` gives every response one: `no-cache, private`, `private, must-revalidate` with `Last-Modified` or `Expires`, the app's directives sorted plus `, private`; `Response::prepare`'s HTTP/1.0 `Pragma`/`Expires` and old-IE attachment rule | `php.PrepareCacheHeaders` once per response in `php.RouteClaim`: every routed response (rendered errors too) and the router's own 404/405/OPTIONS answers; `php.Render` records how PHP renders an error (`renderedAs`): an error page takes its computed `Cache-Control` as its own first (`php.PageCacheControl`, `toIlluminateResponse`), and a router miss PHP doesn't prepare (JSON, a render callback's response) goes without HTTP/1.0's `Pragma`/`Expires` ([generate.md](generate.md#cache-headers)) |
| `ExpectsJSON` is true on every API route (`web/request.go`) | `expectsJson()` only from the request's headers | `php.ExpectsJSON` (Symfony's AcceptHeader order) |
| html/template views, `&#34;` `&#39;` (`internal/viewset/viewset.go`) | Blade `e()`: `&quot;` `&#039;` | text/template + `php.E` (htmlspecialchars, ENT_QUOTES) |
| no merged input (`web/bind.go`, `web/validate.go`); TrimStrings with `strings.TrimSpace` (`middleware/input.go`) | `$request->input()`: body then query; TrimStrings (`Str::trim()`'s characters, but the keys Laravel and the app's `trimStrings(except: [..])` leave out) and ConvertEmptyStringsToNull | `php.Input` (`templates/php/input.go`); Laravel Go's TrimStrings and ConvertEmptyStrings removed from the global stack |
| In v0.5.0, `middleware.ValidateCSRFToken` reports a token mismatch as HTTP 403 | Laravel uses 419. Laravel 13 can also accept a same-origin request based on `Sec-Fetch-Site`. Laravel 12 requires a token on protected writes. | The native check in `templates/php/errors.go` selects `_token` from PHP's merged input. A body field shadows the query value even when empty. A value PHP treats as false, including `"0"`, falls back to `X-CSRF-TOKEN`, then to the encrypted `X-XSRF-TOKEN`. A nonempty array or a mismatched token yields 419. Origin rejections and unrelated 403 responses keep their status. |
| The router parses the request body and applies byte, field, file and nesting limits (`web/body.go`) | PHP accepts some inputs the Go parser rejects, including duplicate JSON keys. | `parseCheck` in `templates/php/input.go` preserves 413 for recognized byte limits on bodies, form text, nested form keys, JSON keys and JSON containers. A confirmed server timeout while reading the body returns 408. Set `SERVER_BODY_TIMEOUT=0` to disable the timeout. Other parser failures, including field and file count limits, return 501. |
| Parsing a multipart body consumes it. | PHP exposes text fields in `$_POST`. PHP 8.3 and 8.4 handle some non-POST bodies differently. | The generated code buffers multipart POST data before parsing. A file a rule asks for by its key is validated and stored as in PHP; a handler that reads the whole input of a request with a file answers 501. So do version-dependent inputs such as a multipart `PUT`, a `PATCH` body without `Content-Type`, or a mixed-case JSON type when the Laravel major is unknown. |
| typed binding rejects text before any rule (`web/validate.go`) | rules in order, PHP's English messages, "(and N more errors)" | `php.RuleSet` (`templates/php/validate*.go`) reads the rules' text at run time and answers as Laravel 12 or 13 does. A rule, a pattern or a value it can't answer for is a 501 that names it, only for a request PHP runs that rule for: rule objects other than `Rule::enum()`, `Rule::in()`, `Rule::exists()` and `Rule::unique()`, a rule outside the ones it runs (`required_unless`, `required_with_all`, `accepted_if`, `max_digits`, `dimensions`, ..), an array for `unique`, `exists` and `unique` on another connection or on a column the table doesn't have, a key that starts with `*`, date text in other forms than `Y-m-d`, `Y-m-d H:i[:s]` and ISO 8601, a pattern Go's `regexp` doesn't match as PCRE does (a back reference, a possessive quantifier, a lookbehind), and the messages of the app's own language files. `tests/app-tests/rules_test.go` lists every such reason of its tables, which are Laravel's own answers. A validated value read as another type than the request sent is a 501 too |
| global `SecurityHeaders`, `TrustHosts` (`laravel.go`; TrustHosts answers 400 for a host other than APP_URL's, `middleware/hosts.go`) | neither in Laravel 13's skeleton | removed in `bootstrap.stacks` |
| one application clock, only tests can stop it (`internal/scope/clock.go`) | Carbon::setTestNow per replayed request | `php.WithNow` / `php.Now(ctx)`; the services read their own request's, an explicit `phprt.Rt` (`templates/phprt/config.go`); Laravel Go's own clock (sessions, signed URLs) stays real |
| `DATABASE_URL` only; `DB_CONNECTION` names an entry of `Connections` (`config/database.go`, `laravel.go`) | `DB_CONNECTION`, `DB_HOST`, `DB_DATABASE`, ... | `bootstrap.configure` builds the URL from PHP's names when DATABASE_URL is empty, clears `Default` |
| `DB_TIME_PRECISION` defaults to microseconds (`config/database.go`) | `Y-m-d H:i:s` | `TimePrecision = time.Second` |
| PostgreSQL session is in UTC (`db/postgres/postgres.go`) | Without `timezone` in `config/database.php`, the session keeps the server's zone | `php.Postgres` (`templates/php/postgres.go`) asks the server first, and [another zone than UTC stops the application](generate.md#sqlite-and-postgresql-connection-settings) |
| SQLite driver turns WAL on (`db/sqlite/sqlite.go`) | PHP sets a journal mode only where `config/database.php` names one, so the file keeps its own. The differential test restores the database file from a snapshot between requests. | `php.SQLite` (`templates/php/sqlite.go`) opens the file as the framework's driver does, without the journal mode; a configured `journal_mode` is set on each connection; one connection |
| X-Forwarded-* of an untrusted peer deleted before middleware (`web/proxy.go`) | the replay guard refuses a request with a forwarding header | a replay copy trusts loopback proxies, the shim refuses |
| `auth.Check` panics on a route without a guard (`auth/auth.go`) | `auth` on an API route answers 401 | `php.Authenticate` uses `auth.ID` |
| `Find` of a text key parses it to the key's type, unparseable is NotFound (`model/query.go`) | binding queries the text; "No query results for model [App\Models\Note] abc"; text compared with an integer column is read by the database: SQLite by the column's affinity (`1.0` finds 1, `abc` no row), PostgreSQL as an integer or its `22P02` error | `php.Bind` and, on an integer key, `php.QueryFirstOrMissing` with PHP's message; `php.IntKey` (`templates/php/models.go`), which answers 501 for text only some versions of PostgreSQL read (`0x1f`, `1_000`) and, on other databases, for text that isn't a plain integer |
| `First` returns `*db.NotFoundError` (`model/query.go`) | `first()` returns null | `php.First` |
| no app time zone (`docs/time.md`) | `config('app.timezone')` | `php.Zone`, set in `configure` |
| `Options()` runs before `.env` is read (`command.go`, `laravel.go`) | `config/*.php` read `env()` at boot | env-dependent settings are read in `Configure` |
| configuration is a fixed, typed struct read from the environment (`config/config.go`, `FromEnv` `config/config.go`) | `config('section.key')` of the app's own `config/*.php` | `phprt/config_app.go` from the IR's `php_config` (the app's values, `env()` kept as `phprt.Env`), read by `phprt.Config` (`templates/phprt/config.go`); a replay's X-Cognate-Replay-Config overrides per request |
| request attributes: none; a `web.Request` carries a context (`web/request.go`) | `$request->attributes->set/get/has` | `php.SetAttribute` returns the request with them in its context; the middleware passes it to `next` |
| connections are configured once (`config/database.go`) | stancl/tenancy switches the default connection to the tenant's schema at run time | `bridgeapp.InTenant` (`templates/bridgeapp/tenancy.go`): a pool per schema of the default connection with `Init: SET search_path TO "<schema>", public`, bound with `(*db.DB).Context`; the rest of the request is the request it returns (an app function returns it to its caller); `$tenant->run()` is `bridgeapp.RunIn`, `tenancy()->central()` is `bridgeapp.Central` and the central connection `php.OnCentral`, whose model's observers go back with `php.InCurrent` (`templates/php/models.go`) |
| `bootstrap.configure` sets up one connection, PHP's default one | a query may name any connection of `config/database.php` | a query on another one is a gap in the shared IR, for both targets (`config::sets_up`, [generate.md](generate.md#models)): 501 before the action writes. One on the default connection by its name, or on stancl/tenancy's central one, runs on it inside a tenant too (`php.OnCentral`, `php.OnNamed`) |
| `r.BearerToken()` takes the text after a leading `Bearer` scheme, any case (`web/request.go`) | Laravel 13: the text after the last `Bearer ` anywhere in the header, any case (`strripos`), up to a comma | `php.BearerToken` |
| a transaction rolls back on an error and on a panic, then re-panics (`db/tx.go`) | `DB::transaction()` rolls back on any throwable and rethrows it | a PHP throwable inside the callback is the callback's error at the boundary ([below](#the-services-and-the-islands-in-go)) |
| On PostgreSQL, a statement failure can abort a transaction even when the closure catches the error and returns. The driver reports the rollback at commit. | `DB::transaction()` returns the closure's value and runs after-commit callbacks. Nothing is stored. | The generated app returns 500, stores nothing and skips the callbacks. See [which catches the report flags](generate.md#postgresql-errors-caught-inside-a-transaction). Catching the error outside a nested transaction (a savepoint) or outside the whole transaction gives PHP's result. |
| PostgreSQL reports a unique constraint violation or a value that exceeds the column length. | A `catch (QueryException $e)` handles the error. | That catch returns 501 and rolls back the transaction. The generator supports `catch (UniqueConstraintViolationException $e)` for a unique constraint violation and `catch (Throwable $e)` for either error. |

## The services and the islands in Go

`services/<module>.go` (package `services`) prints the typed services tree
(`cognate_gen::php_ir`) over `app/phprt`, PHP's value semantics.
A handler calls a service's method, and runs an island (php_ir inside a handler), inside
`phprt.CatchIn(r, ..)`.

| php_ir | Go |
|---|---|
| a class | a struct; an object is `*Class` everywhere (fields, locals, parameters); `Owned`/`Cloned` uses `CognateGoClone()` where the [object handle checks](generate.md#object-handles-in-services-and-handlers) allow a copy |
| an interface | a Go interface whose methods are `I_<name>`; each implementing class gets `I_<name>` calling its own method with the interface's parameter names (`golden/services-app/services/services_tally.go`, `I_step`) |
| an enum | `type E int` with its cases `E_Case`, `CaseName()`, `Value()`, `E_TryFrom`/`E_From`, `E_Cases()` |
| a property | `F_<name>` (exported: an island in `package handlers` reads it; never a method's name) |
| `new C(..)`, `C::m()`, `C::K` | `NewC(..)`, `C_M(..)`, `C_K` (a computed array constant `C_ConstK()`) |
| the providers' singleton | `C_CognateBooted(rt)` |
| `?T` | a pointer (`*int64`, ...); an object or an interface is nil for null |
| an island's result of `?C` (php_ir `Opt(Obj)`, body `Ty::Opt(Ty::Obj)`) | the services' value as it is: `*services.C` (an interface: `services.I`), nil for null, through `phprt.CatchIn`; the body holds it with the same Go type as a `C`, so narrowing it (`if ($x === null) abort(..)`, `abort_if`, `match`, `??`) is a plain copy of the pointer, never a dereference, and it is passed to app functions as it is |
| an object or a nullable one as a condition | `x != nil` (PHP's objects are true; `php.Truthy` would call a nil pointer in an interface true); an object never goes into a JSON value (`json_encode` reads public properties, the encoder reads Go fields: fails closed) |
| PHP's untyped value | `phprt.Value` (`any`): nil, bool, int64, float64, string, `*phprt.Array`, an object |
| an array | `*phprt.Array`: ordered keys (int64 or string, normalized as PHP does), PHP's next integer key kept across `unset()`; never changed once built, a write (`SetPath`, `Unset`, `Append`) builds a new one |
| `?:`, `match`, `??`, `?->`, `$i++` in an expression, `throw` as an expression | a function literal called in place (IIFE), so PHP's order and laziness hold |
| `$a ?: $b` whose left side isn't a plain read (`Elvis`/`Bound`) | an IIFE that holds the left side once in a variable (`var cognate_goE2 int64 = this.Pass(rt)`), tests it, returns it or `$b` (`golden/services-app/services/services_tally.go`, `PassOr`, `Label`) |
| falling off a method's end (`Block.fall_off`) | `FallOff::Nothing`: nothing (a constructor returns `this`); `FallOff::Null`: `return nil`; `FallOff::TypeError(msg)`: `panic(phprt.Thrown("TypeError", msg))` with PHP's message, for every declared return type, `?int` and `mixed` included (`services_tally.go`, `UpTo`, `MaybeUpTo`, `Loose`) |
| an element write that reads the array it writes (`Expr::touches`) | nothing special: the value is computed before `phprt.SetPath` builds the new array |

### Throwables are panics at one boundary

Go has no `?` operator and no expression blocks, so a throwing call can't stand inside an
expression as it does in the Rust output. The Laravel Go target makes a PHP throwable a panic that
carries `*php.Exception`:

- raised only where PHP can throw: a runtime function whose `RtFn::throws()` is true, an app
  method or constructor, `throw`, a return type check (`FallOff::TypeError`);
- recovered in one place only, `phprt.Catch` (`templates/phprt/value.go`; `Run`,
  `CatchIn`, `RunIn` call it), where the generated code enters the services: around a handler's
  service call or island. It returns the throwable as the handler's error; any other panic is
  re-raised untouched (`TestCatchLetsAnyOtherPanicGoOn`). No shared runtime helper recovers,
  and the services start no goroutine, so a panic never crosses one;
- inside a `DB::transaction()` callback the throwable becomes the callback's error at the
  boundary and `db.TransactionValue` rolls back (`db/tx.go`; a panic reaching it is also
  rolled back and re-raised, `db/tx.go`). Test: `templates/phprt/phprt_test.go`
  `TestAThrowingServiceInATransactionLeavesTheDatabaseUnchanged`.

Every translated service function, method, constructor, static function, interface method and
container singleton takes the request it runs for first (`rt *phprt.Rt`: its replay's config keys
and clock) and passes it on; closures capture it. `CatchIn` and `RunIn` make one `Rt` per call and
hold no lock, so requests run the services side by side, each reading its own `config()` and
`Carbon::now()`; a nil `Rt` is no request (no replayed keys, the real clock). Test:
`templates/phprt/phprt_test.go` `TestRequestsRunTheServicesSideBySide` (two requests inside the
services at once, each reading its own clock and config; it passes under the race detector too).

The cost is small: a call that doesn't throw takes about 9 ns more than a plain call, and a throw
about 0.5 µs more than returning an error (`go test ./phprt/ -bench .`, 6 CPUs).

A construct the generator doesn't translate raises `Cognate\NotTranslated`. Its class chain is
only itself, so no `catch (Exception)` or `catch (Throwable)` of the app's takes it, and it
answers 501 wherever it ends a request, without the app's render callbacks
(`templates/php/errors.go`, `NotTranslatedClass`). A gap therefore never turns into a 500 or
into an app-handled error. So does a value the runtime can't treat as PHP does:
[Run-time guards](#run-time-guards).

Returning errors instead would mean moving every throwing call nested in an expression into a
statement of its own, and giving each lazy form (`?:`, `??`, `match`, `&&`, `?->`) a lifted shape
that keeps PHP's order.

### try/catch in handlers and app functions (`AppS::Try`)

`try { .. } catch (A | B $e) { .. }` prints the block as a closure returning its error;
the variables the block declares for the code after it are declared before it. An error is
seen as PHP's `catch` sees it (`php.Caught`, `templates/php/errors.go`: before Laravel's
prepareException, so a model that wasn't found is still Eloquent's). The catches are tried in
order, each by `InstanceOf` over the exception's class chain (`templates/php/errors.go`); the
first that matches runs; an error no catch takes, and a catch that ends without leaving, are
thrown on. `finally` isn't translated.
The error goes by the IR's name for it, so `throw $e` of the caught exception returns it as it
came and Laravel's rendering sees what PHP's does.

A catch may name the framework classes in the shared table ([`try`/`catch`](generate.md#transactions-jobs-and-model-events)):
`php.Caught` gives each its chain (`ModelNotFoundClasses`, `HTTPExceptionClasses` and `NotFoundHTTPExceptionClasses`, `QueryException`, `ValidationExceptionClasses`,
`AuthenticationClasses`). An error the generated code didn't raise as PHP's is `php.Caught`'s
`Exception` with its `Cause` set, and `php.RaisedAsPHP` is false for it; a catch naming
`QueryException`, `PDOException` or `RuntimeException` calls that guard before its own test and
answers `php.NotTranslatedHere` (501), and `catch (Exception)` or `catch (Throwable)` takes it.
Tests: `templates/php/php_test.go` `TestCaughtTellsTheFrameworkClassesApart` (each class against
every error that raises one, and the foreign error) and `TestRaisedAsPHPIsTheGeneratedCatchsGuard`
(the guard itself: a plain Go error, a modelled 22P02 `QueryException`, an app exception). The
foreign path is tested at that level and in the emitted code (the goldens), not end to end yet.

Golden coverage: granary-app's `TryController` (a catch of PHP's, the framework's and several
classes in order, a rethrow, a replacement, `abort()` inside the block, a database error).
The services rules translate no `try` (a services method with one stays a gap), so
`AppS::Try` in the body rules is the only `try` the Go target sees.

### Arrays as values

Copy-on-write is what PHP does, and an array that is never changed in place gives it to every
copy for free. A loop that appends builds a new array each time, so its cost is quadratic in the
array's length.

### The app's withExceptions callbacks (error_ir)

`php/error_callbacks.go` prints the IR's `error_ir`: `renderCallbacks` asks the app's
`render` callbacks in order and `php.Render` calls it first with the PHP view of the error
(after `prepareException`, as Laravel's `renderViaCallbacks`); the first answer wins, nil leaves
the error to Laravel's own rendering. `shouldRenderJSONWhen` replaces `php.ShouldRenderJSON`.
A callback's expressions have no side effects, so each prints as one Go expression; its
choices (`?:`, `?:` of text, `match`) go through generic helpers (`php.Ternary`, `php.Elvis`,
`php.Pick`, `templates/php/callbacks.go`) that compute their arms eagerly, which PHP's laziness
can't tell apart here; an arrow function is a function literal over lines. Its variables are
declared at the function's top (PHP's variables live in the whole function). An app exception
built by `new X(..)` (`AppE::Exception`) carries its classes, message and public properties
(`php.Exception.Props`, read by the callbacks' getters). `php.AppDebug` is APP_DEBUG.
Golden: `golden/errors-app/php/error_callbacks.go`.

### The bridge and tenants in the generated app

An app that forwards prefixes to PHP (`http_forward`) gets `bridgeapp/bridge.go`:
`bridge.New(bridge.ConfigFrom(env).Forwarding(APP_KEY, forward...), APP_KEY)` in `Configure`, where
`forward` is the app's list of prefixes (COGNATE_BRIDGE_FORWARD adds to it), `Client.ForwardRoutes` on
the bare router, and `bridge.WithReplay` carrying a checked replay to PHP on a forwarded path
(`php.Replay.Forward`). go.mod requires `github.com/brf-tech/cognate-laravel/go` at the
command's own version, or with a `replace` from `--cognate-go-path`. `.env.example` carries COGNATE_BRIDGE_URL and COGNATE_BRIDGE_FORWARD (Livewire's
endpoint prefix as `{livewire}`). An act-as on a guard only PHP logs users in to is passed on
(`php.BridgedActAs`). Install the PHP configuration from this application's output directory.
See [PHP adapter setup for Go](bridge.md#installing-php-adapters-for-a-generated-go-application) for
commands and handlers that remain partial.

Tenants (`tenant_context`): `tenancy()->initialize($tenant)` (in a translated middleware, a
handler or an app function) is `bridgeapp.InTenant(r, key)`: `Client.ResolveContext(r, "tenant",
"id", key)`, the tenant's `data.connection` (must be the default connection's name) and
`data.schema` (a lowercase identifier, as the Rust client checks), then the rest of
the request on that schema's pool and in the tenant's bridge context (`bridge.InContext`): the
request `InTenant` returns. PHP keeps the tenant for the rest of the request (stancl's
`Tenancy` is one per request), so the caller of an app function that started one goes on in
it: such a function, and every function that calls one, returns the request first
(`App<Name>(r, ..) (*web.Request, T, error)`) and its caller goes on with it (`r = <returned>`).
The IR marks those functions (`AppFn.tenant`), and each call of one carries
`AppE::Call.tenant`; the Go target checks that the call's mark, the function's mark and the body
it rendered agree, and fails closed where they don't. The rules allow `initialize()` only in
a function that returns a response, and the rest of that function's body always ends with one. A
middleware that reads the tenant after `$next` (`NextInto { kept }`) uses
`KeepTenant`/`ResumeTenant`; `InTenant` records the tenant there wherever it runs, `$tenant->run()`
doesn't (stancl's `TenantRun::run` gives the tenant back when it ends).
`tenancy()->initialized` and `tenant()?->getTenantKey()` read it back; `$tenant->run(fn)` and
`tenancy()->central(fn)` run the callback there and come back; in `central()` no tenant is current,
so a job sent there and a bridge call made there have none. `tenancy()->end()` returns at once
when no tenant is initialized; inside one it answers 501. `initialize()` in a tenant's
`run()` callback runs the rest of the callback in that tenant, which ends with it (`RunIn` gives
the callback a keep place of its own). Inside any
other callback (`DB::transaction()`, `tenancy()->central()`, a collection's) or a `try` block it
fails closed. A call of a function that may start a tenant is rendered only as the whole value
of a statement of a handler's or a function's own block, outside a middleware and before the
body's own `initialize()`; the calls in a statement are counted with a typed walk
(`cognate_gen::body::walk::tenant_calls`) at any depth, and anywhere else (a nested block, a loop,
a closure, a `try`, a larger expression) it fails closed with "a call of a method that starts a
tenant, where the code after it can't go on in the tenant". Both targets
fail closed in the same places.

PHP-only guards (`Auth::guard('x')->check()/guest()/id()/user()`): `bridgeapp.PhpUserOn(r,
guard)`, `Client.AuthUser` with the request's cookies and a replay's act-as on that guard.

### Floating-point values

A scalar response and a SQL parameter use PHP's text at 14 significant digits. A JSON
response uses PHP's `serialize_precision=-1`. The database driver receives a float parameter
as text, so SQLite can preserve `NAN`, `INF` and `-INF` as text even in a real column.
PostgreSQL `real` values that would change when widened to a double have a gap in the
report. See [the Rust target's examples](generate.md#floating-point-values).

### SQLite numeric columns in model JSON

For `tinyint(1)` attributes and dates, see [SQLite model values](generate.md#sqlite-model-values).

In an observer, `$model->getAttributes()` holds a date given as text as Laravel does: the text
`fromDateTime()` stores, `null` for none
([Laravel's answers](../crates/cognate-gen/tests/fixtures/coupon-rolls.json)). A coupon used in a
`DB::transaction()` after `lockForUpdate()` is used as often as it allows: the Go app tests send the
requests at once on PostgreSQL.

SQLite can store integers, real numbers and text in the same `NUMERIC` column. PHP
preserves the stored type for an uncast attribute and formats a `decimal:2` value
as a string. Converting a large real number to text in the driver can change its digits.

When a model's JSON would expose either kind of attribute, both targets report
`JSON of a model with a SQLite numeric column` and the affected code returns 501.
This includes collections and eager-loaded relations. The check ignores attributes that
stay hidden. A response with only the model's ID, `count()` or `exists()` also avoids it.

### Run-time guards

The rule is the same as in the Rust target ([generate.md](generate.md#run-time-guards)): where a value decides at
run time that the generated code can't do what PHP does, the request stops with a 501 no `catch` of
the app takes and no render callback sees. One constructor makes the error,
`php.NotTranslatedHere(reason)` (a service panics with it: `phprt.Untranslated`, `phprt.stop`);
`php.Render` answers it with `Not Implemented`, and Laravel Go's log names the reason. The Go
guards:

- `round()` of a float that PHP 8.3 and PHP 8.4 round differently, when the app's PHP range admits
  both; the report names the calls on their units and on the routes that reach them
  (`details.run_time_guards`; a method this target writes as a stub has none), and `~8.3.0` or
  `^8.4` in composer.json, or `--php`, removes the guard ([generate.md](generate.md#run-time-guards)).
- a value whose answer PHP changed between 8.3 and 8.6, when the app's PHP range admits versions that
  answer it differently: `(int)` of a float no int holds, NAN as a text, a form feed at the edge of a
  `trim()`ed text and the words of a few errors (`php/versions.go`;
  [the rules](generate.md#what-php-changed-from-83-to-86)).
- a letter whose title case isn't its upper case (`ß`) as the first of a translation's `:Name`
  replacement, which Laravel 12 and 13 change differently.
- a character whose case PHP 8.3 to 8.6 change differently, in `mb_strtolower()`,
  `mb_strtoupper()`, a translation's `:Name` or `:NAME` replacement, and a value under the
  `lowercase` or `uppercase` rule.
- a JSON response that would encode invalid UTF-8, more than 512 nested containers or
  a non-finite number. This includes JSON returned by an error renderer. A failed renderer
  sends the guard response without the original status or headers.
- a fresh SQLite model read when the driver has already converted `NAN`, `INF` or
  `-INF` text into a non-finite float. PHP reads the text as a string on an uncast
  column and as zero with a float cast. A direct `pluck` retains the original text
  and can apply the cast. Loading relations checks the records being loaded.
- a session value that cannot cross the JSON bridge. The whole pending batch stops before
  any session write. A view can still print a scalar `NAN` or `INF` as PHP text.
- an integer overflow in `+`, `-` or `*` of a service, `hash()` and `hash_hmac()` with another
  algorithm than `sha256`; division by zero, `intdiv(PHP_INT_MIN, -1)`, `%` by zero and a negative
  shift throw PHP's own errors;
- `unique()` of arrays, booleans or `null`; a value of a kind not followed in `whereIn()` or bound
  to an integer column; a comparison in a view of a value other than null, a bool, a number or text;
- text written to a date column that only `strtotime()` reads, or that names a wall time the app's
  zone skips; text written to a time column without a date cast in another form than
  `Y-m-d H:i:s`;
- a date outside the years 1..9999, one a query reads included (`php.ReadDB`), where
  SQLite may have the year 0, but not a time of it that is in the year before in UTC;
- the `hashed` cast of a value over bcrypt's 72 bytes or with a cost Laravel Go
  refuses;
- a request's input in a shape that isn't read here, and a body Laravel Go's parser refuses; a path
  with an encoded slash (`%2F`); a route check the router can't make on the request;
- `getMessage()` of an error the generated code doesn't raise as PHP's, and a `catch` that can't
  tell whether PHP would take one;
- a view a computed name picks that didn't convert; an app function past its guard prefix.

A handler or middleware that stops at its first gap answers `php.NotTranslated()`, the same
error without a reason of its own: the report's unit names it.

### What the Laravel Go target doesn't render yet

A construct the target doesn't render makes its unit `partial` with a `not_yet` gap naming it,
a review entry (`kind: target_gap`), and the code answers 501 (`php.NotTranslated()` in a
handler, `phprt.NotTranslated` in a service, `php.FailClosed` in a middleware) from there.

A body stops at its first such construct, so by default the report names only that one: the
statements after it may hold more. `cargo cognate-go generate --all-gaps` lists every
statement's gap of a handler's, middleware's or app function's own body, and of the closures in it
(a `DB::transaction()` or tenant `run()` callback, a `try` block), whose gaps join their
statement's. The generated code is
the same (the body still fails closed at its first gap); only `cognate/report.json` lists more,
for measuring which gaps to close first. A statement still counts once, at its first gap. An app
function the target can't render also lists its calls of the other functions it can't render, after
its own gaps, even when both were dropped in the same round. When an omitted function or job
blocks a caller, the report follows those calls and appends the underlying gaps with their
original source locations. Each gap appears once per caller, including in recursive call chains.
The shared analysis lists gaps per statement in either mode.

The constructs the target doesn't render yet:

- **Whole kinds of unit:** console commands, policy classes and config sections. A handler that
  asks a policy (`Gate::authorize()`, `$user->can()`) or a view with `@can` has the check
  [written into it](generate.md#what-the-logged-in-user-may-do), as on Laravel Rust.
- **Calls:** what [queued jobs and the HTTP client](#queued-jobs) leave out, adapter calls (`PackageCall`), `Cache::remember()` callbacks,
  console and `File` statements.
- **Models:** morph, ordered relations and many-to-many ones with pivot attributes; `encrypted` casts of other types than text
  (`encrypted:array`, ...); `create()` with a key the model generates (`HasUuids`, `HasUlids`);
  `firstOrNew()`, and some upserts, such as one that finds by a JSON column; the change check of a
  JSON attribute in `save()`.
- **Routes:** `throttle`, `verified` and `signed`; a path segment that mixes text and a parameter;
  routes whose order Laravel Go's router can't keep. A middleware that isn't translated, or whose
  body has one of these constructs, fails closed.
- **Values:** some Carbon operations and date format letters, some PHP runtime operations (the
  rendered ones are in `templates/php/values.go` and `templates/php/coll.go`), a collection that
  keeps its keys (`filter()`, `keyBy()`) in `map()`, `first()`, `take()` or a count without
  `values()` first, and a `foreach` over an array whose key or value variable the body has before
  the loop.
- **Views and inputs:** views that call model methods; uploaded files in inputs.
- **Services:** a runtime function the printer has no Go for (the report names it).

Two answers depend on the value, so the request stops with a 501 that names it when it runs:

- `app($class)` with a computed name builds the classes the analysis lists for its interface, a
  leading `\` left out. When the analysis identifies a class the container cannot build, the
  generated code throws the recorded PHP exception only if the request selects that class.
  Names outside the analyzed set still stop.
- A sum, a difference or a product of integers that leaves them stops: PHP goes on with a float.

Where Laravel Go differs from PHP for the kinds that are still missing:

| IR | Laravel Go | PHP |
|---|---|---|
| `Command` | `Info`, `Warn` and `Error` write to stderr with markers (`console/console.go`) | plain lines on stdout |
| `Section` | `config.Config` is a fixed struct read from the environment (`config/config.go`) | the app's own `config/*.php` |

A services method the target can't print is written as a stub: it answers 501 when it runs. The
code that calls it is written all the same and runs up to that call, so the report names the stub
where it can be reached, at any depth: the app function, handler or middleware gets the gap
`a call that reaches a services method the target doesn't render`, and so does each of its routes,
which is then not counted complete. On the Rust target, which prints every method the analysis
translates, the same route is complete.

## Queued jobs

A job the app's translated code sends is a struct in `handlers/jobs.go`: PHP's constructor
properties, `Run` (`handle()`) and `Fail` (`failed()`). `php/queueing.go` sends it by the rules of
[the Rust target](generate.md#transactions-jobs-and-model-events), read from the app's
`config/queue.php` at run time:

- After commit (`ShouldQueueAfterCommit`, `->afterCommit()`, the connection's `after_commit`): held
  until the outermost transaction commits. What a `sync` one throws leaves `DB::transaction()`.
- The `sync` driver: run in place, in the caller's transaction, with `failed()` before its error goes
  on to the caller.
- The `database` driver: Laravel Go's queue and its own worker (`queue:work`), in tables of the app's
  own: `cognate_go_jobs`, `cognate_go_failed_jobs`, `cognate_go_job_batches` and `cognate_go_job_batch_jobs`.
  `COGNATE_QUEUE_PREFIX` replaces `cognate_` and keeps the `go_`, so a Laravel Rust app on the same
  database and `.env` has other tables; `DB_QUEUE_TABLE`, which names PHP's table, isn't read.
  The migration `0001_01_01_000001_cognate_go_queue_tables` makes them: `<app> migrate --force`, on
  [PHP's database](generate.md#the-base-migration) too, whose own tables it leaves as they are.
  The app's own [sessions and cache](generate.md#the-apps-own-sessions-and-cache) have tables of their own in the same
  way (`php/stores.go`), so PHP's `.env` can be given as it is.
  A job is run by the side that sent it, PHP's `jobs` by PHP's worker and `cognate_go_jobs` by this
  app's: while both apps answer routes, run both workers, and keep PHP's until its table is empty.
- Inside a transaction PHP pushes a job at once unless it waits for the commit. A `database` job's row is
  written in the transaction when the jobs are on its connection, and goes with a rollback; on another
  connection, and on `redis`, a rollback leaves the job. Laravel Go holds every dispatch until the
  commit, so `php.WithinDriver` writes its row in the caller's transaction. The rules are [the Rust
  target's](generate.md#transactions-jobs-and-model-events).
- `tries`, `backoff`, `$timeout`, `$maxExceptions` and `$this->attempts()` are the worker's. A model
  property travels as its key and its loaded relations, and is read again before `handle()`. If its
  row is gone, the job fails for good.

- The `redis` driver: Laravel Go's queue, in [keys of the app's own](generate.md#the-redis-queue), with
  the rules, the worker and the limits of the Rust target. The keys have a `go` that the Rust app's don't.
- In an app with stancl/tenancy's `QueueTenancyBootstrapper` a job carries the key of the tenant it was
  sent in, and `Run` and `Fail` run in that tenant (`bridgeapp.RunJob`), or centrally without one.

What this app can't send answers 501 before the request writes anything (`php.QueueReady`, the first
line of each handler and middleware that may send a job; `php.RouteCheck` asks it first on a route
whose middleware may write): another driver, a `database` connection
whose table is missing or PHP's, a `redis` connection that can't be read, and a job that may
be sent inside a transaction while the jobs' database connection in `config/queue.php` is computed. A handler that sends a
job the target doesn't render answers 501 as a whole.

Jobs the target doesn't render: a nullable model or array property, a model whose relations have
relations of their own, a model property without `SerializesModels`, `$tries` below 1, a job that
starts a tenant or calls a PHP adapter, and what the shared analysis leaves out.

`php/http_client.go` is Laravel's HTTP client for one request: `withHeaders()`, `withBody()`,
`withToken()`, `acceptJson()`, `asJson()`, `timeout()`, JSON data, and the response's status, body,
JSON and headers, over HTTP/1.1 with Guzzle's `User-Agent` and redirects. `Http::pool()`, `retry()`,
`asForm()` and a query are gaps. What Guzzle refuses is the exception PHP throws, so a job's
`failed()` and its next try run as in PHP: a sixth redirect, a redirect to another scheme and a URL
without one are a `ConnectionException`, a URL `parse_url()` can't read is Guzzle's
`MalformedUriException`, and a body in an encoding curl doesn't know is a `ConnectionException`, or
the failed response's `RequestException`. Where Guzzle 7 and 8 differ, the client follows the one the
app has. The client decodes `gzip`, `deflate`, `br` and `zstd`, removing the last encoding first.
Only apps using the HTTP client need the Brotli and Zstandard modules. The client limits the
response body and each decoding step to 128 MiB. Exceeding that limit raises an error (500).
A URL with a `{name}`
in it still answers 501, as does reading the text of an
error that curl words, or that Guzzle words anew from release to release. A
replayed request gets the answers it was recorded with and sends nothing.

## Compatibility kit, Go side

The method is the [compatibility kit](compat.md)'s: each framework produces values with its
own code, the other consumes them, and every result is pinned by a test, compatible or not. The
PHP side is the same as for Laravel Rust (`COGNATE_FIXTURES_DIR` can name another checkout):
the harness `compat/php/cognate-compat.php`, its PHP fixtures `compat/fixtures/php` (Laravel PHP
13.45.0 on PHP 8.4.22) and its test-only keys `compat/keys.json`.

- **Laravel PHP produces, Laravel Go consumes.** The tests of `go/compat` open the PHP
  fixtures with Laravel Go's own API:
  - `crypt.New`, and the application's own `crypt.DecryptString` (APP_KEY, APP_PREVIOUS_KEYS and
    APP_CIPHER read from the environment);
  - `Decrypt[T]`;
  - the real `middleware.EncryptCookies` of a small Laravel Go app. The app is built with
    `laravel.New`, has an explicit environment, the default global and web stacks plus
    `auth.Session`, the `file` session driver, and no database;
  - `hash.Check` and `hash.NeedsRehash`;
  - `StartSession` with the `file` driver, over a copy of each PHP session file.
- **Laravel Go produces, Laravel PHP consumes.** `go run ./compat/cmd/generate ../compat/fixtures/go`
  writes the fixtures in the layout of `compat/fixtures/rust`, with
  `producer = {side: go, framework: laravel-go, version: 0.5.0, runtime: go1.27.4}`. It runs
  through the same app: `EncryptCookies` on the response cookies, `StartSession` with the `file`
  driver (plain, and with `SESSION_ENCRYPT`), and a real `auth.Login`, which regenerates the ID
  and stores the user's ID and password fingerprint. The tests compare the linked module
  with `laravel.Version` and the version in `go/go.mod`.
  `compat/php/verify-go.php` includes the harness and checks the fixtures with Laravel PHP.

### Results

With freshly generated fixtures, Laravel Go v0.4.0 passed 70 checks against each of
Laravel PHP 12.77.0 on PHP 8.3 and 13.48.0 on PHP 8.4. In the reverse direction, each PHP
version passed 53 checks on the Go fixtures. These include checks for known differences.

| Area | PHP → Go | Go → PHP | Notes |
|---|---|---|---|
| `Crypt::encryptString` ↔ `EncryptString` | **yes** | **yes** | All four ciphers, ASCII, UTF-8, empty, JSON-like and 1 KiB plaintexts, through `crypt.New` and the application's `crypt.DecryptString`. Same `base64(json{iv,value,mac,tag})` envelope (`crypt/crypt.go`). |
| `APP_PREVIOUS_KEYS` rotation | **yes** | **yes** | Previous keys are tried in order (`crypt/crypt.go`). Without them, a payload of the previous key fails with `ErrInvalidMAC` (CBC) or `ErrDecrypt` (GCM). |
| `Crypt::encrypt` ↔ `Encrypt` | no | no | PHP encrypts `serialize()` output, Laravel Go encrypts JSON (`crypt/crypt.go`). `Decrypt[T]` of a PHP payload gives `ErrDecrypt`, and `DecryptString` returns the `serialize()` text, such as `s:5:"hello";`. PHP `decrypt()` of a Go payload returns `false` with an `unserialize()` warning. Workaround, works both ways: `encryptString(json_encode())` opens with `Decrypt[T]`, and `json_decode(decryptString())` reads Go's `Encrypt`. |
| Encrypted cookies | **yes** | **yes** | Through both frameworks' `EncryptCookies`, including cookies of the previous key, sent exactly as the `Set-Cookie` header carried them. The prefix is `hex(HMAC-SHA1(name."v2", key))."|"` on both sides (`cookie/cookie.go`). A value moved to another cookie name is rejected on both sides. Laravel Go drops a cookie of a key the app doesn't have (`middleware/cookies.go`). |
| bcrypt hashes | **yes** | **yes** | `$2y$`, cost 10 and 12, ASCII and UTF-8. `hash.NeedsRehash` and `Hash::needsRehash` agree at cost 12. `hash.Make` writes `$2y$` (`hash/hash.go`). |
| `$2a$` hashes from `golang.org/x/crypto/bcrypt` | n/a | no | Go code outside `hash.Make` writes `$2a$`. `password_verify()` accepts it, but `Hash::check()` with `hashing.bcrypt.verify` on throws "This password does not use the Bcrypt algorithm." |
| Passwords longer than 72 bytes | **yes** | n/a | PHP's hash of a 100-byte password checks in Go, and so do its first 72 bytes alone. `hash.Make` refuses such a password with `ErrTooLong`, a 422 (`hash/hash.go`), where PHP hashes it. |
| Argon2i / Argon2id hashes | no | n/a | `hash.Check` is bcrypt-only, so it returns `false` (`hash/hash.go`). `NeedsRehash` returns `true`. |
| Session cookie → session ID | **yes** | **yes** | Both sides decode the same 40-character ID. With a live entry, Laravel Go keeps the ID. With a missing or expired entry, Laravel Go rotates it while PHP can keep it (`middleware/session.go`). |
| Session data, PHP `serialization = 'php'` (the default) | no | no | Known incompatibility, and destructive. Laravel Go gives the handler an empty session under PHP's ID with a fresh CSRF token. At the end of the request it saves its own payload over the PHP file (`session/session.go`, `middleware/session.go`), and PHP's data and login are gone. PHP's `php` serialization reads a Go payload as an empty session. |
| Session data, PHP `serialization = 'json'` | no | no | Known incompatibility, destructive the same way. Laravel Go nests the data under `data`, next to its own `token`, `flash_new`, `flash_old` and `previous_url` (`session/session.go`). It reads a PHP JSON payload as an empty session. PHP's `json` `Store::start()` sees Go's five keys plus a fresh `_token`: no `theme`, no `_flash`, no `_previous.url`, and `data.theme` is there. (With Laravel Rust, `json` matched.) |
| Logged-in user | no | no | Laravel Go keeps `data._auth.web.id` (the ID as a string, `"42"`) and `_auth.web.fingerprint` (`session/session.go`, `auth/guard.go`). PHP keeps `login_web_<sha1>`. Each side sees a guest. Go's fingerprint is HMAC-SHA256 of the password hash under the raw key bytes. PHP's `password_hash_web` is keyed by the `APP_KEY` string. |
| `SESSION_ENCRYPT` / `EncryptedStore` | no | no | Laravel Go encrypts its JSON payload with `EncryptString` (`middleware/session.go`): PHP's `decryptString()` opens it, but `EncryptedStore` calls `decrypt()` with `unserialize()`, and the `unserialize()` fails. The other way, Laravel Go's `DecryptString` opens PHP's payload but gets `s:N:"{...}";`, PHP's `serialize()` of the JSON. Both sides start empty. |
| `database` session driver (from source, not tested) | no | no | Laravel Go stores the raw payload and a timestamp `last_activity` (`session/migration.go`, `session/database.go`). PHP stores `base64_encode($payload)` and an integer `last_activity`. |

"n/a": nothing to test in that direction.

The two apps don't share a session store. The Go app reads
the PHP user and writes the PHP session only through the bridge, under different
`SESSION_COOKIE` names. On the same domain, a Laravel Go response that sets a cookie with the
PHP app's session cookie name replaces the PHP session cookie in the browser.

### Running the kit

```sh
cd go
go test -count=1 ./compat/...                                          # PHP -> Go, and Go -> Go round trip
go run ./compat/cmd/generate ../compat/fixtures/go
cd ..
COGNATE_COMPAT_AUTOLOAD=<vendor>/autoload.php php compat/php/verify-go.php  # Go -> PHP
```

- Install the dependencies in `compat/php/composer.json` with the same PHP executable that runs
  `verify-go.php`. Use the resulting `vendor` directory for `<vendor>`.
- The PHP → Go tests skip only when no checkout is found (neither this repository nor `COGNATE_FIXTURES_DIR`); the kit's runner fails on any skip.
- The fixtures committed in `compat/fixtures/go` came from Laravel Go v0.2.0. The results above use
  freshly generated ones.

## The bridge's Go client

`go/bridge` (module `github.com/brf-tech/cognate-laravel/go`) is a client of `cognate.bridge/1`, written from
the [protocol](bridge.md#protocol-cognatebridge1) and configured by the same
`COGNATE_BRIDGE_*` variables as the Rust client (`bridge.ConfigFrom(config.ReadEnv("."))`). The PHP
side is the same Composer package.

| Piece | Go API | Notes |
|---|---|---|
| Signing | `DeriveKey`, `DeriveKeyFor`, `PeerKey`, `PeerContext`, `SigningKey.Sign/Verify`, `RequestPayload`, `ResponsePayload`, `ForwardPayload`, `ForwardResponsePayload`, `DownloadPayload`, `CallbackPayload`, `CallbackResponsePayload`, `EncodeHeader`, `NewNonce` | constant-time compare (`hmac.Equal`); the key never prints (`String`/`GoString` redact it); checked against the vectors the PHP and Rust suites read (`php/tests/fixtures/bridge-vectors.json`) |
| Transport | `New(Config, appKey)`, TCP (`http://host:port[/base]`) and Unix sockets (`unix:///path.sock`, `COGNATE_BRIDGE_HOST`), keep-alive pool (`COGNATE_BRIDGE_POOL`, idle timeout), per-attempt timeout, `MaxConcurrency` slots with `QueueTimeout`, retries of idempotent calls only (100 ms doubling to 1 s, a new nonce each time), `MaxResponse` | no proxy from the environment, no transparent gzip, no redirects followed, HTTP/1.1 only |
| Errors | `*PhpError{Status, Code, Message, Exception, ExceptionChain, TraceID, Details}`, `*TransportError`, `*TimeoutError{After, Queued}`, `*InvalidResponseError`, `*ConfigError`, `*RefusedError{Status}`, `*LoopError`; `IsTransient`, `Code`, `Status` | each renders through `web.Fail` (`StatusCode()`, Laravel Go `web/error.go`) as 502, except a PHP method that threw (`application_error`), which is 500 as if it had thrown in the Go app ([bridge-peers.md](bridge-peers.md#decided), decision 3); `RefusedError` with its own status, `LoopError` 508 |
| Calls | `Call`, `CallAs[T]` (a generic method, Go 1.27), `Replayed` (with `Idempotent-Replayed`), `CallOptions{Idempotent, IdempotencyKey, Schema, Timeout, Context, ActingAs}`, `Model(alias, id)`, `As(user)`, `AsID(guard, id)` | an adapter call (`adapter_call`) is a call of the adapter's service |
| PHP side | `Health`, `Schema`, `Check(Expect)` (protocol, digest, timeout under `max_execution_time`, distinct session cookies) | |
| User | `AuthUser(ctx, cookies, *UserOptions{Guard, Replay})`, `PhpUser{Type, ID, RawID, Attributes, Via}` with `Attribute[T]` and `IntID`, `UserMiddleware{Client, Guard, Required}`, `UserOf(ctx)`, `PhpCookies`, `ParseCookies` | the middleware makes the PHP user the request's user with `auth.WithUser` (`auth/auth.go`); a guest is a nil user; a bridge failure is 502, never a guest |
| Session | `SessionWrite(ctx, cookies, Put/Forget/Regenerate/Migrate...)`, `SessionCookie.Cookie()` | never retried; the answered cookie must be the PHP session cookie with a 40-character ID; in the web group, Laravel Go's `EncryptCookies` encrypts it for the browser like PHP's |
| Contexts | `ResolveContext`, `InContext(ctx, ...)`, `WithoutContext(ctx, name)`, `ContextsOf` | calls and forwards made with the context name it in the signed body/envelope, unless they name the same context |
| Forward | `Client.Forward(ctx, *http.Request, ClientInfo)`, `Forwarder` (route middleware), `Client.ForwardRoutes(router, middleware...)`, `ForwardPatterns`, `WithReplay` | see below |
| Package host | `NewHost(HostConfig, appKey, *Adapters)` (an `http.Handler` for a listener of its own), `Adapters{Schema, Services}`, `Call` with `Arg[T]`/`ArgOr[T]`/`Done`, `UserFrom`/`TenantFrom`/`ChainFrom`, `Download`, `ValidationError`, `HTTPError`, `ErrForbidden`/`ErrModelNotFound`/`ErrUnauthenticated`, `PublicError`, `DeclaredError`, `SharedStore`, `SchemaDigest` | Go packages served to the PHP and Rust apps ([bridge-peers.md](bridge-peers.md#the-go-package-host)); a call made inside a host call carries its scope on, and a call to PHP while PHP waits on it is refused (`LoopError`) |

<a id="forwarded-routes-in-laravel-go-v020"></a>

### Forwarded routes in Laravel Go

`ForwardRoutes` registers each forwarded prefix as standard routes for every method
(`routing.Router.Handle`, `routing/router.go`): the prefix and `{prefix}/{path...}`
(`routing/router.go`), a `$` prefix only its exact path, `/` as `/{path...}`. Register them
on the bare router (`laravel.Routes.Bare`, `laravel.go`). Why each choice:

- A standard route's body isn't parsed (`web/body.go`, `web/request.go`); any other
  route reads JSON and form bodies and consumes multipart ones before the handler
  (`routing/table.go`), so nothing would be left to stream to PHP.
- `web.Proxy` drops every upstream `Set-Cookie` (`web/passthrough.go`), so the answer is
  written with `web.Stream` (`web/stream.go`) with PHP's headers as they came, every
  `Set-Cookie` included; without a PHP `Content-Type` the header is kept absent (no sniffing).
- With Laravel Go v0.5.0 the bridge uses `r.AfterResponse` to close the upstream body even when the
  stream callback never runs, as on `HEAD`. Both paths share one close operation.
- The client's address behind trusted proxies, the scheme and the host exist only on
  `*web.Request` (`r.IP()`, `r.IsSecure()`, `web/request.go`), not on the `*http.Request` a
  standard handler gets, so the forward runs in the route's middleware (`Forwarder`), which never
  calls the handler.
- The route has no body limit of Laravel Go's (default 2 MiB for bodies, 16 MiB for multipart,
  `web/kernel.go`, removed with `web.NoLimit`, `web/request.go`, `routing/limits.go`) and no route timeout
  (default 30 s, `routing/limits.go`): `COGNATE_BRIDGE_FORWARD_MAX_BODY` and the time to PHP's
  headers (`COGNATE_BRIDGE_TIMEOUT`) apply; the body streams without a limit, as in Rust.
- The target is `RequestURI`, the browser's bytes: Laravel Go's kernel trims trailing slashes from
  `URL.Path` before routing (`web/kernel.go`), and the target keeps them. The request line
  to PHP is written with `URL.Opaque`, so Go never re-encodes it.
- The global stack still runs before routing (`laravel.go`): `SpoofMethods` turns a
  `POST` with `_method`/`X-HTTP-Method-Override` into `PUT`/`PATCH`/`DELETE`
  (`middleware/spoofing.go`), and the forward is sent and signed with that method. PHP's
  `ForwardedRequests` verifies the method the request was sent with (`getRealMethod()`), and
  Laravel's override still routes it. `SecurityHeaders` adds `X-Frame-Options:
  SAMEORIGIN` and `X-Content-Type-Options: nosniff` to a forwarded answer that has none
  (`middleware/security.go`), and the kernel adds `X-Request-Id`: PHP's own answer doesn't carry
  them.
- Outside the web group, Laravel Go's `EncryptCookies` (`middleware/cookies.go`) doesn't run,
  so the browser's `Cookie` header reaches PHP unchanged.

net/http details the client handles:

- The default transport resends a replayable request (a body-less one, or one with an
  `Idempotency-Key` header) when a reused connection fails after it was written
  (`net/http/transport.go`, `shouldRetryRequest`), with the same nonce, which PHP refuses as
  `nonce_reused`. Requests with a body have no `GetBody`, so they are never resent there, and
  `nonce_reused` counts as transient for the client's own retries of idempotent calls.
- `DisableCompression` (no `Accept-Encoding: gzip` of the client's own, no transparent
  decompression), no `User-Agent` of the client's own on a forward (`Header["User-Agent"] = nil`),
  `Proxy: nil` (no `HTTP_PROXY` from the environment).

### Tests

`go test ./bridge` runs the client against a stand-in PHP side, over TCP and a Unix socket, and inside
a real Laravel Go app: signatures, forged and unsigned answers, timeouts, retries, sessions, contexts
and forwards. `go/bridge/e2etest` runs it against the PHP app of
[`examples/medialibrary`](../examples/medialibrary): calls, the logged-in user, uploads and downloads,
tenants, forwarded pages, Livewire updates and session writes.

The `go` workflow runs every test of the module. Those of the two `e2etest` packages need the PHP app and
skip there, each by name; any other skipped test fails the workflow.
