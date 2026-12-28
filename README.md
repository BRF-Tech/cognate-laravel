# Cognate for Laravel

**Run one Laravel app across PHP, Rust and Go.** Cognate connects a Laravel PHP app to [Laravel Rust](https://github.com/laravel/rust-framework) and [Laravel Go](https://laravel.com/go/docs), and translates PHP code to either of them by rules. No LLM is involved.

> **Status: beta (0.1.0-beta.1).** Run generated code against test data, and compare every route with PHP before you rely on it.

You don't have to rewrite an app, or wait until every Composer package exists in another language. The PHP app keeps running, and you move the parts you want to move.

There are two ways to use Cognate, and the first doesn't need the second:

| | [1. Connect](#1-connect) | [2. Convert](#2-convert) |
|---|---|---|
| **For** | A Laravel PHP app next to a Rust or Go service you write | A Laravel PHP app you want to move, route by route |
| **You get** | Signed calls to PHP packages, the user logged in to PHP, tenants, forwarded routes | A Laravel Rust or Laravel Go app, and a report of what was translated and what wasn't |
| **Start with** | [The bridge](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/bridge.md) | [Getting started](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/getting-started.md) |

## Install

The commands need Rust 1.99 or newer:

```sh
cargo install --locked cargo-cognate --version 0.1.0-beta.1      # cargo cognate
cargo install --locked cargo-cognate-go --version 0.1.0-beta.1   # cargo cognate-go, for Laravel Go
```

The PHP package needs PHP 8.3 or newer. It holds the bridge's PHP side and the tools that read your app and record its requests:

```sh
composer require brf-tech/cognate-laravel:0.1.0-beta.1
```

Add `--dev` if you only want the tools. Name the version each time: neither Cargo nor Composer picks a beta by itself.

A service you write yourself uses the bridge's client library: the crate `cognate = "=0.1.0-beta.1"` in Rust, or `go get github.com/brf-tech/cognate-laravel/go/bridge@v0.1.0-beta.1` in Go.

**Try it without your own app.** This translates a small sample app from the repository. It needs no PHP:

```sh
git clone https://github.com/BRF-Tech/cognate-laravel.git
cd cognate-laravel

cargo cognate generate php/tests/fixtures/diff-app \
  --php-facts crates/cognate-gen/tests/fixtures/diff-app/php-facts.json \
  --schema crates/cognate-gen/tests/fixtures/diff-app/schema.json \
  --out ../notes-rust
```

To see a result without running anything, compare [a PHP controller](https://github.com/BRF-Tech/cognate-laravel/blob/main/crates/cognate-gen/tests/fixtures/translate-app/app/app/Http/Controllers/PostController.php) with the [Rust](https://github.com/BRF-Tech/cognate-laravel/blob/main/crates/cognate-gen/tests/golden/translate-app/src/http/handlers/post_controller.rs) and [Go](https://github.com/BRF-Tech/cognate-laravel/blob/main/crates/cognate-go-gen/tests/golden/translate-app/handlers/post_controller.go) written from it. [Getting started](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/getting-started.md) covers Go and your own app.

## 1. Connect

The PHP app runs as its own process. A Rust or Go app sends it signed requests over a Unix socket or a private network.

- **Use Composer packages from Rust and Go.** PHP methods marked `#[Expose]` can be called; nothing else can. Rust gets typed clients, generated from their signatures. Go calls them by service and method name.
- **Keep PHP's login.** The other app asks PHP who is logged in, and calls can run as that user, so gates and policies decide in PHP. The apps don't share a session store: PHP keeps its own.
- **Forward whole routes.** Filament, Livewire and Horizon pages go to PHP with their sessions and CSRF checks.
- **Follow the tenant.** PHP resolves the stancl/tenancy tenant. Calls and forwarded requests run in it, and with one PostgreSQL schema or one MySQL database per tenant, so do the other app's own queries.
- **Call Go packages from PHP and Rust**, through a [Go package host](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/bridge-peers.md#the-go-package-host).

The Rust client also carries files both ways, queues calls on the PHP side, takes signed callbacks from PHP and sends calls in batches. With FrankenPHP's worker mode a call took about 1.3 ms at the median ([measurements](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/bridge.md#performance)).

CI runs [common packages](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/bridge.md#the-package-matrix) from Rust end to end: medialibrary, Excel, DomPDF, Intervention Image, permission, activitylog, Socialite, stancl/tenancy and Livewire. S3 storage isn't tested yet. See the [medialibrary](https://github.com/BRF-Tech/cognate-laravel/tree/main/examples/medialibrary) and [packages](https://github.com/BRF-Tech/cognate-laravel/tree/main/examples/packages) examples.

**The connector (in progress)** is a small Go binary behind your web server. It picks the app that answers each request from a signed routing table. Today it routes between PHP and a generated Rust app; Go routes come next. See [docs/connector.md](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/connector.md).

## 2. Convert

> **Don't expect a whole app to move today.** We tested two real applications with 141 routes together, on PostgreSQL and MySQL 8.4 (both use PostgreSQL; we adapted them for the MySQL runs). The generated app answers 30 of the routes, and in the cases we asked, all 30 gave PHP's answer on Laravel Rust and on Laravel Go. It forwards the other 111 to PHP, most of them package pages such as Filament and Horizon, so the PHP app has to keep running. In one of the two apps, only Laravel's own three routes are translated. In a sample blog app with 52 routes, 51 gave PHP's answer on SQLite, PostgreSQL and MySQL 8.4; the other one, which stores an uploaded image, answers `501`. [Connect](#1-connect) doesn't depend on any of this.

1. **Collect facts.** `cognate-facts` reads types, routes and models from a copy of the PHP app.
2. **Audit.** `cargo cognate audit` reports what needs care and how each Composer package maps.
3. **Generate.** `cargo cognate generate` writes a Laravel Rust app. `cargo cognate-go generate` writes a Laravel Go app from the same facts.
4. **Compare.** `cargo cognate diff` replays recorded requests on PHP and on the generated app. It compares status, headers, bodies and database changes.

A translated route is a candidate until the comparison passes. The same input gives the same output.

### What works, and what answers 501

The rule: **what the generator can't translate isn't guessed. The route answers `501 Not Implemented`, and `cognate/report.json` says why**, with the file and line. A handler that is only partly translated stops before its first write. A few translated handlers can still answer 501 after a write and keep what they wrote; the report [names them](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/generate.md#a-501-after-a-write).

This is a goal we test against, not a guarantee. Known differences from PHP are still being closed, so compare every route before you rely on it.

Both targets come from the same analysis, but **Go covers less than Rust today**:

| | Laravel Rust 0.5.0 | Laravel Go 0.5.0 |
|---|---|---|
| Routes, middleware, inline `validate()`, handlers | Translated by rules; other constructs answer 501 | Fewer constructs than Rust |
| Validation rules | The common rules run as Laravel runs them: on the value as it was sent, in the rules' order, with its English messages. Any other rule answers 501 | The same |
| Laravel's own routes (`/up`, `sanctum/csrf-cookie`, `Route::view()`) | Yes; forwarded to PHP where the app listens to the health event or the route's settings can't be read | The same |
| Form requests (`store(StorePostRequest $request)`) | Yes, for a class with `rules()`, `messages()`, `attributes()`, a one-line `authorize()` and a `prepareForValidation()` that only merges input; `withValidator()`, `after()` and computed rules answer 501 | The same |
| Models and relations | Yes; some relations in JSON answer 501 | Fewer: belongs-to, has-one, has-many and many-to-many relations load; polymorphic ones answer 501 |
| `SoftDeletes` | Yes: queries, relations and route binding leave the deleted rows out, and `delete()`, `restore()`, `forceDelete()`, `withTrashed()`, `onlyTrashed()`, `firstOrCreate()` and `updateOrCreate()` work; `destroy()` on such a model answers 501 | The same |
| Models with a package trait other than Sanctum's `HasApiTokens` | 501 where the model is used | 501 where the model is used |
| `withCount('comments')` | Yes; a condition, an alias or `orderBy('comments_count')` answers 501 | The same; many-to-many relations answer 501 |
| `create([...])`, `update([...])` with the keys written out | Yes; some cases answer 501 | Yes; more cases answer 501 |
| `create($data)`, `update($data)`, `fill($data)` with a whole array | Yes, for the array `$request->validate([...])` returned, changed or not; 501 for any other array | The same |
| `$post->tags()->sync($ids)`, `attach()`, `detach()`, `syncWithoutDetaching()`, `toggle()` | Yes, with integer ids; attributes for the join table answer 501 | The same |
| `$model->delete()`, `destroy($id)` | Yes; 501 when an observer listens to `deleting`, or its `deleted` can't be translated | The same |
| `->when($value, fn ($query) => $query->where(...))`, `where($column, 'like', ...)` | Yes, for `where()` clauses on the request's own input or a variable; other callbacks answer 501 | The same |
| `paginate()`, `simplePaginate()` in JSON answers | Yes; `cursorPaginate()` and `appends()` answer 501 | The same |
| `{{ $posts->links() }}` and a page in a view | Translated for Laravel's own Tailwind view; not compared with PHP yet | The same |
| API resources (`new PostResource($post)`, `PostResource::collection($posts)`, `whenLoaded()`) | Yes, for a class with one `toArray()` that returns an array; `when()`, `mergeWhen()` and `ResourceCollection` classes answer 501 | The same |
| `redirect()`, `back()`, `to_route()` with `with()`, `withErrors()`, `withInput()`, `onlyInput()` | Yes, in the generated app's own session, or in PHP's when the bridge shares it; computed keys, flashed objects and headers answer 501 | The same |
| Service classes, Blade views, language files | Translated by rules; other constructs answer 501 | Fewer constructs than Rust |
| Blade components (`<x-...>`), component layouts too | Yes, for anonymous components with attributes and a default slot; class components, `<x-dynamic-component>` and `$attributes` answer 501 | The same |
| Jobs | Translated by rules, on the `sync`, `database` and `redis` drivers; another driver answers 501 | The same drivers; [fewer constructs](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/go.md#queued-jobs) |
| Console commands | Translated by rules | Not yet |
| Policies (`Gate::authorize()`, `$user->can()`, `@can`) | Yes, for the policy Laravel finds by the model's name; `before()`, any other gate and the `can:` middleware answer 501 | The same |
| Laravel's HTTP client | Yes | For single requests; `Http::pool()`, `retry()`, `asForm()` and a query answer 501 |
| Package calls inside a handler | Some, through the bridge | Not yet |
| Package routes (Filament, Livewire, Horizon) | Forwarded to PHP | Forwarded to PHP |
| Rate-limited routes (`throttle`) | 501 | 501 |

Some limits to know first:

- The databases are SQLite, PostgreSQL and MySQL 8.4. MariaDB and other MySQL versions stop the generation.
- MySQL has limits of its own. [Some column types, indexes and connection settings](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/generate.md#mysql-84-base-migrations) stop the generation, and some queries and values answer 501. CI compares both targets with PHP on MySQL 8.4 for small test apps. `cargo cognate diff` can't restore a MySQL database, so it doesn't prove a route there.
- Feature tests, notifications, mail and queued event listeners aren't generated. A listener that runs at once is translated where a translated handler fires its event.
- Queries without a model (`DB::table()`) answer 501. So do most cache calls; on Laravel Rust, `Cache::remember()` in a `return` works on the `database` and `array` stores.
- Dynamic PHP, such as `eval` or a method name computed at run time, is mostly reported and not translated.
- On SQLite the generated app keeps the file's journal mode, as PHP does. Laravel Rust reads it when it starts, so don't change it while the app runs. If the generator can't read the setting in `config/database.php`, [set `DB_JOURNAL_MODE`](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/generate.md#database-connections-and-transaction-errors).
- The generated app has one database connection, PHP's default one, and a tenant's own. A query on a second connection answers 501.
- The generated app has a session store of its own. Through the bridge its web routes can use PHP's session, which PHP keeps; without the bridge, a user logged in to PHP is a guest there.
- Some answers differ in form: some error pages aren't PHP's, and request body limits are the target framework's.

The full lists: [Rust and shared limits](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/generate.md#limitations), [what Go doesn't render yet](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/go.md#what-the-laravel-go-target-doesnt-render-yet).

## Documentation

| Page | What it covers |
|---|---|
| [Getting started](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/getting-started.md) | Install, translate the sample app, then your own |
| [Bridge](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/bridge.md) | PHP packages from Rust and Go, sessions, tenants, security, the protocol |
| [Three-way bridge](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/bridge-peers.md) | The design for PHP, Rust and Go in one app, and the Go package host |
| [Connector](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/connector.md) | One signed routing table in front of every app |
| [Facts](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/php-facts.md) | What `cognate-facts` collects from the PHP app |
| [Auditor](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/audit.md) | The report on constructs and packages |
| [Generator](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/generate.md) | Every translation rule, the report, decisions and limits |
| [Go target](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/go.md) | Using it, how the Go output differs, what is missing |
| [Differential testing](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/diff.md) | Recording, replaying and comparing requests |
| [Compatibility kit](https://github.com/BRF-Tech/cognate-laravel/blob/main/docs/compat.md) | What PHP, Rust and Go can share: encryption, cookies, password hashes, sessions |

## Roadmap

| Phase | What | State |
|---|---|---|
| 0 | Compatibility kit | Available |
| 1 | Auditor | Preview |
| 2 | Bridge and connector | Bridge in preview, connector in progress |
| 3 | Generators and differential testing | Beta, both targets; Go is catching up with Rust |
| 4 | More handler bodies translated by rules, `cargo cognate convert` to run the steps unit by unit, and comparing on mirrored traffic | Planned; the `convert` command only prints a notice today |
| 5 | Filament panels, once Filament for Rust has an API | Not started |

## Repository layout

```
crates/cognate             Laravel Rust package: the bridge client
crates/cargo-cognate       CLI: `cargo cognate` (audit, bridge, connector-table, diff, generate)
crates/cargo-cognate-go    CLI: `cargo cognate-go generate`
crates/cognate-audit       The auditor
crates/cognate-bridge-gen  Typed bridge clients and package adapters
crates/cognate-gen         PHP analysis, shared by both targets, and the Laravel Rust target
crates/cognate-go-gen      The Laravel Go target
crates/cognate-diff        Replay and comparison
crates/cognate-compat      Compatibility kit, Rust side
php/                       Composer package `brf-tech/cognate-laravel`: the bridge's PHP side, `cognate-facts`, `cognate-diff`
go/                        Go module: bridge client and package host, connector, compatibility kit's Go side
compat/                    Compatibility kit: PHP side, test keys, fixtures
docker/cognate-go-dev      Build image for the Go target
docs/                      Documentation
examples/                  PHP packages called from Laravel Rust
tools/                     Test vector tools
```

## Not affiliated

Cognate is an independent open-source project by [BRF Tech](https://github.com/BRF-Tech). It is not affiliated with, endorsed by, or sponsored by Laravel Holdings Inc., the Filament project, the Rust Foundation or Google LLC. "Laravel" is a trademark of Laravel Holdings Inc. "Rust" is a trademark of the Rust Foundation. Go is a trademark of Google LLC.

## License

[MIT](https://github.com/BRF-Tech/cognate-laravel/blob/main/LICENSE) © 2026 BRF Tech
