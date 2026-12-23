# The Go target: Laravel PHP → Laravel Go (design and trial, pre-alpha)

The Go target is the Laravel Go sibling of [Cognate](https://github.com/brf-tech/cognate-laravel). It does for
[Laravel Go](https://laravel.com/go/docs) what Cognate does for Laravel Rust, with the same method:
facts read from the PHP app, deterministic rules (no LLM), a review list for what the rules can't
prove, and a differential test against the running PHP app before any unit counts. This page is
the design and the trial's measured results (2026-12-05), with a
[recommendation](#recommendation) and Burak's decision: both targets are primary.

## Contents

1. [The pinned target](#the-pinned-target)
2. [How the Go target uses Cognate](#how-the-go-target-uses-cognate)
3. [Extension points the Go target needs from Cognate](#extension-points-the-go-target-needs-from-cognate)
4. [Layout, and merging with Cognate later](#layout-and-merging-with-cognate-later)
5. [The Laravel Go target](#the-laravel-go-target)
6. [IR → Laravel Go](#ir--laravel-go)
7. [What Laravel Go doesn't have](#what-laravel-go-doesnt-have)
8. [Where Laravel Go's defaults differ from PHP](#where-laravel-gos-defaults-differ-from-php)
9. [The services and the islands in Go](#the-services-and-the-islands-in-go)
10. [Compatibility kit, Go side](#compatibility-kit-go-side)
11. [The bridge's Go client](#the-bridges-go-client)
12. [The translation slice and the differential test](#the-translation-slice-and-the-differential-test)
13. [Measurements](#measurements)
14. [Results](#results), with the [recommendation](#recommendation)
15. [Go parity](#go-parity)
16. [Decisions](#decisions)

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

The original trial used Laravel Go v0.2.0. Its source line references and measurements
describe that release unless a newer one is specified. The [compatibility kit](#compatibility-kit-go-side)
includes separate checks against v0.5.0.

**Upgrading to v0.5.0.** Regenerate the app and its `go.sum` together. Generated code needs no
edits. A query outside a transaction now runs once more when its connection was lost, so a write can
apply twice, as in PHP. Starting a transaction isn't repeated. See
[Lost database connections](generate.md#lost-database-connections).

## How the Go target uses Cognate

The Go target never copies Cognate code. The parts both converters need are Cognate's, and the Go target
consumes them as a library or as a tool. **Since 2026-12-06 the Go target lives in Cognate's repository**
(merged with its history, at the same paths), so it uses the generators of the same checkout
through a path dependency, with no pinned commit. Until then it was pinned to one Cognate commit,
last `51f264b`. The tools that judge the pilots, `cargo cognate diff` and the recordings, are still
v0.12's (`0f087e1`):

| Shared part | Where it lives | How the Go target uses it |
|---|---|---|
| PHP facts (`php/bin/cognate-facts`, `cognate.php-facts/1`) | Cognate `php/` | the tool, as is; its JSON is the generator's input |
| The auditor's `audit.json` | Cognate `crates/cognate-audit` | the tool, as is |
| Facts loading, PHP parsing (mago), schema reading, the decisions into the IR, `review.json`, `--decisions`, `--diff` coverage, the report | Cognate `crates/cognate-gen` | a path dependency of `crates/cognate-go-gen` (the workspace's `cognate-gen`); the Go target adds a second target over the same IR ([extension point E1](#e1-a-public-analysis-and-a-pluggable-target)), and the report's counts are recounted for each target's own code |
| The differential harness (`cargo cognate diff`, `cognate-diff record`/`smoke`, `cognate.diff/1`) | Cognate `crates/cognate-diff`, `php/bin/cognate-diff` | the tool, as is: a candidate is a base URL (Cognate `docs/diff.md`, "The contract a candidate meets"), so a Go app is judged exactly like a Rust one, with the same recordings |
| The bridge's PHP package (`brf-tech/cognate-laravel`) and protocol `cognate.bridge/1` | Cognate `php/src`, `docs/bridge.md` | the same Composer package in the PHP app; the Go target adds a Go client of the same protocol |
| The compatibility kit's PHP harness and PHP fixtures | Cognate `compat/php`, `compat/fixtures/php` | the PHP fixtures are read by the Go target's Go tests as they are; the harness checks Go's fixtures ([E2](#e2-an-includable-compatibility-harness)) |

**Mechanics (until the merge).** `crates/cognate-go-gen/Cargo.toml` named `cognate-gen` by git URL
and full `rev`, so `Cargo.lock` recorded the exact commit, and the tools (`cargo-cognate`,
`cognate-facts`, `cognate-diff`) ran from a checkout of that same commit (`git archive <sha>`), never
from a working tree.

## Extension points the Go target needs from Cognate

Each one is a separate, small Cognate PR that changes no generated byte (every golden stays as it
is), merged before the Go target uses it.

**Status (2026-12-05): all merged.** E1 (a) is PR #21, E2 (a) #23, E3 #24. The Rust-text
layer described under E1 is gone too: config values and job field types became typed (#22),
the services and the islands a typed, target-neutral tree (`php_ir`, #26), the body layer's
remaining Rust paths `ClassRef`/`ObjTy`/`ExcNew`/`ThisProp` (#27), and the app's
`withExceptions` callbacks a typed tree (`error_ir`, #28). Each of those changed no generated
byte: every golden unchanged, both pilots generated byte-identical, and the pilots' replays equal
to v0.12's request by request (583 requests in 7 recordings, 0 different). Then the latent defects
found while reading the services translator were fixed with tests, the bridge's
forwarded-form signature check, and the fixtures' names moved to synthetic domains with a
full-tree scan (#30). In the Go-parity phase: a tenant an app function starts stays for its
caller in both targets, with typed IR marks (`AppFn.tenant`, `AppE::Call.tenant`) and a typed
walk, a response a variable holds is moved when returned, and the
herbarium-app fixture (#32). The sections below keep the design as it was proposed, so the choices
can be followed.

### E1: a public analysis and a pluggable target

**Needed for the generators.** Today `cognate_gen::generate_with` runs the decisions, builds the
`ir::App` and renders it with `target::default_target()` in one function
(`crates/cognate-gen/src/lib.rs:134-597`); the IR never leaves the crate, and a few body
submodules whose types the IR holds are private (`body.rs:12-51`: `carbon`, `computed`, `events`,
`island`, `methods`, `seed`, `cache`).

- **(a) In-process target (recommended).** Split `generate_with` into
  `pub fn analyze(&Options, Facts, DbSchema) -> Result<Analysis>` (the `ir::App`, the units, the
  review items, the coverage, everything the report needs) and
  `pub fn render(&Analysis, &dyn Target) -> Generated`; `generate_with` becomes
  `render(&analyze(..)?, &default_target())`, byte for byte what it writes today. Make the seven
  private body submodules `pub`. `Target` is already a public trait (`target/mod.rs:22-28`);
  the Go target implements it in `crates/cognate-go-gen` as `LaravelGo`. Cognate's tests prove neutrality:
  every golden unchanged, `cargo cognate generate` on both pilots byte-identical before and after.
  The report each target writes counts that target's code: finishing it recounts the complete
  routes, the coverage and the diff coverage's split from the units, after the target has
  marked what it stubs.
- **(b) The IR as a JSON contract.** `cargo cognate generate --emit-ir ir.json` (serde derives on
  every IR type) and a generator written in Go that reads it. Language-neutral, but a second
  schema to keep stable, many derives, and the same Rust-text limitation as (a), below.
- **(c) A Go target inside cognate-gen.** What the first plan proposed; ruled out by the decision to
  keep the Go target in its own repository until the merge.

**A limit of the IR as it is, for any second target.** The framework layer of the IR is
structured: models, fields, relations, routes, inputs and rules, middleware, handler bodies
(`body::S`, `body::E`, `body::app::AppS`/`AppE`), jobs, commands, policies. The PHP-value layer is
not: the application services are translated straight from the PHP syntax tree into Rust text
(`services.rs`, whose expression type is `X { code: String, ty: T }`, `services.rs:3267-3272`;
`ir::ServiceModule.code`, `ir.rs:233-247`), and so are the "islands" a handler hands to the
services rules (`E::Island { code }`, `body.rs:659-663`), config values (`PhpConfigValue`, Rust
`php_rt::Value` expressions, `ir.rs:121-128`) and job field types (`ir::Job.fields`, Rust types).
A Go target can render everything structured, but a unit that holds Rust text is a gap for it.
Options for that layer, none needed for the trial (Burak chose the second, done now rather than
later: see the status above and [Decisions](#decisions) 4):

- keep it as a the Go target gap in the trial and count how many recorded requests depend on it
  (recommended for now: it measures the structured layer cleanly);
- later, a Cognate refactor that makes the services rules emit a structured, typed IR with a Rust
  renderer (large; the natural step of the merge into one connector);
- a parallel Go translator of the services in the Go target (rejected: it duplicates `services.rs`).

**A second limit: the decisions know laravel-rust.** Some decisions are made against laravel-rust
0.1.5's abilities, not PHP's: which routes share a dispatcher (matchit's rule that parameters at
the same position conflict, `routes.rs:944-1010`), which methods a route registers (QUERY,
`routes.rs:600-640`), which Laravel middleware has a counterpart (`routes.rs:1166`), and which
bodies stop at a "runtime gap" where laravel-rust can't follow PHP (`body_tx.rs`). The IR a second
target receives is therefore already shaped for Rust. In the trial the Go target takes it as it
is: a dispatcher works under any router, and where Laravel Go can do more (it registers any method)
or less (whole-segment parameters only, `internal/routepattern/routepattern.go:45-46`) the Go
target adds its own dispatcher or gap. For the merge, the clean form is a list of each target's
capabilities that the decisions read (a later extension point, not needed now).

### E2: an includable compatibility harness

**Needed for the kit's Go → PHP direction.** Cognate's `compat/php/cognate-compat.php verify [DIR]`
already reads fixtures from any directory, but its expectations are Laravel Rust's (for example
that the JSON session layout matches PHP's, `cognate-compat.php:561-575`, and the Rust user key),
and the file runs its CLI on include (`cognate-compat.php:597-612`), so the Go target can't reuse its
functions.

- **(a) Includable harness (recommended).** Guard the CLI dispatch so it runs only when the file is
  the entry script (`if (realpath($argv[0] ?? '') === __FILE__)`), nothing else changes. The Go target's
  `compat/php/verify-go.php` includes it and uses its helpers (`appEncrypter`, `decryptCookies`,
  `sessionStore`, `sessionGuard`, `Checks`, `same`, ...) with Laravel Go's expectations.
- **(b) Expectations by producer.** `verify` picks the session checks by `producer.framework`
  (`laravel-rust` today, `laravel-go` added). Puts Go knowledge into Cognate before the merge.
- **(c) A separate PHP harness in the Go target.** Rejected: a copy.

### E3: the bridge's signing test vectors as data

The shared vectors live as constants in two test files (`crates/cognate/src/protocol.rs:240-340`,
the PHP `SignerVectorTest`). Moving them to one JSON file (`php/tests/fixtures/bridge-vectors.json`)
that both suites read lets the Go client's tests check the same bytes without restating them.
Recommended, small; without it the Go target's tests restate the documented vectors.

### Not needed

- **The differential harness**: a candidate is a URL, so `cargo cognate diff` judges a Go app as it
  is. The replay shim's contract (`X-Cognate-Replay-*`) is implemented by the generated Go app.
- **The bridge's PHP package and protocol**: used as they are; the Go client speaks
  `cognate.bridge/1` and reads the same `COGNATE_BRIDGE_*` variables.

## Layout, and merging with Cognate later

The Go target mirrors Cognate's layout so the merge into one connector repository is mechanical:

```
crates/cognate-go-gen/
  src/target/laravel_go.rs       the Laravel Go target over Cognate's IR       -> cognate-gen/src/target/
  templates/laravel-go/          files the target writes as they are          -> cognate-gen/templates/
  tests/golden/, tests/fixtures/ synthetic fixtures and their generated apps  -> cognate-gen/tests/
crates/cargo-cognate-go/               `cargo cognate-go generate` (cargo cognate's options) -> a `--target` option of cargo-cognate
go/                              one Go module: bridge/ (the client), compat/ (the kit's Go side)
compat/fixtures/go/              fixtures Laravel Go writes for Laravel PHP     -> compat/fixtures/go/
compat/php/verify-go.php         Laravel Go's expectations over Cognate's harness
docs/go.md                       this page                                      -> docs/go.md
docker/cognate-go-dev/                 the build image
```

The Go module's path is `github.com/brf-tech/cognate-laravel/go`; generated apps take it with a `replace`
directive to a local path (the counterpart of `--cognate-path`), since nothing is published.

## The Laravel Go target

The generated app follows the Laravel Go skeleton (`docs/structure.md`): module path `app`
(`docs/structure.md:46`), `main.go` calling `laravel.Run(bootstrap.Options())`
(`docs/structure.md:86`, `command.go:43`), explicit registration lists in `bootstrap.Options` (no
directory scanning, `docs/structure.md:179`), views embedded from `resources/views`
(`laravel.go:129-135`). No code generation step and no cgo: the module has no `go:generate`
directive and no `import "C"`; SQLite is `modernc.org/sqlite` (`db/sqlite/sqlite.go:29`), pure Go.

`cargo cognate-go generate` (`crates/cargo-cognate-go`) takes `cargo cognate generate`'s inputs and options
(`--php-facts --audit --database/--schema/--pg-schema --out --name --decisions --diff`) plus
`--cognate-go-path`. It runs Cognate's `load` and `analyze` (E1), renders the analysis with
`cognate_go_gen::LaravelGo` (a `cognate_gen::target::Target`, id `laravel-go`), adds the target's
own gaps and review entries to the report (`cognate_go_gen::notes`), and writes with `cognate_gen::write`
(`cognate/report.json`, `cognate/schema.json`, `cognate/review.json`), so the report has Cognate's
format and Cognate's tools read it.

Rust callers can import `cognate_go_gen::LaravelGo` or `cognate_go_gen::target::laravel_go::LaravelGo`.
Both `cognate_go_gen::LaravelGo02` and `cognate_go_gen::target::laravel_go_0_2::LaravelGo02`
temporarily alias the current target. Import `cognate_gen::target::Target` to call
`target.version()`. For a Rust report value, call `report.target.version()`.
Custom targets still implement `laravel_rust()` during the transition.

Below, `templates/..` is `crates/cognate-go-gen/templates/laravel-go/..` and `golden/<app>/..` is
`crates/cognate-go-gen/tests/golden/<app>/..`.

| Path | What |
|---|---|
| `go.mod` | `module app`, `go 1.27`, `require go.laravel.com v0.5.0`. With the bridge and `--cognate-go-path`, the module also declares `require github.com/brf-tech/cognate-laravel/go v0.0.0` and a `replace` directive. |
| `go.sum` | the pinned module set (a template, checked once against sum.golang.org; builds run with `GOFLAGS=-mod=readonly`) |
| `main.go` | `laravel.Run(bootstrap.Options())` (`command.go:31-64`) |
| `bootstrap/app.go` | `Options()`: routes, the IR's driver, `migrations.All`, `models.Morphs`, `Configure`, the middleware stacks, `Errors.Render = php.Render`; the replay shim's act-as loader |
| `routes/{web,api,bare}.go` | `Routes.Web/API/Bare` (`laravel.go:354-382`); `php.Params(handler, names...)` adapts a generated handler to Laravel Go's path values |
| `handlers/*.go` | one file per PHP controller; `func(r *web.Request, params []string) *web.Response` |
| `handlers/app_code.go` | the app's own methods its handlers call (`app_fns`): `App<Name>(r, params...) (T, error)`; one that may start a tenant returns the request first, `(*web.Request, T, error)` ([below](#the-bridge-and-tenants-in-the-generated-app)) |
| `handlers/middleware.go` | the app's own middleware whose `handle()` Cognate translated: `Middleware<Module>` (a `web.Middleware`), or `Middleware<Module>(params ...string)` for one with parameters |
| `services/<module>.go` | the application services (php_ir, [below](#the-services-and-the-islands-in-go)), package `services` |
| `phprt/*.go` | PHP's value semantics for the services (templates; `phprt/config_app.go` is generated from the app's config) |
| `bridgeapp/{bridge,tenancy,guards}.go` | the bridge's client; stancl/tenancy's tenants; PHP-only session guards |
| `inputs/*.go` | one struct and `Validate<Name>(r)` per inline `validate()` |
| `models/*.go` | one model each: `db` tags, `TableName()`, relation fields, `PHPArray()` (Eloquent's toArray()) |
| `database/migrations/migrations.go` | the base schema as the live DDL |
| `resources/{views,errors}/*.tmpl`, `resources/resources.go` | converted Blade views, embedded |
| `php/*.go` | the PHP-behaviour runtime for handlers (templates, not per app); `php/error_callbacks.go` is generated ([below](#the-apps-withexceptions-callbacks-error_ir)) |
| `cognate/php/cognate-bridge.php` | the PHP configuration for the generated Go application, including services only for emitted adapter calls |
| `cognate/cognate-diff.toml` | `clock = "recorded"` |

## IR → Laravel Go

The tables compare each IR construct (`crates/cognate-gen/src/ir.rs`, `body.rs`) with
its Laravel Go API and explain how the generated code handles differences that the
differential test sees (status, `content-type`, `location`, `content-disposition`,
`www-authenticate`, `set-cookie`, the body, per-table database changes; Cognate
`crates/cognate-diff/src/config.rs:63-68`). The last column compares with the Rust target.

### App, configuration, database

| IR | Laravel Go | Where PHP differs, and what the generated code does | vs Rust |
|---|---|---|---|
| `App` | `main.go`: `laravel.Run(bootstrap.Options())` (`command.go:31-64`); `laravel.Options` (`laravel.go:84-350`); `Routes{Web, API, APIPrefix, Bare, Health}` (`laravel.go:354-382`) | `.env` is loaded by `Run`, process variables take precedence (`config/env.go:45-50`) | same shape |
| `Driver` | `Options.Drivers` opt-in (`laravel.go:181-184`): `db/postgres` (pgx v5.12, `db/postgres/postgres.go:43-54`), `db/sqlite` (`modernc.org/sqlite`, `db/sqlite/sqlite.go:29`) | Laravel Go reads `DATABASE_URL`, `DB_CONNECTION`, `DB_TIME_PRECISION`, ... and never `DB_HOST`/`DB_DATABASE` (`config/database.go:97-113`): the generated config builds the URL from PHP's `DB_*` names. `DB_TIME_PRECISION=0` so timestamps are written as PHP writes them (default: microseconds, `config/database.go:111`). Laravel Go enables sticky reads by default. For a split connection, the generated app [defaults to replica reads or requires an explicit `DB_STICKY`](generate.md#reads-after-writes) according to the PHP configuration. | Rust: env names matched PHP's |
| `timezone` | none: Laravel Go uses the server's zone (`docs/time.md:52`, `internal/scope/clock.go:31`) | the generated clock carries `app.timezone` itself | same as Rust (own clock) |
| `Section`, `php_config` | `config.Config` is a fixed struct read from the environment (`config/config.go:279-371`); app config files have no counterpart | a generated `config` package: constants and `env()` reads, PHP's `config()` tree | same |
| `Migration` | `db.Migration{Name, Run, NoTransaction}` (`db/migrate.go:28-44`) in `Options.Migrations`; `migrations(id, migration, batch)`, the same table as PHP (`db/migrate.go:71,220-233`); no down migrations (`docs/migrations.md:115`) | a PHP migration name counts as run on both sides, as with Laravel Rust; `migrate:fresh` drops `current_schema()`'s tables (`db/schema.go:309-316`); PostgreSQL `timestamps()` is `timestamp(6)` (`db/schema_grammar.go:690-693`), PHP `timestamp(0)`: the base migration writes the live column types | same |

### Models and queries

| IR | Laravel Go | Where PHP differs, and what the generated code does | vs Rust |
|---|---|---|---|
| `Model` | a struct with an `ID` field, `db:"col"` tags, `TableName()` (`model/model.go:240-285`) | composite keys unsupported (`model/model.go:255-285`): (a); UUID/ULID keys (`model/model.go:180-220`) | Rust: `#[model]` macro |
| `Field` nullable | pointer fields (`docs/models.md:183`); NULL into a non-pointer fails the scan (`db/values.go:184-185`) | — | `Option<T>` |
| `Field` default | `db:",default"` (zero value left to the database, `model/write.go:253-260`) | without it `Create` writes Go's zero value over the column default: every column with a database default gets the tag | `#[default]` |
| casts | `bool`, `db.JSON[T]` (`db/json_column.go:27`), `time.Time`, `date.Date` (`date/civil.go:126`), `numeric.Decimal` (`numeric/numeric.go:50`), named string types as enums (`docs/models.md:230-253`), `crypt.Encrypted[T]` (`crypt/encrypted.go`) | no `hashed` cast: the generated write is `php.HashedCast` (php/casts.go), PHP's `castAttributeAsHashedString` (a hash PHP recognizes kept when its bcrypt cost is within `BCRYPT_ROUNDS`, else `hash.Make`, `hash/hash.go:106`). The model holds an `encrypted` (text) cast's stored payload as a string: a write encrypts it (`php.Encrypt`, `crypt.EncryptString`) and a read decrypts it (`php.Decrypt`), as the Rust target does; the compatibility kit's vectors prove both formats (PHP's payloads and hashes in php_test.go). A payload Laravel Go can't decrypt, a value longer than bcrypt's 72 bytes (Laravel Go refuses it, PHP's hasher may not) and a missing key fail closed (501). `Encrypted[T]` isn't used: it refuses JSON (`crypt/encrypted.go:87`); an encrypted field stays out of the model's JSON on both targets | `PasswordHash` type |
| timestamps | only columns named `created_at`/`updated_at` (`model/model.go:275`), written in UTC from the application clock (`model/model.go:465-467`) | the application clock can't be frozen per request (below): the generated code sets both from its own clock on every write PHP stamps, as the Rust target does; a row of a model PHP doesn't stamp is updated through its table (`db.Table`), since a model query sets `updated_at` itself (`model/query.go:863`); custom timestamp names: (a) | same workaround |
| JSON of a model | `json` tags, `json:"-"` hides (`docs/models.md:1170-1205`); `time.Time` prints RFC 3339 without trailing zeros (`docs/model-relationships.md:1587`) | PHP prints `2024-01-01T00:00:00.000000Z`: a generated time type with PHP's `MarshalJSON`; no `$appends`/accessors (`docs/models.md:1170-1205`): a column with an accessor or a mutator is left out, and a model's JSON that shows an appended attribute, goes through the model's own `serializeDate()`/`toArray()` (or another `Arrayable` method) or whose own code hides or shows a column makes the statement a 501; a column the model leaves out (a PostgreSQL `timestamp with time zone` outside a fixed-UTC app, an unmapped type) makes the statement a 501 unless PHP's JSON hides it too ([Models](generate.md#models)) | Rust: same need, same check (shared IR) |
| `Relation` | `model:"belongs_to\|has_many\|..."` tags (`model/model.go:26-92`), `With`/`Load` (`model/load.go:52-133`); morph type defaults to the snake_case type (`model/morph.go:22-28`) | no lazy loading, an unloaded relation is just nil (`docs/model-relationships.md:106`): the generated code eager-loads every relation a body reads; `MorphName()` returns PHP's class or morph-map alias; pivot under `json:"pivot"` | same (Rust has no lazy loading either) |
| `E::Query` | `model.Query[T]()` (`model/query.go:46`): `Where*`, `OrderBy` (`:387`), `Limit` (`:438`), `First`/`Find` (`:574-588`), `Count` (`:625`), `Exists` (`:630`), `Pluck` (`:682`), `LockForUpdate` (`:458`, a no-op on SQLite, `db/query.go:1377-1381`) | `First` returns `*db.NotFoundError` (a 404 with "Not Found", `web/error.go:542-543`) where PHP's `first()` returns null and `firstOrFail()` says "No query results for model [App\Models\X] 1": the generated code maps both. A filter with an optional value on a NOT NULL column (Cognate's query guards: PHP's `where($col, null)` matches no row there) runs the query only when the value is there; otherwise the result is the empty one (no rows, null, 0, false, `[]`), and `firstOrFail()`/`findOrFail()` throw the same ModelNotFoundException as without a row (without a key for `firstOrFail()` and `findOrFail(null)`, whose key is bound before the guards, as on the Rust target) | Rust: `find` + PHP's message |
| writes | `model.Create` reloads the row (`RETURNING *`, `model/write.go:813-814`); `Save` writes every column and always touches `updated_at` (`model/write.go:272-285`); `Update` skips a no-op (`model/write.go:313-322`); `Increment` (`model/write.go:367`); no mass-assignment rules (the generator applies the PHP model's), an unknown column panics (`model/model.go:388-398`) | PHP's `save()` on a clean model runs no query: the generated code checks the dirty set it tracks. A write to a model variable (Cognate's `AppS::Write`: `update([...])` where every value is written, `increment()`/`decrement()`) is a keyed `Update` with `updated_at` from the request's clock and an increment as `"column" + n` (`php.Adding`, so NULL stays NULL), then the same values on the variable (a time as Eloquent reads it back), as the Rust target's `keyed_update`. `fresh()` and `refresh()` read the row again by its key, [on the writer](generate.md#reads-after-writes) (`db.Writer`). `fresh()` gives a copy without relations (`php.Find`), or null once the row is gone. `refresh()` puts the row into the variable (`php.FirstOrFail`: a row that is gone is ModelNotFoundException without a key), then loads the top-level relations the variable had again (`php.Load`), by the new row's keys and with ordinary read routing, as PHP and the Rust target do. `$m->attr = ..; $m->save()` (Cognate's `AppS::Snapshot`, `SetField`, `Save`) holds each attribute's original before its first change and writes only when one differs from it (isDirty(): `php.Changed`, `PtrChanged`, and `TimeChanged` in whole seconds as originalIsEquivalent() compares dates), the changed attributes and `updated_at` by the model's key, then runs the `updated` observers, as the Rust target does; getChanges() in an observer and the change check of a JSON attribute fail closed. An array value bound to an integer column is `php.BindInt`, as Connection::prepareBindings() and PDO bind it | similar |
| find-or-create | `FirstOrCreate` (sorts its where clauses, reads from the writer, `model/write.go:606-666`), `UpdateOrCreate` (`model/write.go:672`); **no `FirstOrNew`** | `firstOrNew` is generated as a query plus a draft | Rust had all three |
| model events | hooks `Creating`, `Updating`, `Deleting` (`model/hooks.go:24-55`); events `Created`, `Updated` (with `Changes`), `Deleted` (`model/events.go:10-57`); listeners run after the commit by default (`docs/events.md:390`), `laravel.ListenAtDispatch` runs them in place (`docs/events.md:439-461`) | no `saving`/`saved`/`retrieved`, no observer classes, no `getOriginal`/`isDirty`/`wasChanged`: the generated code calls the translated observer methods itself at PHP's points, as the Rust target does | similar |
| `DB::transaction` | `php.Transaction` over `db.Transaction` (`db/tx.go:46`): a `BEGIN` on a lost connection runs once more, nested = savepoint (`db/tx.go:33-34`), `db.AfterCommit` (`db/tx.go:435`) | — | same |
| `E::Island`, `E::Service`, `ServiceModule` | — | proposed as a Go gap; since R2 a typed tree (`php_ir`) that the Go target prints over its own PHP runtime (`app/phprt`), see [The services and the islands in Go](#the-services-and-the-islands-in-go) | Rust: translated |

### HTTP

| IR | Laravel Go | Where PHP differs, and what the generated code does | vs Rust |
|---|---|---|---|
| `Route` | `Get` (answers HEAD) / `Post` / ... / `Match` / `Any` (`routing/router.go:94-163`), `Prefix`, `Name`, `Middleware`, `Without`, `Group` (`routing/router.go:242-333`); web group, `/api` group with a JSON 404, bare (`router.go:350-372`) | PHP's API routes have no session; Laravel Go's API stack is empty too (`laravel.go:1001-1015`) | similar |
| route parameters | `{x}`, `{x?}` (trailing only), `{x...}`, `{x:column}` (`internal/routepattern/routepattern.go:38-61`); a parameter must fill a whole segment, `{name}.js` is a boot error (`routepattern.go:45-46`) | `Dispatcher` (the IR's own construct for this): one catch-all route that matches like PHP | same as Rust |
| `where()` | `Where`/`Number`/`Matches`... (`routing/constraint.go:31-103`); a failed constraint is a 404, it never falls through (`constraint.go:132-145`) | dispatcher when another PHP route would match | same |
| route order | `http.ServeMux`: the most specific pattern wins, ambiguous ones fail at boot (`routing/router.go:20-22`, `table.go:226-240`) | PHP: the first registered wins; a dispatcher keeps PHP's order where they would differ | Rust: matchit takes a literal before a parameter; a dispatcher on the paths two routes both match keeps PHP's order, and a pair it can't express answers 501 for both |
| 404 / 405 | `web.Abort(404)` (`table.go:362`); 405 with `Allow` and "Method Not Allowed" (`table.go:377-390`) | PHP's 405 says "The X method is not supported for route Y. Supported methods: ..."; the generated fallback answers PHP's text | same need |
| `RedirectRoute` | `Redirect`/`PermanentRedirect` (`router.go:165-193`) | answered by the generated handler as PHP's `RedirectController` (relative `Location`, Symfony's HTML body) | same |
| redirects in bodies | `web.Redirect`: `Location` verbatim, no body, no content type (`web/response.go:100-107`) | A generated helper reproduces the absolute URL from PHP's `url()->to()` and Symfony's HTML redirect page. | same need |
| route model binding | none implicit; `model.FromRoute[T]` (`model/route.go:31-43`) | PHP's 404 message, as above | same |
| `MiddlewareStub` | `web.Middleware{Handle(r, next)}` (`web/web.go:48-58`); the response stays mutable after `next` (`web/response.go:25-27`); stacks `Global`/`Web`/`API` with `Replace`/`Remove` (`laravel.go:966-994`) | Laravel Go's defaults (`laravel.go:1000-1015`) differ from PHP's: `TrustHosts` answers 400 for any host but `APP_URL`'s outside local/testing (`middleware/hosts.go:26-40`), `TrimStrings` uses `strings.TrimSpace` (`middleware/input.go:10-65`); the generated stacks are PHP's (Laravel Go's removed, PHP's translated) | Rust: same approach |
| request accessors | `r.PathValue`, `r.Query[T]`, `r.Bind[T]`, `r.JSON[T]`, headers, cookies (`web/request.go:202-603`); attributes through `context.WithValue` (`docs/context.md:107-145`) | **no merged `$request->input()`** (`web/bind.go:33`, `web/validate.go:19-22`): a generated helper merges query and body as PHP does; body limit 2 MiB (`web/kernel.go:293-298`) where PHP's `post_max_size` is 8M | Rust: `Request::input()` crate-private, same helper |
| `Input` + `Rule` | `Rules()` + `rule.Field` (`web/validate.go:19-56`), `Authorize` hook (`validate.go:36-41`); 422 `{"message": "... (and N more errors)", "errors": {...}}` (`web/error.go:185-203`); PHP's English messages (`validation/messages.go:121+`) | an int field rejects text without any rule (`validate.go:62-72`), PHP doesn't: generated inputs keep strings and run PHP's rules | to measure |
| `Authorization` | `auth.Authenticate` (`auth/middleware.go:15-76`), policies `auth.Ability[U]` with `ctx` since v0.2.0 (`auth/policy.go:28-148`) | — | similar |
| body `S`/`E` | `func(r *web.Request) *web.Response` (`web/web.go:39`); `web.JSON` (json/v2, `web/response.go:77-85`), `web.Error{Status, Message}` (`web/error.go:39-50`) | json/v2 doesn't write `\/` or `\uXXXX` and prints `1.0` as `1`: JSON responses go through a generated PHP `json_encode` (Laravel's `JsonResponse` flags); `abort(s, msg)` becomes a generated error type that answers PHP's envelope (`Responder`, `web/error.go:247-252`) | See [JSON response bytes](#json-response-bytes) |
| errors, `withExceptions` | `Options.Errors = web.Errors{Ignore, Report, Render, Respond, DontFlash}` (`web/error.go:254-278`); JSON when the route is JSON, the first `Accept` is JSON, or AJAX (`web/request.go:424-429`) | production 5xx "Server Error" as PHP; the generated `Render` answers PHP's envelopes and error pages | same |
| `ErrorPages`, Blade views | `html/template` only (`internal/viewset/viewset.go:1-3`); `errors.404`/`4xx`/`5xx` views get `web.ErrorPage` (`web/view.go:251-286`) | `html/template` escapes `"` as `&#34;` and `'` as `&#39;`, Blade as `&quot;` and `&#039;`; no raw output without `template.HTML`: converted Blade views render with `text/template` and generated PHP escaping functions, served with `web.HTML` | Rust: MiniJinja + PHP filters |
| `Lang` | none (no translator, no locale: a search for `translat\|locali[sz]\|trans_choice\|i18n` finds only unrelated hits; validation messages are a fixed English map, `validation/messages.go:123`) | (a): the generated translator (Laravel's `Translator` rules), as in Rust | same |
| `Health` | `Routes.Health` (`laravel.go:354-382`) | PHP's `/up` page is generated | same |
| replay shim | global middleware, prepended | `X-Cognate-Replay-Now`: Laravel Go's clock is one per application and only tests can stop it (`internal/scope/clock.go:9-38`, `laraveltest/clock.go:18-63`): the generated clock is a per-request `context.Context` value. `X-Cognate-Replay-Http-Fakes`: a per-request `http.RoundTripper` through `httpclient.Transport` (`httpclient/application.go:222`). On an authenticated replay with `X-Cognate-Replay-Reconnect: 1`, the shim drains idle connections in the default writer pool through `DB.Pool()` and in each cached PostgreSQL tenant schema pool. See [pooled candidates](diff.md#pooled-candidates) | Rust: task-local values; the same limit on the framework's own clock |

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

| IR | Laravel Go | Where PHP differs, and what the generated code does | vs Rust |
|---|---|---|---|
| session | `StartSession` (`middleware/session.go:19-71`); `SESSION_DRIVER` defaults to `cookie` (`config/config.go:298`), PHP 13 to `database`; payload `{"token","data","flash_new","flash_old","previous_url"}` (`session/session.go:57-66`) | the two apps keep separate sessions under different cookie names, as with Cognate (see the kit below) | same decision |
| PHP guards, `PhpUser` | one session guard, `auth.Session[U]` (`auth/guard.go:38-100`); one guard per context (`internal/authguard/authguard.go:17-18`); a user without a login: `auth.Via` (`auth/middleware.go:78-120`), `auth.WithUser` (`auth/auth.go:162-179`) | the PHP user comes through the bridge (`auth/user`), and `auth.WithUser` makes it the request's user | Rust: `PhpUser` extractor |
| `BridgeWiring.forward` | bare routes `{path...}` per prefix | the Go client's forward handler | same |
| `BridgeWiring.tenant` | per-connection `search_path` (`config/database.go:70-72`, `db/db.go:205-220`), `db.Open` + `conn.Context` (`docs/database.md:884-899`) | PHP resolves the tenant through the bridge; the request's queries run on the tenant's connection | similar |
| `adapters` | — | `bridge.Call` with the adapter's service and method | same |
| `Job` | a struct with `Handle(ctx) error` in `jobs.All` (`docs/queues.md:246-290`), `queue.Options` (`queue/job.go:41-55`); every dispatch waits for the commit, `sync` too (`queue/queue.go:360-378`) | PHP's `after_commit` defaults to false: the generated dispatch reproduces PHP's rule (`sync` in the caller's transaction), as the Rust target's `queueing.rs` does; the `jobs`/`failed_jobs` tables differ (`queue/migration.go:33-57`) | same |
| `Command` | `laravel.Command` (`command.go:334-370`); `Info`/`Warn`/`Error` write to stderr with markers (`console/console.go:211-227`) | PHP prints them as plain stdout lines: generated output helpers, PHP's tables and progress bars | same |
| `Policy` | `auth.Ability[U]` (`auth/policy.go:28-50`) | — | similar |
| `php_cache` | Laravel Go's cache stores JSON with a timestamp `expiration` (`cache/cache.go:587-594`, `cache/database.go:86-95`) | PHP's `database` store (its table, prefix, `serialize()`) generated, as in Rust | same |
| HTTP client | `httpclient.Get/Post/...` (`httpclient/application.go:22-107`), `Form`, `Query`, `Timeout`, `Retry` (`httpclient/client.go:138-425`); no pool (`docs/http-client.md:413-416`); `User-Agent: Laravel-Go/0.1.0` (`laravel.go:539`) | PHP's Guzzle `User-Agent` set per request; `Http::pool` as concurrent calls | similar |

**PHP's flash on the web routes.** PHP's StartSession ages the flash on every web request
(`Store::save`, `Session/Store.php:181-185`), and so does the session touch: the request after a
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
the connector's signs nothing (`500`). Tests: `templates/php/php_test.go`
(`TestOnlyAHeldRequestOnAFlashReaderBehindTheConnectorPeeks`, `TestAFlashNeverRendersSilently`,
`TestAFlashReaderIsItsPHPRoute`), go/bridge's `TestSessionTouch` and
`TestFlashRerouteDirectiveMatchesTheVectors`.

## What Laravel Go doesn't have

Class (a) candidates, each with the evidence; the generated code builds the PHP behaviour itself
where it can (then it isn't a gap), and only what it can't is reported as `no_equivalent`.

| Missing | Evidence | Generated code |
|---|---|---|
| a per-request clock | `internal/scope/clock.go:9-38`, `laraveltest/clock.go:18-63` | own clock in the context; the framework's own uses (sessions, signed URLs, rate limits, model timestamps: `middleware/session.go:134,145`, `laravel.go:658`, `rate/rate.go:251`, `model/model.go:466`) stay on the system time |
| translations, locales | no translator anywhere; `config.App` has no locale (`config/config.go:106-134`) | generated translator |
| Blade | `web/view.go:20-38` | Blade → `text/template` |
| mixed path segments, regex routes, fall-through constraints | `routepattern.go:45-46`, `constraint.go:132-145` | dispatchers |
| merged request input | `web/bind.go:33`, `web/validate.go:19-22` | generated helper |
| named or multiple guards | `internal/authguard/authguard.go:17-18` | other guards through the bridge |
| soft deletes, global scopes | `db/schema_blueprint.go:421-424` (column only), `model/query.go:490-507` (local scopes only) | generated where clauses |
| observers, `saving`/`saved`/`retrieved`, dirty tracking | `model/hooks.go:24-55`, `model/events.go:10-57` | generated calls |
| `firstOrNew`, a null-returning `first()` | `model/write.go:606-672`, `model/query.go:574-588` | generated |
| composite keys, custom timestamp columns | `model/model.go:255-285`, `model/model.go:275` | (a) |
| `Http::pool` | `docs/http-client.md:413-416` | goroutines |
| configurable JSON flags | `web/response.go:77-85` | generated encoder |

## Where Laravel Go's defaults differ from PHP

The table compares the framework defaults with PHP and describes what the generated
application does when the difference affects a response or a database write.

| Laravel Go | PHP (Laravel 13) | Generated |
|---|---|---|
| `web.JSON` writes encoding/json/v2's text (`web/response.go:77-85`): no `\/`, raw non-ASCII, `1.0` as `1.0` | `json_encode` with JsonResponse's flags 0: `\/`, `\uXXXX` (lower-case, UTF-16), `1.0` as `1`, `1e25` as `1.0e+25` | `php.JSONEncode` / `php.JSONResponse` (`templates/php/json.go`) |
| `web.Redirect`: Location only, no body, no content type (`web/response.go:100-107`) | Symfony's RedirectResponse page, `text/html; charset=utf-8` | `php.RedirectResponse`; `redirect($path)` absolute via `url()->to` (`php.URL`) |
| error JSON `{"message"}` through json/v2 (`web/error.go:579-593`); router 404 "Not Found" (`routing/table.go:362`), 405 "Method Not Allowed" (`routing/table.go:377-390`) | "The route x could not be found.", "The GET method is not supported for route x. Supported methods: POST.", PHP's envelopes, `errors::` views, the app's `withExceptions` render callbacks first | `Errors.Render = php.Render` (`templates/php/errors.go:255`): the app's render callbacks first ([below](#the-apps-withexceptions-callbacks-error_ir)), then every error as PHP's handler answers it: JSON with `prepareJsonResponse`'s flags (`php.ErrorJSONResponse`: `JSON_PRETTY_PRINT \| JSON_UNESCAPED_SLASHES`), a validation error and an unauthenticated request without flags (`php.JSONResponse`); an `OPTIONS` answer of Laravel Go's own router gets PHP's (`Allow` in `Router::$verbs` order joined by `,`, `php.RouteClaim`), and a `405`'s `Allow` is PHP's on Laravel Go's own page too |
| no `Cache-Control` unless the handler sets one | Symfony's `ResponseHeaderBag` gives every response one: `no-cache, private`, `private, must-revalidate` with `Last-Modified` or `Expires`, the app's directives sorted plus `, private`; `Response::prepare`'s HTTP/1.0 `Pragma`/`Expires` and old-IE attachment rule | `php.PrepareCacheHeaders` once per response in `php.RouteClaim`: every routed response (rendered errors too) and the router's own 404/405/OPTIONS answers; `php.Render` records how PHP renders an error (`renderedAs`): an error page takes its computed `Cache-Control` as its own first (`php.PageCacheControl`, `toIlluminateResponse`), and a router miss PHP doesn't prepare (JSON, a render callback's response) goes without HTTP/1.0's `Pragma`/`Expires` ([generate.md](generate.md#cache-headers)) |
| `ExpectsJSON` is true on every API route (`web/request.go:427-429`) | `expectsJson()` only from the request's headers | `php.ExpectsJSON` (Symfony's AcceptHeader order) |
| html/template views, `&#34;` `&#39;` (`internal/viewset/viewset.go:1-3`) | Blade `e()`: `&quot;` `&#039;` | text/template + `php.E` (htmlspecialchars, ENT_QUOTES) |
| no merged input (`web/bind.go:33`, `web/validate.go:19-22`); TrimStrings with `strings.TrimSpace` (`middleware/input.go:10-65`) | `$request->input()`: body then query; TrimStrings (Unicode whitespace, U+FEFF, U+200B, U+200E) and ConvertEmptyStringsToNull | `php.Input` (`templates/php/input.go`); Laravel Go's TrimStrings and ConvertEmptyStrings removed from the global stack |
| In v0.5.0, `middleware.ValidateCSRFToken` reports a token mismatch as HTTP 403 | Laravel uses 419. Laravel 13 can also accept a same-origin request based on `Sec-Fetch-Site`. Laravel 12 requires a token on protected writes. | The native check in `templates/php/errors.go` selects `_token` from PHP's merged input. A body field shadows the query value even when empty. A value PHP treats as false, including `"0"`, falls back to `X-CSRF-TOKEN`, then to the encrypted `X-XSRF-TOKEN`. A nonempty array or a mismatched token yields 419. Origin rejections and unrelated 403 responses keep their status. |
| The router parses the request body and applies byte, field, file and nesting limits (`web/body.go`) | PHP accepts some inputs the Go parser rejects, including duplicate JSON keys. | `parseCheck` in `templates/php/input.go` preserves 413 for recognized byte limits on bodies, form text, nested form keys, JSON keys and JSON containers. A confirmed server timeout while reading the body returns 408. Set `SERVER_BODY_TIMEOUT=0` to disable the timeout. Other parser failures, including field and file count limits, return 501. |
| Parsing a multipart body consumes it. | PHP exposes text fields in `$_POST`. PHP 8.3 and 8.4 handle some non-POST bodies differently. | The generated code buffers multipart POST data before parsing. Reading a file part returns 501. So do version-dependent inputs such as a multipart `PUT`, a `PATCH` body without `Content-Type`, or a mixed-case JSON type when the Laravel major is unknown. |
| typed binding rejects text before any rule (`web/validate.go:62-72`) | rules in order, PHP's English messages, "(and N more errors)" | `php.Validator` (`templates/php/validate.go`) |
| global `SecurityHeaders`, `TrustHosts` (`laravel.go:1000-1015`; TrustHosts answers 400 for a host other than APP_URL's, `middleware/hosts.go:26-40`) | neither in Laravel 13's skeleton | removed in `bootstrap.stacks` |
| one application clock, only tests can stop it (`internal/scope/clock.go:9-38`) | Carbon::setTestNow per replayed request | `php.WithNow` / `php.Now(ctx)`; the services read their own request's, an explicit `phprt.Rt` (`templates/phprt/config.go`); Laravel Go's own clock (sessions, signed URLs) stays real |
| `DATABASE_URL` only; `DB_CONNECTION` names an entry of `Connections` (`config/database.go:97-113`, `laravel.go:942-955`) | `DB_CONNECTION`, `DB_HOST`, `DB_DATABASE`, ... | `bootstrap.configure` builds the URL from PHP's names when DATABASE_URL is empty, clears `Default` |
| `DB_TIME_PRECISION` defaults to microseconds (`config/database.go:111`) | `Y-m-d H:i:s` | `TimePrecision = time.Second` |
| SQLite driver turns WAL on (`db/sqlite/sqlite.go:67`) | The differential test restores the database file from a snapshot between requests. | `Init: PRAGMA journal_mode = DELETE`, one connection |
| X-Forwarded-* of an untrusted peer deleted before middleware (`web/proxy.go:59-81`) | the replay guard refuses a request with a forwarding header | a replay copy trusts loopback proxies, the shim refuses |
| `auth.Check` panics on a route without a guard (`auth/auth.go:146-153`) | `auth` on an API route answers 401 | `php.Authenticate` uses `auth.ID` |
| `Find` of a text key parses it to the key's type, unparseable is NotFound (`model/query.go:578-588`) | binding queries the text; "No query results for model [App\Models\Note] abc"; `find()` of route text on an integer key is PostgreSQL's `22P02` error | `php.Bind` with PHP's message; `php.TextIntKey` (`templates/php/models.go:148`) |
| `First` returns `*db.NotFoundError` (`model/query.go:574-588`) | `first()` returns null | `php.First` |
| no app time zone (`docs/time.md:52`) | `config('app.timezone')` | `php.Zone`, set in `configure` |
| `Options()` runs before `.env` is read (`command.go:43`, `laravel.go:891-921`) | `config/*.php` read `env()` at boot | env-dependent settings are read in `Configure` |
| configuration is a fixed, typed struct read from the environment (`config/config.go:36`, `FromEnv` `config/config.go:279`) | `config('section.key')` of the app's own `config/*.php` | `phprt/config_app.go` from Cognate's `php_config` (the app's values, `env()` kept as `phprt.Env`), read by `phprt.Config` (`templates/phprt/config.go:54`); a replay's X-Cognate-Replay-Config overrides per request |
| request attributes: none; a `web.Request` carries a context (`web/request.go:164-168`) | `$request->attributes->set/get/has` | `php.SetAttribute` returns the request with them in its context; the middleware passes it to `next` |
| connections are configured once (`config/database.go:26-27`) | stancl/tenancy switches the default connection to the tenant's schema at run time | `bridgeapp.InTenant` (`templates/bridgeapp/tenancy.go:49`): a pool per schema of the default connection with `Init: SET search_path TO "<schema>", public`, bound with `(*db.DB).Context`; the rest of the request is the request it returns (an app function returns it to its caller); `$tenant->run()` is `bridgeapp.RunIn` (`:97`), `tenancy()->central()` and the central connection `php.OnCentral` (`templates/php/models.go:36`) |
| `r.BearerToken()` takes the text after a leading `Bearer` scheme, any case (`web/request.go:387-397`) | Laravel 13: the text after the last `Bearer ` anywhere in the header, any case (`strripos`), up to a comma | `php.BearerToken` |
| a transaction rolls back on an error and on a panic, then re-panics (`db/tx.go:90-101`) | `DB::transaction()` rolls back on any throwable and rethrows it | a PHP throwable inside the callback is the callback's error at the boundary ([below](#the-services-and-the-islands-in-go)) |
| On PostgreSQL, a statement failure can abort a transaction even when the closure catches the error and returns. The driver reports the rollback at commit. | `DB::transaction()` returns the closure's value and runs after-commit callbacks. Nothing is stored. | The generated app returns 500, stores nothing and skips the callbacks. See [which catches the report flags](generate.md#postgresql-errors-caught-inside-a-transaction). Catching the error outside a nested transaction (a savepoint) or outside the whole transaction gives PHP's result. |
| PostgreSQL reports a unique constraint violation or a value that exceeds the column length. | A `catch (QueryException $e)` handles the error. | That catch returns 501 and rolls back the transaction. The generator supports `catch (UniqueConstraintViolationException $e)` for a unique constraint violation and `catch (Throwable $e)` for either error. |

## The services and the islands in Go

`services/<module>.go` (package `services`) prints Cognate's typed services tree
(`cognate_gen::php_ir`) over `app/phprt`, PHP's value semantics under the names of Cognate's
`php_rt` (`RtFn::name`). A handler calls a service's method, and runs an island (php_ir inside a
handler), inside `phprt.CatchIn(r, ..)`. Paths: `templates/..` is
`crates/cognate-go-gen/templates/laravel-go/..`, `golden/<app>/..` is
`crates/cognate-go-gen/tests/golden/<app>/..`.

| php_ir | Go |
|---|---|
| a class | a struct; an object is `*Class` everywhere (fields, locals, parameters); `Owned`/`Cloned` uses `CognateGoClone()` where the [object handle checks](generate.md#object-handles-in-services-and-handlers) allow a copy |
| an interface | a Go interface whose methods are `I_<name>`; each implementing class gets `I_<name>` calling its own method with the interface's parameter names (`golden/services-app/services/services_tally.go`, `I_step`) |
| an enum | `type E int` with its cases `E_Case`, `CaseName()`, `Value()`, `E_TryFrom`/`E_From`, `E_Cases()` |
| a property | `F_<name>` (exported: an island in `package handlers` reads it; never a method's name) |
| `new C(..)`, `C::m()`, `C::K` | `NewC(..)`, `C_M(..)`, `C_K` (a computed array constant `C_ConstK()`) |
| the providers' singleton | `C_CognateBooted()` |
| `?T` | a pointer (`*int64`, ...); an object or an interface is nil for null |
| an island's result of `?C` (php_ir `Opt(Obj)`, body `Ty::Opt(Ty::Obj)`) | the services' value as it is: `*services.C` (an interface: `services.I`), nil for null, through `phprt.CatchIn`; the body holds it with the same Go type as a `C`, so narrowing it (`if ($x === null) abort(..)`, `abort_if`, `match`, `??`) is a plain copy of the pointer, never a dereference, and it is passed to app functions as it is |
| an object or a nullable one as a condition | `x != nil` (PHP's objects are true; `php.Truthy` would call a nil pointer in an interface true); an object never goes into a JSON value (`json_encode` reads public properties, the encoder reads Go fields: fails closed) |
| PHP's untyped value | `phprt.Value` (`any`): nil, bool, int64, float64, string, `*phprt.Array`, an object |
| an array | `*phprt.Array`: ordered keys (int64 or string, normalized as PHP does), PHP's next integer key kept across `unset()`; never changed once built, a write (`SetPath`, `Unset`, `Append`) builds a new one |
| `?:`, `match`, `??`, `?->`, `$i++` in an expression, `throw` as an expression | a function literal called in place (IIFE), so PHP's order and laziness hold |
| `$a ?: $b` whose left side isn't a plain read (`Elvis`/`Bound`, the elvis-once fix) | an IIFE that holds the left side once in a variable (`var cognate_goE2 int64 = this.Pass()`), tests it, returns it or `$b` (`golden/services-app/services/services_tally.go`, `PassOr`, `Label`) |
| falling off a method's end (`Block.fall_off`, the method-fall-off fix) | `FallOff::Nothing`: nothing (a constructor returns `this`); `FallOff::Null`: `return nil`; `FallOff::TypeError(msg)`: `panic(phprt.Thrown("TypeError", msg))` with PHP's message, for every declared return type, `?int` and `mixed` included (`services_tally.go`, `UpTo`, `MaybeUpTo`, `Loose`) |
| an element write that reads the array it writes (`Expr::touches`) | nothing special: the value is computed before `phprt.SetPath` builds the new array |

### Throwables are panics at one boundary (harder in Go)

Rust's `?` composes inside expressions, so Cognate's printer writes each php_ir node as one Rust
expression and a throwing call is `f(..)?` wherever it stands. Go has no `?` and no expression
blocks. The Laravel Go target therefore makes a PHP throwable a panic carrying
`*php.Exception`:

- raised only where PHP can throw: a runtime function whose `RtFn::throws()` is true, an app
  method or constructor, `throw`, a return type check (`FallOff::TypeError`);
- recovered in one place only, `phprt.Catch` (`templates/phprt/value.go:105-117`; `Run`,
  `CatchIn`, `RunIn` call it), where the generated code enters the services: around a handler's
  service call or island. It returns the throwable as the handler's error; any other panic is
  re-raised untouched (`TestCatchLetsAnyOtherPanicGoOn`). No shared runtime helper recovers,
  and the services start no goroutine, so a panic never crosses one;
- inside a `DB::transaction()` callback the throwable becomes the callback's error at the
  boundary and `db.TransactionValue` rolls back (`db/tx.go:90-101`; a panic reaching it is also
  rolled back and re-raised, `db/tx.go:91-96`). Test: `templates/phprt/phprt_test.go`
  `TestAThrowingServiceInATransactionLeavesTheDatabaseUnchanged`.

Every translated service function, method, constructor, static function, interface method and
container singleton takes the request it runs for first (`rt *phprt.Rt`: its replay's config keys
and clock) and passes it on; closures capture it. `CatchIn` and `RunIn` make one `Rt` per call and
hold no lock, so requests run the services side by side, each reading its own `config()` and
`Carbon::now()`; a nil `Rt` is no request (no replayed keys, the real clock). Test:
`templates/phprt/phprt_test.go` `TestRequestsRunTheServicesSideBySide` (two requests inside the
services at once, each reading its own clock and config; it passes under the race detector too).

Measured cost (`go test ./phprt/ -bench .`, 6 CPUs): `phprt.Catch` without a
throw 9.3 ns/op, 0 allocations (the deferred recover); `phprt.Catch` of a throw 491 ns/op, 1
allocation (128 B); an error returned instead 17.3 ns/op. A throw costs about 0.5 µs more than
an error return; a call that doesn't throw costs about 9 ns more than a plain call. Under N
concurrent requests through `CatchIn` into a service that reads its clock and makes one
`SELECT 1` round trip to PostgreSQL, requests per second at N = 1, 4 and 16 were 20k-22k, 54k-74k
and 144k-163k; with the earlier mutex they stayed at 19k-24k whatever N.

A construct the generator doesn't translate raises `Cognate\NotTranslated`. Its class chain is
only itself, so no `catch (Exception)` or `catch (Throwable)` of the app's takes it, and it
answers 501 wherever it ends a request, without the app's render callbacks
(`templates/php/errors.go`, `NotTranslatedClass`). A gap therefore never turns into a 500 or
into an app-handled error. So does a value the runtime can't treat as PHP does:
[Run-time guards](#run-time-guards).

Why not explicit errors (A-normal-form lifting): every throwing call nested in an expression
would have to move into a statement of its own before the expression, with a check after it,
and the lazy forms (`?:`, `??`, `match` arms, `&&`/`||`, `?->`, `array_map` callbacks) would each
need their own lifted shape to keep PHP's order. That is a second, riskier printer (the handler
printer does it for `body::E`, its most delicate part), for a gain only on the throwing path. It
stays a possible later item if the throw cost shows up on a pilot path.

### try/catch in handlers and app functions (`AppS::Try`)

`try { .. } catch (A | B $e) { .. }` prints the block as a closure returning its error;
the variables the block declares for the code after it are declared before it. An error is
seen as PHP's `catch` sees it (`php.Caught`, `templates/php/errors.go:174`: before Laravel's
prepareException, so a model that wasn't found is still Eloquent's). The catches are tried in
order, each by `InstanceOf` over the exception's class chain (`templates/php/errors.go:85`); the
first that matches runs; an error no catch takes, and a catch that ends without leaving, are
thrown on. `finally` isn't in Cognate's IR (Cognate doesn't translate it), so it can't appear.
The error goes by the IR's name for it, so `throw $e` of the caught exception returns it as it
came and Laravel's rendering sees what PHP's does.

A catch may name the framework classes Cognate's table lists (see `docs/generate.md`,
"`try`/`catch`"): `php.Caught` gives each its chain (`ModelNotFoundClasses`, `HTTPExceptionClasses`
and `NotFoundHTTPExceptionClasses`, `QueryException`, `ValidationExceptionClasses`,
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
Cognate's services rules translate no `try` (a services method with one stays a gap), so
`AppS::Try` in the body rules is the only `try` the Go target sees.

### Arrays as values

Copy-on-write is what PHP does, and an array that is never changed in place gives it to every
copy for free (`Owned` of an array costs nothing). A loop that appends builds a new array each
time (quadratic in its length); where that shows on a pilot path it is a measured cost for the
report, not optimized ahead of time.

### The app's withExceptions callbacks (error_ir)

`php/error_callbacks.go` prints Cognate's `error_ir` (R2c): `renderCallbacks` asks the app's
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
`bridge.New(bridge.ConfigFrom(env), APP_KEY)` in `Configure`, `Client.ForwardRoutes` on the
bare router, and `bridge.WithReplay` carrying a checked replay to PHP on a forwarded path
(`php.Replay.Forward`). go.mod requires `github.com/brf-tech/cognate-laravel/go` with a `replace` from
`--cognate-go-path`. `.env.example` carries COGNATE_BRIDGE_URL and COGNATE_BRIDGE_FORWARD (Livewire's
endpoint prefix as `{livewire}`). An act-as on a guard only PHP logs users in to is passed on
(`php.BridgedActAs`). Install the PHP configuration from this application's output directory.
See [PHP adapter setup for Go](bridge.md#installing-php-adapters-for-a-generated-go-application) for
commands and handlers that remain partial.

Tenants (`tenant_context`): `tenancy()->initialize($tenant)` (in a translated middleware, a
handler or an app function) is `bridgeapp.InTenant(r, key)`: `Client.ResolveContext(r, "tenant",
"id", key)`, the tenant's `data.connection` (must be the default connection's name) and
`data.schema` (a lowercase identifier, as Cognate's `PhpContext::schema` checks), then the rest of
the request on that schema's pool and in the tenant's bridge context (`bridge.InContext`): the
request `InTenant` returns. PHP keeps the tenant for the rest of the request (stancl's
`Tenancy` is one per request), so the caller of an app function that started one goes on in
it: such a function, and every function that calls one, returns the request first
(`App<Name>(r, ..) (*web.Request, T, error)`) and its caller goes on with it (`r = <returned>`).
Which functions do is Cognate's `AppFn.tenant`, and each call of one carries
`AppE::Call.tenant`; the Go target checks that the call's mark, the function's mark and the body
it rendered agree, and fails closed where they don't. Cognate's rules allow `initialize()` only in
a function that returns a response, and the rest of that function's body always ends with one. A
middleware that reads the tenant after `$next` (`NextInto { kept }`) uses
`KeepTenant`/`ResumeTenant`; `InTenant` records the tenant there wherever it runs, `$tenant->run()`
doesn't (stancl's `TenantRun::run` gives the tenant back when it ends).
`tenancy()->initialized` and `tenant()?->getTenantKey()` read it back; `$tenant->run(fn)` and
`tenancy()->central(fn)` run the callback there and come back. `initialize()` in a tenant's
`run()` callback runs the rest of the callback in that tenant, which ends with it (`RunIn` gives
the callback a keep place of its own, as Cognate's `run_in` keeps it in its own scope). Inside any
other callback (`DB::transaction()`, `tenancy()->central()`, a collection's) or a `try` block it
fails closed. A call of a function that may start a tenant is rendered only as the whole value
of a statement of a handler's or a function's own block, outside a middleware and before the
body's own `initialize()`; the calls in a statement are counted with Cognate's typed walk
(`cognate_gen::body::walk::tenant_calls`) at any depth, and anywhere else (a nested block, a loop,
a closure, a `try`, a larger expression) it fails closed with "a call of a method that starts a
tenant, where the code after it can't go on in the tenant". These are the app-fn-tenant fix's rules, so both
targets fail closed in the same places; the Rust target carries the tenant with `keep_tenant`
around the call and the caller's rest in `resume_tenant`, the Go target with the returned
request: two ways to PHP's order.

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

SQLite can store integers, real numbers and text in the same `NUMERIC` column. PHP
preserves the stored type for an uncast attribute and formats a `decimal:2` value
as a string. Converting a large real number to text in the driver can change its digits.

When a model's JSON would expose either kind of attribute, both targets report
`JSON of a model with a SQLite numeric column` and the affected code returns 501.
This includes collections and eager-loaded relations. The check ignores attributes that
stay hidden. A response with only the model's ID, `count()` or `exists()` also avoids it.

### Run-time guards

The rule is the Rust target's ([generate.md](generate.md#run-time-guards)): where a value decides at
run time that the generated code can't do what PHP does, the request stops with a 501 no `catch` of
the app takes and no render callback sees. One constructor makes the error,
`php.NotTranslatedHere(reason)` (a service panics with it: `phprt.Untranslated`, `phprt.stop`);
`php.Render` answers it with `Not Implemented`, and Laravel Go's log names the reason. The Go
guards:

- `round()` of a float that PHP 8.3 and PHP 8.4 round differently, when the app's PHP range admits
  both; the report names the calls on their units and on the routes that reach them
  (`details.run_time_guards`; a method this target writes as a stub has none), and `~8.3.0` or
  `^8.4` in composer.json removes the guard ([generate.md](generate.md#run-time-guards)).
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
  to an integer column; a comparison in a view of a value other than a number or text;
- text written to a date column that only `strtotime()` reads, or that names a wall time the app's
  zone skips; text written to a time column without a date cast in another form than
  `Y-m-d H:i:s`;
- a date outside the years 1..9999, one a query reads included (`php.ReadDB`);
- the `encrypted` cast without an app key Laravel Go can use, or of a value it can't decrypt or
  that isn't text; the `hashed` cast of a value over bcrypt's 72 bytes or with a cost Laravel Go
  refuses;
- a request's input in a shape that isn't read here, and a body Laravel Go's parser refuses; a path
  with an encoded slash (`%2F`); a route check the router can't make on the request;
- `getMessage()` of an error the generated code doesn't raise as PHP's, and a `catch` that can't
  tell whether PHP would take one;
- a view a computed name picks that didn't convert; an app function past its guard prefix.

A handler or middleware that stops at its first gap answers `php.NotTranslated()` (below), the same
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
its own gaps, even when both were dropped in the same round. Cognate's own gaps (a body it doesn't
translate) are listed per statement either way.

The constructs the target doesn't render yet:

- app-level rules (`body_app`) beyond those rendered: `save()` and field writes on a model an
  app function is passed (`FnParam.by_ref`, `AppE::RefMut`), upserts, Carbon arithmetic
  (`Clock`), records and value objects, `Cache::remember()`, an exception value built from a
  caught one (`AppE::Exc`, `body_try::ExcE`), some `AppE::Php` operations (the rendered ones are
  in `templates/php/values.go` and `templates/php/coll.go`); workers, console, the HTTP client,
  jobs, commands, policies, controller helpers, `encrypted` casts of other types than text
  (`encrypted:array`, ...), keys a model generates (HasUuids);
- route dispatchers, served disks (`storage`), `throttle`, `verified`, `signed`; session writes
  (`SessionWrite`), adapter calls (`PackageCall`); a translated middleware whose body has one of
  the above fails closed, and so does Cognate's stub for a middleware it didn't translate;
- morph and many-to-many relations, ordered relations; views that call model methods or
  `@vite`, computed view names; uploaded files in inputs, the `filled` rule;
- in the services: `app($class)` with a computed name; a runtime function the printer has no Go
  for (the report names it).

A services method the target can't print is written as a stub: it answers 501 when it runs. The
code that calls it is written all the same and runs up to that call, so the report names the stub
where it can be reached, at any depth: the app function, handler or middleware gets the gap
`a call that reaches a services method the target doesn't render`, and so does each of its routes,
which is then not counted complete. On the Rust target, which prints every method the analysis
translates, the same route is complete.

## Compatibility kit, Go side

Same method as Cognate's kit (Cognate `docs/compat.md`): each framework produces values with its
own code, the other consumes them, and every result is pinned by a test, compatible or not. The
PHP side is Cognate's, used as it is from this repository (`COGNATE_FIXTURES_DIR` can name another checkout):
its harness `compat/php/cognate-compat.php`, its PHP fixtures `compat/fixtures/php` (Laravel PHP
13.45.0 on PHP 8.4.22) and its test-only keys `compat/keys.json`.

- **Laravel PHP produces, Laravel Go consumes.** The tests of `go/compat` open Cognate's PHP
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
  writes the fixtures in the layout of Cognate's `compat/fixtures/rust`, with
  `producer = {side: go, framework: laravel-go, version: 0.5.0, runtime: go1.27.4}`. It runs
  through the same app: `EncryptCookies` on the response cookies, `StartSession` with the `file`
  driver (plain, and with `SESSION_ENCRYPT`), and a real `auth.Login`, which regenerates the ID
  and stores the user's ID and password fingerprint. The tests compare the linked module
  with `laravel.Version` and the version in `go/go.mod`.
  `compat/php/verify-go.php` includes Cognate's harness
  (Cognate PR #23, E2) and checks the fixtures with Laravel PHP. The harness keeps all the
  wiring; this file only states Laravel Go's expectations.

### Results

With freshly generated fixtures, Laravel Go v0.4.0 passed 70 checks against each of
Laravel PHP 12.77.0 on PHP 8.3 and 13.48.0 on PHP 8.4. In the reverse direction, each PHP
version passed 53 checks on the Go fixtures. These include checks for known differences.

| Area | PHP → Go | Go → PHP | Notes |
|---|---|---|---|
| `Crypt::encryptString` ↔ `EncryptString` | **yes** | **yes** | All four ciphers, ASCII, UTF-8, empty, JSON-like and 1 KiB plaintexts, through `crypt.New` and the application's `crypt.DecryptString`. Same `base64(json{iv,value,mac,tag})` envelope (`crypt/crypt.go:336-363`). |
| `APP_PREVIOUS_KEYS` rotation | **yes** | **yes** | Previous keys are tried in order (`crypt/crypt.go:157-177, 408-447`). Without them, a payload of the previous key fails with `ErrInvalidMAC` (CBC) or `ErrDecrypt` (GCM). |
| `Crypt::encrypt` ↔ `Encrypt` | no | no | PHP encrypts `serialize()` output, Laravel Go encrypts JSON (`crypt/crypt.go:235-262`). `Decrypt[T]` of a PHP payload gives `ErrDecrypt`, and `DecryptString` returns the `serialize()` text, such as `s:5:"hello";`. PHP `decrypt()` of a Go payload returns `false` with an `unserialize()` warning. Workaround, works both ways: `encryptString(json_encode())` opens with `Decrypt[T]`, and `json_decode(decryptString())` reads Go's `Encrypt`. |
| Encrypted cookies | **yes** | **yes** | Through both frameworks' `EncryptCookies`, including cookies of the previous key, sent exactly as the `Set-Cookie` header carried them. The prefix is `hex(HMAC-SHA1(name."v2", key))."|"` on both sides (`cookie/cookie.go:67-99`). A value moved to another cookie name is rejected on both sides. Laravel Go drops a cookie of a key the app doesn't have (`middleware/cookies.go:34-47`). |
| bcrypt hashes | **yes** | **yes** | `$2y$`, cost 10 and 12, ASCII and UTF-8. `hash.NeedsRehash` and `Hash::needsRehash` agree at cost 12. `hash.Make` writes `$2y$` (`hash/hash.go:165-167`). |
| `$2a$` hashes from `golang.org/x/crypto/bcrypt` | n/a | no | Go code outside `hash.Make` writes `$2a$`. `password_verify()` accepts it, but `Hash::check()` with `hashing.bcrypt.verify` on throws "This password does not use the Bcrypt algorithm." |
| Passwords longer than 72 bytes | **yes** | n/a | PHP's hash of a 100-byte password checks in Go, and so do its first 72 bytes alone. `hash.Make` refuses such a password with `ErrTooLong`, a 422 (`hash/hash.go:151-154`), where PHP hashes it. |
| Argon2i / Argon2id hashes | no | n/a | `hash.Check` is bcrypt-only, so it returns `false` (`hash/hash.go:184-205`). `NeedsRehash` returns `true`. |
| Session cookie → session ID | **yes** | **yes** | Both sides decode the same 40-character ID. With a live entry, Laravel Go keeps the ID. With a missing or expired entry, Laravel Go rotates it while PHP can keep it (`middleware/session.go:194-226`). |
| Session data, PHP `serialization = 'php'` (the default) | no | no | Known incompatibility, and destructive. Laravel Go gives the handler an empty session under PHP's ID with a fresh CSRF token. At the end of the request it saves its own payload over the PHP file (`session/session.go:74-91`, `middleware/session.go:194-222`), and PHP's data and login are gone. PHP's `php` serialization reads a Go payload as an empty session. |
| Session data, PHP `serialization = 'json'` | no | no | Known incompatibility, destructive the same way. Laravel Go nests the data under `data`, next to its own `token`, `flash_new`, `flash_old` and `previous_url` (`session/session.go:57-67`). It reads a PHP JSON payload as an empty session. PHP's `json` `Store::start()` sees Go's five keys plus a fresh `_token`: no `theme`, no `_flash`, no `_previous.url`, and `data.theme` is there. (With Laravel Rust, `json` matched.) |
| Logged-in user | no | no | Laravel Go keeps `data._auth.web.id` (the ID as a string, `"42"`) and `_auth.web.fingerprint` (`session/session.go:56`, `auth/guard.go:407-411, 467-495`). PHP keeps `login_web_<sha1>`. Each side sees a guest. Go's fingerprint is HMAC-SHA256 of the password hash under the raw key bytes. PHP's `password_hash_web` is keyed by the `APP_KEY` string. |
| `SESSION_ENCRYPT` / `EncryptedStore` | no | no | Laravel Go encrypts its JSON payload with `EncryptString` (`middleware/session.go:209-212`): PHP's `decryptString()` opens it, but `EncryptedStore` calls `decrypt()` with `unserialize()`, and the `unserialize()` fails. The other way, Laravel Go's `DecryptString` opens PHP's payload but gets `s:N:"{...}";`, PHP's `serialize()` of the JSON. Both sides start empty. |
| `database` session driver (from source, not tested) | no | no | Laravel Go stores the raw payload and a timestamp `last_activity` (`session/migration.go:31`, `session/database.go:51`). PHP stores `base64_encode($payload)` and an integer `last_activity`. |

"n/a": nothing to test in that direction.

Decision carried over from Cognate (Burak, 2026-12-02): no shared session store. The Go app reads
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

- The PHP side is this repository's; another checkout named by `COGNATE_FIXTURES_DIR` needs the includable harness (PR #23).
- Install the dependencies in `compat/php/composer.json` with the same PHP executable that runs
  `verify-go.php`. Use the resulting `vendor` directory for `<vendor>`.
- The PHP → Go tests skip only when no checkout is found (neither this repository nor `COGNATE_FIXTURES_DIR`); the kit's runner fails on any skip.
- The committed `compat/fixtures/go` fixtures came from Laravel Go v0.2.0 on go1.27.4.
  The v0.4.0 compatibility checks use freshly generated fixtures.

### Measured runs

All nine steps in the original compatibility run exited with status 0. After `go mod tidy`,
`go.sum` had 115 lines. `go mod verify` verified every module, and the `h1` checksum for
`go.laravel.com` matched the pin.

The original and revised PHP harnesses each passed all 51 checks with identical TAP output.
Both produced the same 54-line structure for `generate`. Including the original harness in
another script ended the process with status 2. The revised harness returned control to the
caller with 10 helpers available.

The first Go test run covered 7 top-level tests. Both the initial and final runs recorded
61 passes, 0 failures and 0 skips. On both runs, `gofmt -l` listed no files and `go vet` passed.
The generator wrote 25 strings, 2 values, 4 cookies, 4 hashes and 2 sessions to
`compat/fixtures/go`.

The PHP checks used Illuminate 12.75.0 and 13.45.0 on PHP 8.4.28. The offline installation of
13.45.0 failed, so the kit retried online and succeeded. Both Laravel versions produced
identical TAP output for 53 checks each, with 0 failures. Of those checks, 42 confirmed
compatibility and 11 confirmed known incompatibilities.

## The bridge's Go client

`go/bridge` (module `github.com/brf-tech/cognate-laravel/go`) is a client of `cognate.bridge/1`, written from
Cognate's `docs/bridge.md` ("Protocol `cognate.bridge/1`") and configured by the same
`COGNATE_BRIDGE_*` variables as the Rust client (`bridge.ConfigFrom(config.ReadEnv("."))`). The PHP
side is Cognate's Composer package as it is.

| Piece | Go API | Notes |
|---|---|---|
| Signing | `DeriveKey`, `DeriveKeyFor`, `PeerKey`, `PeerContext`, `SigningKey.Sign/Verify`, `RequestPayload`, `ResponsePayload`, `ForwardPayload`, `ForwardResponsePayload`, `DownloadPayload`, `CallbackPayload`, `CallbackResponsePayload`, `EncodeHeader`, `NewNonce` | constant-time compare (`hmac.Equal`); the key never prints (`String`/`GoString` redact it); checked against Cognate's shared vectors file (E3) |
| Transport | `New(Config, appKey)`, TCP (`http://host:port[/base]`) and Unix sockets (`unix:///path.sock`, `COGNATE_BRIDGE_HOST`), keep-alive pool (`COGNATE_BRIDGE_POOL`, idle timeout), per-attempt timeout, `MaxConcurrency` slots with `QueueTimeout`, retries of idempotent calls only (100 ms doubling to 1 s, a new nonce each time), `MaxResponse` | no proxy from the environment, no transparent gzip, no redirects followed, HTTP/1.1 only |
| Errors | `*PhpError{Status, Code, Message, Exception, ExceptionChain, TraceID, Details}`, `*TransportError`, `*TimeoutError{After, Queued}`, `*InvalidResponseError`, `*ConfigError`, `*RefusedError{Status}`, `*LoopError`; `IsTransient`, `Code`, `Status` | each renders through `web.Fail` (`StatusCode()`, Laravel Go `web/error.go:283-305`) as 502, except a PHP method that threw (`application_error`), which is 500 as if it had thrown in the Go app ([bridge-peers.md](bridge-peers.md#decided), decision 3); `RefusedError` with its own status, `LoopError` 508 |
| Calls | `Call`, `CallAs[T]` (a generic method, Go 1.27), `Replayed` (with `Idempotent-Replayed`), `CallOptions{Idempotent, IdempotencyKey, Schema, Timeout, Context, ActingAs}`, `Model(alias, id)`, `As(user)`, `AsID(guard, id)` | an adapter call (`adapter_call`) is a call of the adapter's service |
| PHP side | `Health`, `Schema`, `Check(Expect)` (protocol, digest, timeout under `max_execution_time`, distinct session cookies) | |
| User | `AuthUser(ctx, cookies, *UserOptions{Guard, Replay})`, `PhpUser{Type, ID, RawID, Attributes, Via}` with `Attribute[T]` and `IntID`, `UserMiddleware{Client, Guard, Required}`, `UserOf(ctx)`, `PhpCookies`, `ParseCookies` | the middleware makes the PHP user the request's user with `auth.WithUser` (`auth/auth.go:162-179`); a guest is a nil user; a bridge failure is 502, never a guest |
| Session | `SessionWrite(ctx, cookies, Put/Forget/Regenerate/Migrate...)`, `SessionCookie.Cookie()` | never retried; the answered cookie must be the PHP session cookie with a 40-character ID; in the web group, Laravel Go's `EncryptCookies` encrypts it for the browser like PHP's |
| Contexts | `ResolveContext`, `InContext(ctx, ...)`, `ContextsOf` | calls and forwards made with the context name it in the signed body/envelope, unless they name the same context |
| Forward | `Client.Forward(ctx, *http.Request, ClientInfo)`, `Forwarder` (route middleware), `Client.ForwardRoutes(router, middleware...)`, `ForwardPatterns`, `WithReplay` | see below |
| Package host | `NewHost(HostConfig, appKey, *Adapters)` (an `http.Handler` for a listener of its own), `Adapters{Schema, Services}`, `Call` with `Arg[T]`/`ArgOr[T]`/`Done`, `UserFrom`/`TenantFrom`/`ChainFrom`, `Download`, `ValidationError`, `HTTPError`, `ErrForbidden`/`ErrModelNotFound`/`ErrUnauthenticated`, `PublicError`, `DeclaredError`, `SharedStore`, `SchemaDigest` | Go packages served to the PHP and Rust apps ([bridge-peers.md](bridge-peers.md#the-go-package-host)); a call made inside a host call carries its scope on, and a call to PHP while PHP waits on it is refused (`LoopError`) |

<a id="forwarded-routes-in-laravel-go-v020"></a>

### Forwarded routes in Laravel Go

`ForwardRoutes` registers each forwarded prefix as standard routes for every method
(`routing.Router.Handle`, `routing/router.go:152-163`): the prefix and `{prefix}/{path...}`
(`routing/router.go:16-18`), a `$` prefix only its exact path, `/` as `/{path...}`. Register them
on the bare router (`laravel.Routes.Bare`, `laravel.go:367-370`). Why each choice:

- A standard route's body isn't parsed (`web/body.go:26-29`, `web/request.go:120-124`); any other
  route reads JSON and form bodies and consumes multipart ones before the handler
  (`routing/table.go:242-251`), so nothing would be left to stream to PHP.
- `web.Proxy` drops every upstream `Set-Cookie` (`web/passthrough.go:22-46`), so the answer is
  written with `web.Stream` (`web/stream.go:36-50`) with PHP's headers as they came, every
  `Set-Cookie` included; without a PHP `Content-Type` the header is kept absent (no sniffing).
- With Laravel Go v0.5.0 the bridge uses `r.AfterResponse` to close the upstream body even when the
  stream callback never runs, as on `HEAD`. Both paths share one close operation.
- The client's address behind trusted proxies, the scheme and the host exist only on
  `*web.Request` (`r.IP()`, `r.IsSecure()`, `web/request.go:285-293`), not on the `*http.Request` a
  standard handler gets, so the forward runs in the route's middleware (`Forwarder`), which never
  calls the handler.
- The route has no body limit of Laravel Go's (default 2 MiB for bodies, 16 MiB for multipart,
  `web/kernel.go:293-302`, removed with `web.NoLimit`, `web/request.go:136`, `routing/limits.go:20-25`) and no route timeout
  (default 30 s, `routing/limits.go:13`): `COGNATE_BRIDGE_FORWARD_MAX_BODY` and the time to PHP's
  headers (`COGNATE_BRIDGE_TIMEOUT`) apply; the body streams without a limit, as in Rust.
- The target is `RequestURI`, the browser's bytes: Laravel Go's kernel trims trailing slashes from
  `URL.Path` before routing (`web/kernel.go:328-347`), and the target keeps them. The request line
  to PHP is written with `URL.Opaque`, so Go never re-encodes it.
- The global stack still runs before routing (`laravel.go:1000-1009`): `SpoofMethods` turns a
  `POST` with `_method`/`X-HTTP-Method-Override` into `PUT`/`PATCH`/`DELETE`
  (`middleware/spoofing.go:32-51`), and the forward is sent and signed with that method. Since
  PR #25, PHP's `ForwardedRequests` verifies with `getRealMethod()`, the method the
  request was sent with, so it verifies, and Laravel's override still routes it. `SecurityHeaders` adds `X-Frame-Options:
  SAMEORIGIN` and `X-Content-Type-Options: nosniff` to a forwarded answer that has none
  (`middleware/security.go`), and the kernel adds `X-Request-Id`: PHP's own answer doesn't carry
  them. Measured: the example's `/panel/whoami` reached the browser through the Go app with
  `X-Frame-Options: SAMEORIGIN`, `X-Content-Type-Options: nosniff` and an `X-Request-Id`.
- Outside the web group, Laravel Go's `EncryptCookies` (`middleware/cookies.go:28-61`) doesn't run,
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

### Results

| | Result |
|---|---|
| `go test ./bridge`: a stand-in PHP side over TCP and a Unix socket (signatures, PHP errors, unsigned and forged answers, timeouts, concurrency and the queue, retries, the response limit, the pool, cookie forwarding, session writes, contexts, forward streaming with a 20 MiB answer past a 1 MiB call limit, chunked bodies, every `Set-Cookie`, refusals) and a real `laravel.New` app with Laravel's default stacks | 43 passed, 0 failed, 0 skipped. `gofmt -l` listed no files and `go vet ./...` passed. |
| shared vectors, read from `php/tests/fixtures/bridge-vectors.json` (this repository's, or `COGNATE_FIXTURES_DIR`'s) | key derivation, request, response, forward envelope and signature, forward answer, download, callback, callback answer: all equal (3 tests of the 43) |
| e2e: Cognate's `examples/medialibrary/php` at 0f087e1 under `php artisan serve` on 127.0.0.1 (PHP 8.4.28, Laravel 13.45.0, 4 workers), the Go client in a `laravel.New` app | 16 passed, 0 failed, 0 skipped (10 tests, 6 subtests) |
| call p50 / p99 (`diagnostics.ping`) | 16.11 / 25.30 ms |
| forward p50 / p99 (`GET /panel/whoami` through the Go app) | 15.19 / 27.10 ms |
| direct p50 / p99 (the same GET straight to PHP) | 14.53 / 37.62 ms |
| a 32 MiB forwarded download | 136 ms |

Timings: 1,000 sequential requests each after 50 warm-up ones, on a 24-vCPU machine in a
6-CPU container, with the example's `APP_DEBUG=true`, file sessions and a single-file log; read the
p50 column. `php artisan serve` closes each connection, so the pool is never reused against it
(0 of 20 calls on a reused connection, pool on or off); against the stand-in, 10 calls used 1
connection with the pool and 10 without it.

The e2e scenarios (each passed): health, schema and the boot check, a schema digest mismatch
(409); the user logged in to PHP read in the web group (cookie decrypted by Laravel Go's
`EncryptCookies`) and outside it (cookie still encrypted, PHP decrypts it), a guest, a forged
cookie, a remember-me cookie alone (`via: remember`); `media.add` (the file leaves the inbox,
`media.list` shows it, a path out of the inbox is PHP's `PublicException` message); ping with
Unicode, a full `Sample` round trip through `diagnostics.echo`, `application_error` without PHP's
message, `not_exposed`, `http_error` 409, `invalid_arguments`; an `Idempotency-Key` answered with
`Idempotent-Replayed: true`; `account.renamePost` as the author (allowed), as another user (403
`forbidden`), as a guest (401 `unauthenticated`), as a missing user (`acting_as_not_found`),
`account.whoami` with and without `acting_as`; the generated adapter (`medialibrary.addMedia` with
an `inbox_file`, `mediaCount`, a name out of the inbox refused), the adapters written by `cargo
cognate bridge adapters` from 0f087e1 (`--check` clean, then written: identical); a timeout
(300 ms against a 1.5 s method); a tenant resolved by domain, calls in it and outside it, a
forward in the tenant the Go app resolved from the host (and an unknown host, 404); forwards:
`/panel/whoami` (the client's address, query, host; no `X-Cognate-*` either way), a path outside
the prefixes (404), a redirect with all three `Set-Cookie` (PHP-encrypted `example_seen` decrypted
by Laravel Go's `cookie.Decrypt`), `304`, `HEAD`, a redirect to the login page, the 32 MiB
download, a 3 MiB body past Laravel Go's 2 MiB limit (reaches PHP: 405), 9 MiB over
`COGNATE_BRIDGE_FORWARD_MAX_BODY` (413 from Go), dot segments (400 from Go); Livewire: the
component page, its script (and `304`), an update with the session's CSRF token (count 1) and a
forged one (419), a multipart upload with the token (plain and chunked: name, size, SHA-256,
field) and without it (419); session writes: an unlisted key (403 `session_key_not_allowed`), a
listed one, `migrate(destroy)` through the Go app's web group (PHP's new session cookie leaves
encrypted, PHP finds the user under it, the old ID is a guest), and a stale `password_hash_web`
that PHP's `AuthenticateSession` turns into a 401; refusals by the real server: unsigned call
(404 `not_found`), unsigned forward (404), another key (401 `signature_invalid`). Not run: a
non-loopback peer (test servers bind 127.0.0.1 only; Cognate's `BridgeSecurityTest` covers it) and
a Unix-socket PHP server (FrankenPHP isn't in the image; Unix sockets are covered by the stand-in).

### Findings

1. Laravel Go: `web.Proxy` strips `Set-Cookie` (`web/passthrough.go:42`): an upstream's cookies
   can't be passed on with it; a forwarder writes the answer itself (`web.Stream`).
2. Laravel Go: a standard handler (`Router.Handle`, `routing/router.go:152-163`) gets the
   `*http.Request` only, never its `*web.Request`, so the client's address behind trusted proxies
   and the scheme (`web/request.go:285-293`) aren't available to it: the forward runs in route
   middleware.
3. Laravel Go: `SpoofMethods` rewrites `r.Method` in place before routing
   (`middleware/spoofing.go:47`); the browser's own method is gone. Measured: a `POST` form with
   `_method=PUT` reached the stand-in as `PUT`, a `_method=PATCH` one reached PHP as `PATCH`
   (405 from PHP's router).
4. Laravel Go: `SecurityHeaders` and the kernel add `X-Frame-Options`, `X-Content-Type-Options`
   and `X-Request-Id` to a forwarded answer (`middleware/security.go`, `web/kernel.go`); PHP
   didn't send them. Kept: they are the Go app's front-door policy.
5. **Cognate (not Laravel Go), fixed in PR #25:** `ForwardedRequests` verified the forward
   signature with `$request->getMethod()` (`php/src/Bridge/Http/ForwardedRequests.php:70` before
   the fix), which applies `_method` and `X-HTTP-Method-Override` to a `POST`. A forwarded `POST`
   form with `_method=PATCH`, signed with its own method (`POST`, as the Rust client signs the
   request it forwards, `crates/cognate/src/forward.rs:235`), was refused with an unsigned 401
   in the end-to-end test "the same form forwarded as a POST". The middleware now verifies with
   `getRealMethod()`, and Laravel still routes the request as `PATCH`. Cognate's `ForwardTest`
   covers the override. The Go test now receives PHP's signed answer from the `PATCH` route.

## The translation slice and the differential test

- **Inputs:** exactly the ones Cognate v0.12 measured with: each pilot's newest php-facts (v08 for
  pilot 1, v07 for pilot 2), `audit.json` and `schema.json`, no `--decisions`, and the same
  recordings (kept unmodified). Cognate's own Rust target at `0bffa9c` gives v0.12's report counts
  on these inputs exactly (routes 103 complete, methods 321/362, expressions 7742/9529 for
  pilot 1), so both targets render the same IR. Each target's report then counts the code that
  target wrote ([The report](generate.md#the-report-cognategenerate2)), so the counts below
  differ by target. (A first Go round ran on an older facts file by mistake; it was discarded,
  and the scripts now print the command line they generate with.)
- **Generation:** `cargo cognate-go generate` renders the whole IR. A unit the Go target can't express
  yet answers 501 from its first gap (as Cognate's guard prefixes do), and the report says why:
  a Cognate-level gap (the same in both targets) or a `not_yet` gap of the Go target.
- **Judging:** `cargo cognate diff` from Cognate v0.12, the Go app as the candidate URL, the same
  configuration as v0.12's Rust candidate (`clock = "recorded"`, the PHP copy and its replay
  marker, PostgreSQL, `pgclean` between measurements, one pilot chain at a time). Categories
  reported apart, per recording, side by side with v0.12: success-path PASS, error-path PASS
  (never counted as complete), reject-only, both 5xx, setup gap, FAIL; smoke apart.

## Measurements

How: all on one build machine (24 cores), every run in the same seat (7 GiB memory, 6 CPUs, 6
jobs), three repetitions, median and spread; each step's wall, user and sys time and peak memory
from `getrusage` of the build's processes, and the host's 1-minute load when it started (other
seats were running, so load is recorded rather than controlled).

- **Rust:** v0.12's generated crate, `cargo build` into an empty target directory (the registry
  already fetched; the machine's settings: `CARGO_INCREMENTAL=0`, `debug = line-tables-only`); a
  no-op rebuild; a one-line change in the largest handler file, with `CARGO_INCREMENTAL=0` and
  with `1`; a cold `cargo build --release`.
- **Go:** the generated app, `go build` with an empty `GOCACHE` (the module cache already filled);
  again with only the standard library cached (Rust's comes precompiled); a no-op rebuild; a
  one-line change in the largest handler file; a cold `-trimpath -ldflags "-s -w"` build.
- **The one-line change** is a comment and, separately, a new function. Go can compile a
  comment-only change to the same object and skip the link (0.26 s on pilot 2), which says
  nothing about real edits, so the new-function edit is the one compared.

## Results

Measured on 2026-12-05: the Laravel Go target as of this commit (cognate-gen at Cognate `0bffa9c`)
against Cognate v0.12's Rust target (`0f087e1`), both pilots, the same inputs and recordings
(build machine chains pilot-go16 and pilot-go17 for Go; v0.12's own runs for Rust).

**In short.** Everything the Go app answers matches PHP: every Go FAIL on both pilots is a
fail-closed 501, with no 500, no status difference and no body difference. Pilot 2's tests pass
as v0.12's do; pilot 1 passes fewer (14 success-path tests against 48), and 50 of its 60 FAILs
fall in four constructs the Go target doesn't render yet, none of which Go or Laravel Go
prevents. Cold, the Go apps build 2 to 2.3 times faster than the Rust crates, and a release build is 4.4
to 5.1 times faster with a sixth of the CPU time; after a one-line change, Go and incremental
Rust rebuild in about the same time.

### Translated counts

From each generated `cognate/report.json`, measured again at this commit on the same inputs: the
Rust columns are Cognate's Rust target at this commit, not v0.12, and the replays below are still
the 2026-12-05 runs. Each target's report counts the code that target wrote: a route, method or
expression the Go app answers 501 for doesn't count as complete or translated in the Go report,
so the Go and Rust columns differ ([The report](generate.md#the-report-cognategenerate2)). The
units and the target gaps are what each target renders.

| | Pilot 1 Go | Pilot 1 Rust | Pilot 2 Go | Pilot 2 Rust |
|---|---|---|---|---|
| routes (total / registered / complete) | 104 / 104 / 91 | 104 / 104 / 103 | 37 / 37 / 37 | 37 / 37 / 37 |
| methods translated / total | 271 / 354 | 312 / 354 | 27 / 77 | 32 / 77 |
| expressions translated / total | 4538 / 9381 | 7154 / 9381 | 507 / 4947 | 1244 / 4947 |
| route units generated / partial | 91 / 13 | 103 / 1 | 37 / 0 | 37 / 0 |
| handler units generated / partial | 10 / 11 | 20 / 1 | 2 / 0 | 2 / 0 |
| app functions generated / partial | 66 / 15 | 80 / 1 | 4 / 7 | 8 / 3 |
| services generated / partial | 28 / 31 | 39 / 20 | 5 / 3 | 5 / 3 |
| config units generated / partial | 0 / 17 | 3 / 14 | 0 / 11 | 2 / 9 |
| commands and jobs generated / partial | 0 / 5 | 4 / 1 | 0 / 3 | 0 / 3 |
| Cognate-level gaps (`not_yet`) | 59 in 18 constructs | same | 51 in 30 constructs | same |
| Go target gaps (`not_yet`) | 69 in 20 constructs | none | 21 in 8 constructs | none |

Pilot 1's Go app answers 501 for 13 routes, through 11 stubbed handlers (`routes.stub_categories`):
8 call an app function the Go target doesn't render, and one each has a validated input it didn't
render, an upsert whose model has observers and a statement it doesn't render yet. The Rust app
answers 501 for one of those routes. Pilot 2's target gaps are config sections (11), console
commands (3), two console expressions, a `Cache::remember()` callback, a call of an app function
the target doesn't render, a services method, an exception value (`AppE::Exc`) and a PHP runtime
operation (`AppE::Php`).

### Replays

PASS categories per recording, Go next to v0.12, the same recordings.

| Recording | Go | Rust v0.12 |
|---|---|---|
| pilot 1, old recording, tests | success 14, error 9, both 5xx 17, setup gap 3, FAIL 60 | success 48, error 32, reject-only 3, both 5xx 17, setup gap 3 |
| pilot 1, old recording, smoke | success 9, error 13 | the same |
| pilot 1, smoke recording, tests | success 14, error 9, both 5xx 17, setup gap 3, FAIL 60 | success 51, error 32, both 5xx 17, setup gap 3 |
| pilot 1, smoke recording, smoke | success 9, error 14, both 5xx 1 | the same |
| pilot 1, smoke11 recording, smoke | success 24, error 21, both 5xx 13, FAIL 4 | success 28, error 21, both 5xx 13 |
| pilot 1, v12 recording | FAIL 13 | success 7, error 6 |
| pilot 2, old recording, tests | success 2, error 2, both 5xx 1 | the same |
| pilot 2, old recording, smoke | success 21, both 5xx 15, FAIL 2 | success 23, both 5xx 15 |
| pilot 2, smoke recording, tests | success 2, error 2, setup gap 1 | the same |
| pilot 2, smoke recording, smoke | success 23, setup gap 17, FAIL 2 | success 25, setup gap 17 |
| pilot 2, smoke11 recording, smoke | success 28, error 4, setup gap 20, FAIL 6 | success 34, error 4, setup gap 20 |

Every Go FAIL is a fail-closed 501. Pilot 1's 60 failing tests, by the first construct each
request reaches (a request counts once per construct): 20 an island whose result is an object
the handler holds, reached through an app function; 17 app-level expressions (`AppE::Clock`,
`AppE::InputValue`, `AppE::Loaded`); 7 two `where()` operators (`eq_raw`, `is_not_in_text`); 6
a handler body with a runtime gap (text written to a date column in a form only `strtotime()`
reads); 6 `tenancy()->initialize()` inside an app function; 2 an app function that writes a
model it is passed; 1 the health handler; 1 a session write. Its smoke11 FAILs are the storage
handler (4); its v12 recording, tenancy inside an app function (9) and the object island (4).
Pilot 2's FAILs are the storage (4) and health (2) handlers.

### Generated code size

| | Pilot 1 Go | Pilot 1 Rust v0.12 | Pilot 2 Go | Pilot 2 Rust v0.12 |
|---|---|---|---|---|
| generated code (`.go` / `.rs`) | 99 files, 17,267 lines | 106 files, 26,800 lines | 56 files, 10,462 lines | 54 files, 14,666 lines |
| without the runtime templates (Go: `php/`, `phprt/`; Rust: the files the same in both pilots) | 71 files, 8,986 lines | 94 files, 19,741 lines | 28 files, 2,249 lines | 42 files, 7,607 lines |
| binary, development build (Go `go build`; Rust debug) | 53.5 MB | 203.1 MB | 52.3 MB | 175.3 MB |
| binary, release build (Go `-trimpath -s -w`; Rust `--release`, not stripped) | 37.2 MB | 55.1 MB | 36.5 MB | 44.6 MB |

Go's runtime templates are about 8,250 lines in every app (`php/` for the handlers, `phprt/` for
the services); Rust's runtime is the separate `cognate` crate, not counted. Go renders fewer units
(above), so the sizes compare targets at different coverage: they are not a like-for-like measure
of verbosity.

### Compile times

Seconds, median of 3 (min-max); the method is under [Measurements](#measurements).

| Step | Pilot 1 Rust | Pilot 1 Go | Pilot 2 Rust | Pilot 2 Go |
|---|---|---|---|---|
| cold (Go: the standard library compiled too) | 100.4 (97.9-102.7) | 43.9 (43.4-47.5) | 82.5 (81.7-87.4) | 42.0 (41.8-46.1) |
| cold, Go with only the standard library cached | | 33.6 (33.3-33.7) | | 31.8 (31.7-32.5) |
| no-op rebuild | 0.34 | 0.19 | 0.35 | 0.19 |
| one-line change, a new function (Rust: incremental 0 / 1) | 31.1 / 7.4 | 7.0 (6.1-7.1) | 13.4 / 4.4 | 5.1 (4.2-5.2) |
| one-line change, a comment (Rust: incremental 0 / 1) | 31.9 / 7.4 | 2.5 | 14.1 / 4.4 | 0.26 (no relink) |
| release (Rust `--release`; Go stripped, cold) | 235.4 (232.7-244.2) | 46.1 (45.7-46.6) | 197.6 (194.0-197.8) | 44.6 (43.7-45.5) |
| CPU time of the cold build, user + sys | 414 | 224 | 396 | 212 |
| CPU time of the release build, user + sys | 1298 | 228 | 1157 | 218 |
| peak memory of one compiler process, cold | 1.6 GB | 1.2 GB | 1.0 GB | 1.2 GB |

Go's cold build is dominated by Laravel Go, its dependencies and the standard library (the two
pilots differ by 2 s); Rust's by the generated crate itself (the pilots differ by 18 s).

### Go next to the Rust target, construct by construct

Harder in Go:

- **Throwables.** No `?` and no expression blocks: a PHP throwable is a panic recovered at one
  boundary, and the block-valued forms are function literals called in place
  (`templates/phprt/value.go:105-117`; `golden/services-app/services/*.go`, `return func() T {`).
  Cost: 9.3 ns per call that doesn't throw, about 0.5 µs per throw more than an error return.
- **gofmt is part of the contract.** The printer tracks the indentation of nested function
  literals, drops parentheses around a whole condition, and prints float and bit operators as
  calls because gofmt's spacing of `*`, `&`, `^` depends on nesting
  (`templates/phprt/ops.go:112-139`).
- **Unused variables and imports are compile errors.** Every declaration is followed by `_ = x`;
  imports are collected per file (`golden/*/handlers/*.go`).
- **No sum types.** An enum is `type E int` with methods; an optional scalar is a pointer
  (`templates/phprt/helpers.go:16`).
- **One method namespace per type.** Interface methods are `I_<name>` wrappers so they can't
  clash with the class's own (`golden/services-app/services/services_tally.go`, `I_step`).
- **Laravel Go's defaults.** Each of the 23 rows under
  [Where Laravel Go's defaults differ from PHP](#where-laravel-gos-defaults-differ-from-php) is
  a default the templates override; tenants need a pool per schema because connections are
  configured once (`config/database.go:26-27`, `templates/bridgeapp/tenancy.go:47`).
- **A beta framework.** v0.1 to v0.2 broke APIs a generator writes within two days, and the
  version constant still says 0.1.0 ([The pinned target](#the-pinned-target)); everything
  release-specific sits in one version-named layer for that reason.

Easier in Go:

- **Objects are handles.** `*Class` gives PHP's identity and in-place writes without
  `Rc`/`RefCell` or `&mut` argument ordering (`services_tally.go`, `Pass`).
- **Garbage collection.** Closures (`array_map` callbacks, the in-place function literals)
  capture variables without clones or moves.
- **Immutable arrays.** An element write that reads the array it writes is an ordinary
  assignment (`phprt.SetPath`); the Rust target has to read first, then borrow (`Expr::touches`).
- **Transactions.** `db.TransactionValue` already rolls back on a panic (`db/tx.go:90-101`), so
  the panic design composes with it (test `TestAThrowingServiceInATransactionLeavesTheDatabaseUnchanged`).
- **Request-scoped state** (attributes, tenant, clock) rides on the request's context
  (`web/request.go:164-168`) instead of parameters threaded through every function.
- **Build times**, above: 2 to 2.3 times faster cold, 4.4 to 5.1 times faster for a release
  build with a sixth of the CPU time. A rebuild after a one-line change takes about as long as
  Rust's incremental rebuild (7.0 s against 7.4 s, 5.1 s against 4.4 s), and a quarter to a
  third of the build machine's non-incremental one.

### Open items

- **The Go target, pilot 1:** the four constructs behind 50 of the 60 failing tests: an island
  whose result is an object, reached through an app function (20); `AppE::Clock`,
  `AppE::InputValue`, `AppE::Loaded` (17); `where()` with `eq_raw` and `is_not_in_text` (7);
  `tenancy()->initialize()` inside an app function (6). Then by-ref model parameters (2), the
  health and storage handlers, session writes. Being worked through in the
  [Go parity](#go-parity) phase; the first and the last of the four are rendered now.
- **Counted but not reached by a replay** (pilot 1's 132 target gap occurrences, mostly the same
  roots seen through callers): an exception value built from a caught one (`AppE::Exc`),
  `AppS::LetCreated`, writes to JSON columns, `decrypt_opt`, `validation_error`, records,
  `QEnd::PluckList`, keyed model collections, config sections, console commands, queued jobs;
  in the services, `sprintf` and `app($class)` with a computed class name.
- **try/catch golden test** with PHP-made expectations (a condition of the throwable design):
  open until a fixture's `try` renders (events-app's handler waits on by-ref model parameters and
  `AppE::Exc`).
- **A Go equivalence driver** for the services fixture's PHP-made cases (`cases.json`,
  `expected.jsonl`), as Cognate runs them against the Rust services.
- **A context for the services**, to remove the boundary mutex.
- **Upstream candidates** for go.laravel.com v0.2.0 (not filed; collected for Burak's decision):
  the version constant (`internal/version/version.go:6`), `web.Proxy` drops `Set-Cookie`
  (`web/passthrough.go:42`), a standard handler can't reach `*web.Request`
  (`routing/router.go:152-163`), `SpoofMethods` rewrites `r.Method` before routing
  (`middleware/spoofing.go:47`), the SQLite WAL pragma can't be turned off
  (`db/sqlite/sqlite.go:67`), `StartSession` overwrites a session it can't read
  (`middleware/session.go:162-222`).

### Recommendation

**Decision (Burak, 2026-12-06): Laravel Rust and Laravel Go are both primary targets.** The
merge of the Go target into Cognate's repository as one connector still stands. From now on a new generator
feature lands for both targets, or its pull request says why only one and opens a task for the
other. The next phase is Go parity: the Go target reaches v0.12's results on both pilots,
recording by recording, in the order of the [open items](#open-items) (the four constructs
behind 50 of pilot 1's FAILs, the remaining Go-only constructs, the try/catch golden test, a
context for the services, the equivalence driver).

The trial recommended Laravel Go as a second target for the same converter.

1. **Keep Laravel Rust as the primary target.** On the same IR and the same recordings, the Rust
   target passes 48 and 51 success-path tests on pilot 1 where the Go target passes 14, and
   laravel-rust's move from 0.1.4 to 0.1.5 during the pilots changed no API the generator writes,
   where Laravel Go's v0.1 to v0.2 did, within two days.
2. **Merge the Go target into Cognate as a second target**, now that the IR is target-neutral (R1-R2c) and
   the Go target consumes it through E1 alone: `crates/cognate-go-gen` becomes
   a target module with its own templates. The trial proposed a shared
   command. Today, run `cargo cognate-go generate` for Go and `cargo cognate generate` for
   Rust. The `go/` directory (the bridge client and the kit's Go side) sits next to
   Cognate's PHP package. Pin one Laravel Go release per target file and move it only on purpose.
3. **If Go parity is wanted, the next round is known:** the four constructs behind 50 of pilot
   1's 60 FAILs, a context for the services, the try/catch golden test, and a Go equivalence
   driver for the services fixture. None of them needs anything Go or Laravel Go lacks.
4. **Revisit Go as the primary target** when Laravel Go has gone a month (or a 1.0) without
   breaking an API the generator writes, and the Go target matches v0.12's PASS on both pilots.
   The build-time advantage measured here (2 to 2.3 times faster cold, 4.4 to 5.1 times
   faster release builds with a sixth of the CPU) is real and grows with the app.

Unchanged by the target: the compatibility kit's findings (sessions are incompatible both ways
and an unreadable session is overwritten, as with Laravel Rust) and the bridge, which works the
same from Go ([The bridge's Go client](#the-bridges-go-client)).

## Go parity

Burak's decision of 2026-12-06 makes both targets primary; this phase brings the Go target to
Cognate v0.12's results on both pilots, recording by recording. Every round is measured the way the
trial was (the same inputs, recordings and judge), next to the baseline: **P0**, the trial's
measured round reproduced exactly on a new build machine (pilot-p0-vou, pilot-p0-prak: every
category of every recording equal to pilot-go16/17).

| Round | What it adds | Pilot 1 tests (old / new recording) | Pilot 1 smoke11, v12 | Pilot 2 |
|---|---|---|---|---|
| P0 (trial, c1ab275) | baseline | success 14, error 9, both 5xx 17, setup gap 3, FAIL 60 | 24 / 21 / 13, FAIL 4; FAIL 13 | as in the trial |
| P1a | an island's nullable object result through an app function; `tenancy()->initialize()` in an app function (with the app-fn-tenant fix's marks and walk) | unchanged: FAIL 60 | unchanged | unchanged |

P1a changes no category yet, and that is what the analysis predicted: the requests it unblocks go
on to the next construct the Go target doesn't render. The 60 failing tests' first gaps moved from
"an island's result of this type" (20) and "`tenancy()->initialize()` in an app function" (6) to
app-level expressions (28: `AppE::Clock`, `AppE::InputValue`, `AppE::Loaded`), `where()` operators
(14) and a query that runs only when optional values are there (8), the next round's constructs.
Every failure is still a fail-closed 501. The app-fn-tenant fix (#31) made the Rust target keep a tenant for the
caller too, so both targets now reach PHP's order on that path, and herbarium-app (#32) pins it.

| Round | What it adds | Pilot 1 tests (old / new recording) | Pilot 1 smoke11, v12 | Pilot 2 |
|---|---|---|---|---|
| P1b | `AppE::Clock` and Carbon arithmetic, `AppE::InputValue`, `AppE::Loaded`, `$request->integer()`, `where()` raw equality and `whereIn()` of text; the app's time zone in the database, as Eloquent writes and reads it | success 14, error 10, both 5xx 17, setup gap 3, FAIL 59 | unchanged | unchanged |

P1b moves one test from FAIL to the error path. As with P1a, the requests it unblocks mostly stop
at the next construct the Go target doesn't render: the 59 failing tests' first gaps are now
app-level expressions (25: `AppE::Upsert` 14, `AppE::ValidatedJson` 11), a query that runs only
when optional values are there (8), an app function that writes a model it is passed (7), runtime
gaps (6) and a view whose name is computed (6). Every failure is still a fail-closed 501.

The database zone has no effect on either pilot's categories. Pilot 1 runs in UTC, and pilot 2's
recordings never read back a timestamp they wrote. It is measured against PHP instead, on a
services library fixture of 32 PHP-made cases (Go 32 of 32) and five zone cases (Go 5 of 5). In
the zone cases, timestamps are written and read back in a non-UTC app zone: on both sides of a
spring-forward change, a wall time inside the skipped hour, and a wall time repeated by the autumn
fold, which PHP reads as the later one.

## Decisions

Taken on 2026-12-05 (Burak decided 1 and 4).

1. **E1**: (a), an in-process target. PR #21 (`load` / `analyze` / `render`, public body
   submodules).
2. **E2**: (a), an includable harness. PR #23.
3. **E3**: one JSON file of signing vectors that the Rust, PHP and Go suites read. PR #24.
4. **The Rust-text layer**: fixed in Cognate now, not left as a gap: config values and job field
   types (R1, PR #22), then the services and the islands as a typed, target-neutral tree (R2),
   the body layer's remaining Rust paths (R2b), the error callbacks (R2c), and the latent defects
   found while reading the services translator (the services fixes, with tests). Merged as PR #22, #26,
   #27, #28 and #29; each step before F changed no generated byte. The Go target renders the
   services only from the merged tree.
5. **Views**: converted Blade renders with `text/template` and generated PHP escaping, for byte
   parity with Blade; not Laravel Go's `html/template` views.
6. **Laravel Go defaults that differ from PHP**: the generated app reproduces PHP's behaviour,
   each case listed with file:line ([the table](#where-laravel-gos-defaults-differ-from-php)).
7. **Throwables in the Go target**: a PHP throwable is a Go panic carrying `*php.Exception`,
   recovered only where the generated code enters the services; arrays are values
   (copy-on-write). Accepted with conditions, and where each stands:
   - one `recover`, and only for `*php.Exception` (any other panic goes on): done
     (`templates/phprt/value.go:105-117`, `TestCatchLetsAnyOtherPanicGoOn`);
   - no goroutine inside a recover scope, no recover in shared helpers: done;
   - a throwing service inside a transaction rolls it back: done
     (`TestAThrowingServiceInATransactionLeavesTheDatabaseUnchanged`; `db/tx.go:90-101`);
   - the cost of defer and panic, measured: done (9.3 ns per call without a throw, about 0.5 µs
     per throw);
   - why not A-normal-form lifting, written down: done (above);
   - each try/catch case a golden test with PHP-made expectations: **open**, no fixture's `try`
     renders yet ([Open items](#open-items)).
8. **The measured round** is the Go target at one commit, with no follow-up round folded in; the
   next round's work is listed under [Open items](#open-items).
9. **Targets** (Burak, 2026-12-06): Laravel Rust and Laravel Go are both primary targets, not one
   primary and one second; the merge into one connector repository stands, and a new generator
   feature lands for both targets or says why not and opens a task for the other
   ([Recommendation](#recommendation)).
