# `cargo cognate generate`: deterministic generators (beta)

`cargo cognate generate` writes a Laravel Rust app from a Laravel PHP app. It works by rules,
from facts the PHP side collected, and gives the same output for the same input. No LLM is
involved. Next to the crate it writes a report that says, for every unit, what was generated,
what was left as a stub and why, and which decisions are left to a human.

A `v0.6` or `v0.12` on this page, said of the generators, is a step of the work before the first
release. Every release has all of them.

```sh
cargo cognate generate path/to/app \
  --php-facts php-facts.json \
  --audit audit.json \
  --database pgsql:app_db --pg-schema public \
  --php=8.4 \
  --out ../app-rust
```

`--php` is the version your PHP app runs. Without it, a route whose result depends on the PHP version stays in PHP,
when composer.json admits several versions ([Routes left to PHP](#routes-left-to-php)).

Nothing the generator writes is accepted on its own word. A generated handler is a candidate
until it passes the differential test against the PHP app ([diff.md](diff.md)); the report marks
which routes can be judged that way.

## Inputs

| Option | What it is |
|---|---|
| `<APP_DIR>` | The PHP app. Only read: route files, controllers, models, jobs, commands, policies, Blade views, `config/*.php`, `composer.json`. `.env*` files are never opened. |
| `--php-facts <FILE>` | `cognate.php-facts/1` from `php/bin/cognate-facts` ([php-facts.md](php-facts.md)): `route:list` with each route's `where()` constraints and router order, `model:show` for every model. Required. |
| `--audit <FILE>` | `cognate.audit/1` from `cargo cognate audit` ([audit.md](audit.md)). Optional: it tells package code (Filament, Livewire, ...) from app code by layer, and package config files from app config files by package name. |
| `--database <URL>` | The live schema. `sqlite:<path>` opens the file read-only. `pgsql:<database>` runs one catalog query through `psql`, with `DB_HOST`, `DB_PORT`, `DB_USERNAME` and `DB_PASSWORD` from the environment (the password goes through `PGPASSWORD`, never the command line). `mysql:<database>` reads the [MySQL 8.4 base schema](#mysql-84-base-migrations). Other drivers, including MariaDB, stop generation. |
| `--pg-schema <NAME>` | A PostgreSQL schema to read, repeatable, in order. Default `public`. The first one is the default schema; give a tenant schema after it to type the tenant models. |
| `--tenant-database <NAME>` | With `mysql:<database>`: the database of one tenant (stancl/tenancy gives each tenant one). The tenants' tables are read from it, to type the tenant models. Its name isn't written anywhere: the output is the same for every tenant. Its tables stay out of the base migration. A model whose table has other columns in one database than in the other isn't generated. |
| `--schema <FILE>` | A `cognate.db-schema/1` file instead of a database (every run writes one, see below). |
| `--out <DIR>` | The crate's directory. Default `./cognate-generated`. A directory inside the app is refused; so is a non-empty directory that doesn't hold `cognate/report.json` from an earlier run. If a previous `cognate/bridge-adapters.json` or `cognate/php/cognate-bridge.php` would be left behind, generation stops before writing anything. Choose an empty `--out` or review and remove those files first. |
| `--name <NAME>` | The crate's package name. Default `<app>-rust`. |
| `--cognate-path <DIR>` | Take the `cognate` crate (the bridge's Rust side) from this path, written into `Cargo.toml` as given. Default: crates.io, at exactly the command's own version. Only apps that use the bridge depend on it. |
| `--session php` | Keep PHP's session on the `web` routes through the bridge ([`session/touch`](bridge.md#phps-session-on-the-web-routes-sessiontouch)), for an app whose other pages stay in PHP. PHP logs in and out; the generated GET pages read who is logged in. |
| `--php <8.x>` | The PHP version the PHP app runs, `8.3` to `8.6`. The generated code then does what that version does, where the versions composer.json admits differ ([Routes left to PHP](#routes-left-to-php)). |
| `--untranslated <php\|501>` | Who answers a route whose code may answer 501. Default `php`: the PHP app, through the bridge ([Routes left to PHP](#routes-left-to-php)). With `501` the generated app answers it itself, for an app that runs without PHP. |
| `--decisions <FILE>` | A `cognate.decisions/1` file: a human's answers to the report's `needs_decision` questions, each bound to the code it answers ([Decisions](#decisions---decisions)). The `decisions` object of a run's `cognate/review.json`, once approved, is such a file. |
| `--diff <FILE>` | A `cognate.diff/1` report ([diff.md](diff.md)) with this app's generated crate as the candidate. The report then says, per route, whether a recorded request ran it and what its answer proved ([Diff coverage](#diff-coverage-what-the-differential-test-judged)). |

Exit codes: `0` written, `1` failed, `2` bad arguments.

The types come from the live database, not from the PHP migrations, so the generated models
match the tables the PHP app actually runs on. Point `--database` at a database the PHP app has
migrated: production, staging, or a test database built by the app's own migrations.

### MySQL 8.4 base migrations

Use `--database mysql:app_db` with the MySQL 8.4 client in PATH. Pass the database name alone.
The catalog reader uses `DB_HOST`, `DB_PORT`, `DB_USERNAME` and `DB_PASSWORD` from the environment,
or `DB_SOCKET` for a local socket. Give it access to all tables and constraints in the source
database. It reads information_schema and writes no source rows. Saved MySQL schemas include
`mysql_collation` for each table. Column defaults are the catalog values without SQL quotes.

Both targets create InnoDB tables, their primary and secondary keys, then their foreign keys.
The migration preserves integer signedness, AUTO_INCREMENT, nullability, text lengths,
supported utf8mb4 collations, timestamp precision and referential actions. It omits Laravel's
migration history. Use a fresh database. MySQL can commit DDL even when a later statement fails.
Generated columns, mixed column collations, expression or prefix indexes, and unsupported
types such as ENUM and `FLOAT(7,3)` stop generation with a diagnostic. A JSON default is kept
when it is a literal, as in `DEFAULT ('{}')`.
A view is read but not created: MySQL keeps its text with the name of its own database, so
the schema file has the view without its text. The report names every view that was left out, and a model on a view isn't
generated.

Model queries require an `id`, an auto-incrementing integer or text, a complete supported row layout
and `utf8mb4_unicode_ci`. The other columns may be integers of any width, signed or not, with
or without an `integer` cast. An integer column with a `boolean` cast reads as PHP's `(bool)`;
without the cast it stays a number, `tinyint(1)` included. A number with a fraction, or text
that isn't a whole number a signed 64-bit integer holds, answers a named 501 before it is
written to an integer column: MySQL would round or convert it. So does a row whose BIGINT
UNSIGNED is above the signed range. A timestamp or datetime column of any name reads and
writes through its `datetime` cast, with 0 or 6 fractional digits. Without the cast PHP shows
the stored text, so each use of that column answers a named 501 and the rest of the model
works. TINYTEXT, TEXT, MEDIUMTEXT and LONGTEXT read alike, CHAR too, and text
that ends with a space answers a named 501 before it is written to a CHAR column. A text key is
looked up by the column's collation and joined by its exact text, as Eloquent does. A DATE column
with a `date` cast shows the start of its day in the application's zone; without the cast its
uses answer a named 501, as a timestamp's do.

A DECIMAL column without a cast, or with `decimal:n` where n is the column's scale, reads as
its text, trailing zeros included, and never passes through a float. A number written to one is
rounded as MySQL and the cast round it, and an answer after the write shows what PHP's model
shows. With a `float` cast it is the number that text spells. A FLOAT reads as the double its six
digits spell, as PHP's MySQL driver reads it. A number that a column read as a float doesn't
give back answers a named 501 before the write: more digits than the DECIMAL or FLOAT keeps, or
more than the fourteen PHP binds. `true` written to a number column answers one as well.

`(float) $value` and `$request->float('key')` read a text's leading number, as PHP does. After an
`update()` in a variable, the model's JSON shows a column without a cast as the request sent it
(`"7"`, `true`), on every database.

A query runs on the server with the statement and the bound values PHP would send in a session
with PHP's settings, so the server's case, accent and trailing-space rules and its ordering
apply. What it would answer otherwise is a named 501, before the action's first write:

- A number the generated code holds as a text, compared with a text column. PHP binds it as a
  number and MySQL then compares the text as numbers: `where('name', 5)` finds `5 oars`. A number
  in the query itself, one in the code or `$request->input('name')`, is bound as PHP binds it.
  Where a query compares a variable that was read from the request, a text is compared and a
  number answers 501.
- `where()` of a text column with a value a service gave, such as a field of decoded JSON, itself or
  through an array given to a method. `find()` with such a value is translated: PHP makes text of it
  where the model's key type is `string`.
- A `where()` on a JSON column.
- `get(['notes'])` of a JSON or enum column, or of a model with a connection of its own, without
  an order by the key: PHP selects these columns alone, and an index that holds them may decide
  the order of the rows.
- A write that a package makes.
- A relation that joins an integer column with a text one.

Jobs go to the app's own queue tables. The queue keeps its times in UTC: where the PHP
connection's `timezone` has daylight saving time, MySQL refuses such a time in the hour the
clocks skip, and sending a job answers 500 then.

`unique` and `exists` rules count the rows with PHP's statement and values too.

`firstOrCreate()` and `updateOrCreate()` read, then write, as PHP's do. When another request
creates the row between the two, PHP reads it again. In a transaction the action opened before,
that second read sees the older snapshot in PHP and may miss the row, and there the generated app
may answer otherwise.

Literal batches for `upsert` need complete rows, explicit positive IDs, one text column to update
and no automatic timestamps. MySQL checks every unique index for conflicts, even when the second
argument names only `id`.

#### MySQL connection settings

The generated application opens the session PHP opens. The generator reads it from the `mysql`
connection in `config/database.php`, and stops where that file leaves it to the server. The error
names the setting and says what to write.

- **No `mysql` connection in the file, or no file:** Laravel merges its own, so the generator uses
  that one. An application that calls `dontMergeFrameworkConfiguration()` has none, and stops.
- **A `mysql` connection of the app's own** replaces Laravel's as a whole. A setting it leaves out,
  or sets to `null`, isn't set in PHP:

| Setting | Left out or `null` in PHP | What the generator takes |
|---|---|---|
| `strict` | The server's own `sql_mode` | `true`. Anything else stops, `false` and an `env()` too |
| `modes` | `strict` decides | The six modes of `strict`, in any order. PHP reads it before `strict` |
| `charset` | The character set of the driver and the server | `utf8mb4`, or `env('DB_CHARSET', 'utf8mb4')` |
| `collation` | The server's collation for the character set | `utf8mb4_unicode_ci`, `utf8mb4_0900_ai_ci`, `utf8mb4_general_ci` or `utf8mb4_bin`, as a text or the default of an `env()` |
| `timezone` | The server's zone | A text or an `env()` with a text, or left out |
| `isolation_level` | The server's | Left out |
| `prefix` | None | Left out or empty |
| `engine` | The server's, for the tables PHP creates | Left out or `InnoDB` |

A model may name this connection, `protected $connection = 'mysql'`, where it is the app's default:
`config/database.php` says `'default' => 'mysql'`, or `env('DB_CONNECTION', ...)` with `mysql`,
`sqlite` or nothing as its default. In an app without tenants such a model is like any other. With
tenants it stays in the central database, by the rules of
[a model of another connection](#models). The generator takes an app for one with tenants when
anything shows it: a tenancy package in `composer.json`, `composer.lock` or on a route,
`config/tenancy.php`, a tenant's model, or `tenancy()`, `tenant()` or a class of stancl/tenancy in its
code. Code that sets another default connection while the app runs counts the same for such a
model, and so it does on PostgreSQL and SQLite. The settings of the other connections
aren't read, so a model with another name, one that `getConnectionName()` or code gives, or
`mysql` where it isn't known to be the default stays in PHP, and the report names the connection.
stancl/tenancy's central models have rules of their own.

PostgreSQL and SQLite have [settings of their own](#sqlite-and-postgresql-connection-settings).

For the generated application set `DB_CONNECTION=mysql`, `DB_DATABASE`, `DB_USERNAME`,
`DB_PASSWORD`, `DB_HOST` and `DB_PORT`, or use a MySQL `DATABASE_URL` without query options.
Generated applications use TCP. Socket overrides, custom driver options and split connections
are unsupported. The PHP connection's `timezone` may be a literal or an `env()` setting.
Without that setting every new connection uses the server default. The application clock
retains its own time zone. Laravel Rust 0.5.0 sets UTC in `db/driver/mysql.rs:78`.
The generated connection restores the PHP setting through `ConnectionConfig::initialize`
on each new connection (`db/pools.rs:345–350`).

The same rule holds in a middleware, which reads parameters and headers as text.

A view that reads a relation joined on text needs that relation loaded with `with()` or `load()`;
otherwise the page answers 501. PHP looks up each row by the column's collation there, and the
generated app would match the rows by their exact text.

The isolated [.github/scripts/test-mysql.sh](../.github/scripts/test-mysql.sh) test runs in
CI for each target. It needs a MySQL 8.4 installation at `MYSQL_BASEDIR` and a short, writable
`MYSQL_TEST_ROOT` path. [install-mysql.sh](../.github/scripts/install-mysql.sh) puts MySQL's own
8.4.13 archive, checked by its checksum, in a directory. `MYSQL_TEST_TARGETS=rust` or `go` tests one
target; the default is both.
[test-mysql-types.sh](../.github/scripts/test-mysql-types.sh) runs in CI too. It installs Laravel,
sends the same requests to PHP and to each target over the applications in
[.github/mysql-types](../.github/mysql-types), and compares the answers and the rows.
test-mysql.sh starts its own server, builds both generated applications, runs migrations twice and
compares catalog records. It also checks simultaneous and replacement connections,
HTTP responses, affected-row counts and stored values.

## Output

```text
<out>/
  Cargo.toml                laravel-rust = "=0.5.0", the driver feature from the schema
  build.rs, .env.example, .gitignore
  database/migrations/0001_01_01_000000_cognate_base_schema.rs
  src/
    main.rs, lib.rs, app.rs, testing.rs
    replay.rs               the differential test's replay shim (inert outside a replay copy)
    clock.rs                the generated code's clock: the request's frozen time in a replay,
                            the system clock otherwise; PHP's date formats; `app.timezone`
    php.rs                  PHP's semantics on array values and between PHP's and the columns'
                            types (`in_array`, `empty`, `(int)`, `??`, `+`, `strict_types`, ...)
    app_code.rs             the app's own methods the handlers call (controller helpers, models'
                            static methods and scopes, services that use Eloquent), translated
    errors.rs               PHP's exceptions, and the app's `withExceptions` render callbacks
    queueing.rs             PHP's rules for a job a translated body dispatches, and the app's
                            `config/queue.php` connections (when a body dispatches one)
    php_routes.rs           PHP's route list and the routes left to PHP, asked before the app's own
                            router (when there are any)
    bridge.rs               the bridge provider, the forwarded routes (http_forward) and the
                            tenant's resolution (tenant_context), when the app uses the bridge
    models/                 one #[model] per PHP model, enums.rs for backed-enum casts
    config/                 one Section per app config file (constants as associated consts)
    routes/                 web.rs, api.rs, plain.rs: every route of route:list
    http/handlers/          one module per controller (closures in closures.rs);
                            dispatch.rs: route dispatchers; health.rs: Laravel's /up page;
                            route_redirects.rs: `Route::redirect()` routes; storage.rs: served disks
    http/middleware/        the app's own middleware: translated from handle(), or a stand-in
                            that answers 501; mod.rs: PHP's request accessors and attributes
    http/inputs/            the rules of inline validate() calls
    jobs/                   one #[job] per queued job (app/Jobs)
    console/                one #[command] per console command (app/Console/Commands)
    policies/               one #[policy] per policy (app/Policies)
    views.rs                MiniJinja filters that print like PHP (only with converted views)
    services/               the app's own classes (value objects, engines, ...), one module per
                            PHP namespace, over php_rt.rs (PHP's value semantics)
    bin/cognate_services.rs  the services' equivalence driver (with services)
    lang/                   localization (only with language files or translation calls):
                            mod.rs: the Locale extractor, set_locale, the locale settings;
                            translator.rs: Laravel's Translator rules; lines.rs: the lines
  resources/views/          Blade views converted to MiniJinja (.html), the ones handlers render
  resources/errors/         Laravel's error views (errors::404, ...) and the app's overrides,
                            converted: the `errors` view namespace. Both directories are read at
                            run time: they go to the server with the program
  cognate/
    report.json             cognate.generate/2 (below)
    review.json             what the generator can't prove from the code, with the evidence, a
                            proposed decision and a fix for the code owner (when there is any)
    schema.json             cognate.db-schema/1: the schema the run read
    cognate-diff.toml        `cargo cognate diff --config` for this app as the candidate
    forward-guard.json      the headers, uploads and raw bodies PHP's routes read, which the check in
                            front of PHP lets through (when php-facts has them); built into the app
    php/cognate-bridge.php   the keys the PHP app's config/cognate-bridge.php needs (bridge apps)
    service-driver.php      the PHP side of the services' equivalence test (with services)
```

Every generated file starts with a header that says it was generated; regenerating overwrites
it. The crate builds on its own (`[workspace]` of its own), and `cargo check` passes on it.
[What a server needs](getting-started.md#put-it-on-a-server) next to the program.

## Layers: facts, IR, target

The generator has three layers, so that a new Laravel Rust release changes only one of them:

1. **Facts** (`facts.rs`, `php.rs`, `schema.rs`): php-facts, the audit, the schema, and the
   PHP sources parsed with [mago-syntax](https://crates.io/crates/mago-syntax), the same parser
   the auditor uses. A file the parser can't read in full (a syntax error, syntax newer than the
   parser, nesting past its limit of 512 levels) isn't translated from what is left of it
   (`unparsed.rs`). If the file is a controller that no other file names, its routes answer 501.
   Any other file under `app/`, `Modules/`, `bootstrap/`, `config/`, `lang/`, `routes/` or the
   app's PSR-4 directories, or among the framework's default config files, can change what the
   rest of the app does, so every route the generated app answers itself is a 501 and nothing
   counts as complete. The report names the file, the line and the parser's first error. A
   file in the test directory of the app or a module, in `vendor` or in `node_modules` counts
   only if running code names what it declares; otherwise nothing is read from it. Blade
   templates are checked one expression at a time.
2. **Decisions** (`models.rs`, `config.rs`, `routes.rs`, `inputs.rs`, `body.rs`) into an
   intermediate representation (`ir.rs`, the body IR in `body.rs`, the services tree in `php_ir.rs` and the `withExceptions`
   callbacks' tree in `error_ir.rs`). It says what the app
   has (a belongs-to relation, an env-backed setting, a JSON response with status 201), never
   how a Laravel Rust release spells it.
3. **Target** (`target/laravel_rust.rs`, `target/app_code.rs` and
   `templates/laravel-rust/`). The Rust generator pins `laravel-rust` to `=0.5.0`.
   The target ID stays `laravel-rust` when the framework release changes.

The layers are separate in the library too: `cognate_gen::load` reads the inputs,
`cognate_gen::analyze` runs the decisions into an `Analysis` (the `ir::App`, the report and the
review list, none of which depends on a target), and `cognate_gen::render` writes an analysis with
any `target::Target`, the report naming that target. `generate` is `render(analyze(..))` with this
version's target, so another target, in this crate or in another one, renders the same analysis.

Both commands' `generate`, and `cognate_gen::generate`, work on a thread of their own with a
256 MiB stack, so how deep the app's PHP nests doesn't depend on the caller's stack. `load`,
`analyze` and `render`, called one by one, run on the caller's.

The IR names what the app's code is, never how a target spells it. The application services and
the handlers' islands are a typed tree of PHP-level operations (`php_ir`): expressions with the
type the translator decided, statements, function bodies, and the classes as items (structs with
their fields and constants, constructors and methods with typed parameters and bodies,
interfaces with the classes that implement them, enums with their cases, the container
singletons the service providers fill). A node says what PHP does: a copy of a value read from a
variable (`Owned`), an object into an interface slot (`Upcast`), PHP's `strict_types` check of an
untyped value (`FromValue`), PHP's truthiness (`Truthy`), a runtime function by a stable name
(`Rt { f: RtFn::StrRepeat, .. }`, with `RtFn::throws`). Every class a node names carries its
kind, module and identifier (`php_ir::ClassRef`), so a tree prints anywhere. The handler rules'
IR names the services and the runtime's objects the same way (`body::Ty::Obj(class, ObjTy)`: a
service's class, an interface's object, an enum's case, an HTTP response, a file), an app
exception that translated code throws by its classes, message and properties
(`exceptions::ExcNew`), and a job's or command's `$this->x` by what it is (`ThisProp`). The app's
`withExceptions` callbacks are a tree of their own (`error_ir`): the render callbacks'
statements (no answer, a JSON answer, `if`, an assignment, a destructuring `match (true)`) and
expressions over the values a callback handles (integers, text, booleans, arrays, null), with
the conversions spelled out (an array element, PHP's truthiness of text). The Rust target prints
the trees (`target/services.rs`, `target/errors.rs`). Another target prints the same
trees over its own runtime. `cognate/php/cognate-bridge.php`, which the PHP side of the bridge
reads, uses each target's bridge configuration. An adapter call found during analysis can
appear in the Rust application even when the Go target cannot translate its caller.

### Upgrading to Laravel Rust 0.5.0

Regenerate the app and its `Cargo.lock` together. Generated code needs no edits. In code you
added yourself, follow Laravel Rust's own
[upgrade guide](https://github.com/laravel/rust-framework/blob/0.x/docs/upgrade.md).

- **Lost connections.** A query outside a transaction runs once more on a new connection, as in
  PHP. A write can then apply twice. See
  [Lost database connections](#lost-database-connections).
- **Rate limits.** A throttled route now answers `501`. See [Routes](#routes).
- **Language files.** Laravel Rust now reads `lang/*.json` under `APP_BASE_PATH` when it starts
  and uses those lines for its own messages. The generated app has its translations compiled in
  and ships no `lang` directory. Don't point `APP_BASE_PATH` at the PHP app: PHP's JSON lines
  could change validation messages, and a value that isn't text stops the app at startup.

### Upgrading to Laravel Rust 0.4.0

Regenerate the app and its report together. In `cognate.generate/2`, use `target.id` to
identify the target and `target.version` to check the framework release. The
[report](#the-report-cognategenerate2) records the `cognate-gen` release in `generator.version`.

Rust callers can use `cognate_gen::target::laravel_rust::LaravelRust` or
`cognate_gen::target::default_target()`. The old
`cognate_gen::target::laravel_rust_0_1::LaravelRust01` path temporarily aliases the same
type and constructor. The [Go target](go.md#how-the-go-target-uses-cognate) also keeps its old imports.

Import `cognate_gen::target::Target` and call `target.version()` on either target.
Custom targets still implement `laravel_rust()`, which the default `version()` calls.
For a Rust report value, prefer `report.target.version()`. The legacy Rust field
`report.target.laravel_rust` remains available during the transition.

Before switching traffic, check [request validation](#validated-inputs),
[session IDs](compat.md#sessions), [bridge registration](#the-bridge-http_forward) and
[model JSON](#floating-point-values) against the PHP app. References to earlier framework
versions below identify the source used to establish a particular behavior.

## Statuses and gap classes

Every unit in the report has one status:

| Status | Meaning |
|---|---|
| `generated` | Generated in full. Still a candidate until the differential test passes it. |
| `forwarded` | A route PHP answers: the generated app sends the request to the PHP app whole. Nothing of it is translated. |
| `partial` | Some code is missing or stubbed, or the code runs with a [known difference](#postgresql-errors-caught-inside-a-transaction). Check `reasons` and any `gaps`. |
| `kept-in-PHP` | Not generated. Only for units with no Laravel Rust target at all (for example a URI Laravel Rust can't register). |
| `needs_decision` | Generated in a form that denies, until a human answers the question in `needs_decision`. |

Every gap carries a class. The first three are the only acceptable reasons to call something
"can't be generated", and each must come with evidence:

| Class | Meaning | Evidence |
|---|---|---|
| `no_equivalent` | (a) The target framework has no counterpart. | The source file or doc that was checked. |
| `third_party` | (b) A third-party package with no Rust counterpart (Filament, Livewire, Horizon, stancl/tenancy, ...). It isn't ported: the package keeps running in PHP and the Rust app reaches it through the bridge. | The package, and a `bridge` strategy (below). |
| `dynamic` | (c) A dynamic PHP feature: variable functions and properties, `eval`, `compact`/`extract`, ... | The construct, its source text and `file:line`. |
| `not_yet` | The generator doesn't cover it yet. This is the generator's own gap, to be closed. | What is missing. |

**Dynamic PHP is reported wherever translation stopped.** A body translator stops at its first
gap, so a construct after that point would never be reported. A separate pass (`dynamic.rs`)
reads the whole PHP of each unit from mago-syntax's tree and reports every dynamic construct in
it as a `dynamic` gap, with `file:line` and the source text as evidence. A handler's PHP is its
method or closure plus the methods of its class it calls on `$this`, `self` or `static`; a
middleware's, job's, command's, policy's or service's is its whole class. Vendor code isn't
read. The constructs:

- `require`, `require_once`, `include`, `include_once` with a computed path (literal strings,
  `__DIR__` and `.` between them are not dynamic);
- `eval`;
- variable functions (`$f()`, `($this->callback)()`), except a middleware's
  `handle($request, Closure $next)` calling `$next` (the pipeline, not dynamic code);
- variable methods, properties, static calls, static properties and class constants
  (`$o->$m()`, `$o->{$m}()`, `$class::make()`, `Foo::{$c}`), and `new $class`;
- variable variables (`$$name`, `${expr}`);
- `compact()`, `extract()`, `call_user_func()`, `call_user_func_array()`. `view('page', compact('a', 'b'))`
  names its variables in the source: it is a gap only of a unit that isn't translated in full.

When the translator already wrote a gap for the same statement, the precise gap replaces it; a
unit that was `generated` and gets a `dynamic` gap becomes `partial`.

Every `third_party` construct carries a machine-readable `bridge` strategy. A construct the
generated code already reaches through the bridge isn't a gap: it is listed under the unit's
`bridged` (strategy, construct, location, and what the code does). The ones it doesn't reach
yet stay `third_party` gaps. The report counts both in `bridge`: `wired` and `unwired` by
strategy, and every construct by strategy and package:

| `bridge` | Meaning | Examples |
|---|---|---|
| `adapter_call` | The body calls the package's API: a bridge call in the middle of Rust code, which goes on with the answer. | medialibrary's `addMedia`, `tenancy()->end()` |
| `http_forward` | The package owns the route or its middleware: the whole request goes to PHP and its response comes back. | Filament pages, Livewire, the Horizon dashboard, Scramble, Boost |
| `tenant_context` | The package decides the tenant: PHP resolves it, and the Rust app's own queries and later bridge calls run in that tenant's context. | stancl/tenancy's `tenancy()->initialize()`, `$tenant->run()`, `InitializeTenancyBy*` middleware |

What the generated code wires so far: `http_forward` in full
([below](#the-bridge-http_forward)); `tenant_context` where the app's own middleware starts the
tenant and its body is translated ([below](#the-bridge-tenant_context)), including a middleware
that finds the tenant through one of the app's own services (a signed launch token, say);
`adapter_call` for a package method called on a model in a handler, when no route of the handler
has a session ([below](#the-bridge-adapter_call)). The other `adapter_call` constructs stay gaps
until the body around them is translated.

## Models

One `#[model]` struct per PHP model:

- **Fields** from the live table, in column order. Nullable columns are `Option<T>`; columns with
  a database default get `#[default]`; a single-column key other than `id` gets `#[key]`.
- **Types**: PostgreSQL `bigint` → `i64`, `integer` → `i32`, `smallint` → `i16`, `boolean` →
  `bool`, `numeric` → `Decimal`, text types → `String`, `uuid` → `Uuid`, `json`/`jsonb` →
  `String`, or a JSON value under an `array` or `json` cast; timestamps → `crate::clock::DbTime` (see [The clock](#the-clock)), `date`
  → `Date`, `time` → `Time`, `bytea` → `Vec<u8>`, `inet` → `IpAddr`. SQLite by declared type.
  The types are the migrated database's, never read from the migrations' source. A column with
  no mapping (arrays, user-defined types) is left out and listed, and so is a column
  `model:show` reports that the database read doesn't have (its migration failed).
- **`timestamp with time zone`** (PostgreSQL) maps only in an app whose `config('app.timezone')`
  is a fixed `'UTC'` literal. Elsewhere, an `env('APP_TIMEZONE', ..)` included, the model leaves
  it out with a gap naming the column type: PHP writes the app zone's wall clock to it and reads
  it back with the connection's offset, which the generated code doesn't keep yet.
- **Time and `date` columns without a date cast**: PHP holds such an attribute as the text it was
  given or the database stored, and shows that text; the generated field holds a point in time
  (or a day). So every use of its value is a 501 naming the column: a read, the model's JSON (with
  a left-out column's `$hidden` exemption), `pluck()`, `get()` of columns, a view's read.
  Comparing it with `null` isn't a use. Text written to such a column, or compared with it in a
  query, goes through `crate::php::uncast_time_text` (Go: `php.UncastTimeText`). It binds exactly
  `Y-m-d H:i:s` text naming a real second the app's zone has, a wall time a DST fold repeats
  included, and only on the column types php/tests/fixtures/time-writes.json proves PHP's bytes
  for: SQLite `datetime` and PostgreSQL `timestamp(0) without time zone` (Laravel 13 and 12 on
  PHP 8.4 and 8.3 store the same text). Any other text answers 501 at run time (a
  [run-time guard](#run-time-guards)), a wall time in a DST gap included. Another column type is a
  501 at generation time naming the type, and so is
  any write to a `date` column.
- **Cast status**: a time column whose status the generator can't establish is a 501 at
  generation time naming why. That covers a cast other than `datetime`/`immutable_datetime`
  (`timestamp`, `date` on a time column, a class), a cast only the source declares, an accessor
  or mutator on the key column, a set mutator an app parent or trait declares, the model's own
  `$dateFormat`, and a class the model is built from outside the app. A column whose accessor or
  mutator `model:show` reports, or the model's own source declares, is left out before its cast
  is looked at (**Accessors and mutators** below). A column `model:show` didn't report (none of
  the model's, or this one missing) takes the model's own literal `datetime` cast, or the
  timestamps Eloquent adds, only when nothing else can change it: no set mutator, `$dateFormat`,
  `mergeCasts()` or computed `casts()` in the model's own classes, and no class outside the app.
  Its type is still the migrated database's, and a `timestamp with time zone` column outside a
  fixed-UTC app is left out before its cast is looked at.
- **Left-out columns and JSON**: a model's JSON is the struct's, so it lacks a column the model
  leaves out. Every model a statement makes JSON (a returned value, `response()->json()`, a
  view's data, an array literal's items, `json_encode()`), and every model of a relation loaded
  onto it, is checked: a left-out column makes the statement a 501 naming the table, the column
  and why it is left out. The loads count as known for a query (its `with()`, none without one)
  and a variable such a query gave; for any other value every model reachable through relations
  is checked. The exception is a column PHP's JSON doesn't show either (`$hidden`,
  or outside `$visible`, as `model:show` reports it), and only when nothing in the app's own PHP
  (its PSR-4 directories, `routes/`, `bootstrap/`, `resources/views/`) calls `makeVisible()`,
  `makeHidden()`, `setVisible()`, `setHidden()`, `append()`, `setAppends()`, their `merge..` and
  `..If` forms, or a method the source doesn't name, and no parent or trait of the model is
  outside the app. On the model's own class, parents and traits, a call on `$this` counts too.
  A read or a write of a left-out column is a 501 naming why.
- **Casts** from `model:show` refine the column type: `boolean` on a SQLite integer → `bool`,
  `datetime` → `Timestamp`, `array`/`json` → a JSON value (`crate::php::PhpJson`: read as PHP's
  arrays are, an empty object as `[]`, and written with `json_encode()`'s bytes), `hashed` → `PasswordHash`
  (always `#[serde(skip)]`), a PHP string-backed enum → a generated Rust enum (`#[derive(Enum)]`,
  one variant per case, `#[serde(rename)]` to the stored value). A cast the generator doesn't
  model exactly on the column's type (`object`, `collection`, Eloquent's `AsArrayObject` and
  `AsCollection`, a date cast with a format, `json:unicode`, an integer-backed enum, a custom cast class, `string` on an integer column, ...) leaves the
  column out, the gap naming the cast and the column type; the column never keeps its bare type
  under a cast PHP applies. `encrypted` casts are kept as stored text and left out of JSON:
  a statement that writes the model as JSON, or one with a relation to it, answers 501 unless
  `$hidden` keeps the column out of PHP's JSON too. A `json`/`jsonb` column without a cast is the text the
  database returns, as in PHP; writing anything but text or null to it answers 501.
- **Casts model:show didn't confirm.** `model:show` lists no attributes for a table it can't
  read (a tenant's), and may miss a column. A column it didn't list takes the cast the model's
  own source proves, when the generator models that cast exactly on the column's type, as if
  `model:show` had confirmed it: an integer cast on an integer column, `string` on text,
  `boolean` on `boolean`, a float cast on a float column, `datetime` on a timestamp, `date` on a
  date, `decimal:N` on a numeric column of scale N, `array` or `json` on a JSON column, and a
  security cast on text
  (`encrypted`, `encrypted:*`, `hashed`, Eloquent's `AsEncrypted*` classes), which is then
  translated or answers 501 as a confirmed one. The source proves the
  cast set when the model extends Eloquent's `Model`, `Foundation\Auth\User` or `Pivot`
  directly, uses only `SoftDeletes`, `HasFactory`, `Notifiable` and Sanctum's `HasApiTokens`
  (4.0.0 to 4.5.0; full names), declares
  `casts()` and `$casts` as literal arrays, never calls `mergeCasts()` or writes
  `$this->casts`, overrides none of the methods that build the set (`getCasts()`,
  `getKeyType()`, `usesTimestamps()`, ...) and gives `$primaryKey`, `$keyType`, `$incrementing`,
  `$timestamps`, `CREATED_AT`, `UPDATED_AT` and `DELETED_AT` as literals. A PHP attribute on
  the model, one of its methods, properties or parameters, or a parent or a trait of the app's
  own, is read default-deny: on the model's own class, Laravel 13's `#[Hidden]`, `#[Visible]`
  and `#[Appends]` with literal names are read as `$hidden`, `$visible` and `$appends` are
  (merged as Eloquent merges them), `#[Fillable]`, `#[Guarded]` and `#[Unguarded]` set only
  what mass assignment reads and change neither the casts nor the visibility, and
  `#[ObservedBy]` is read with the model's events, and `#[Scope]` on a protected method names a
  local scope; PHP's `#[\Override]` changes nothing anywhere. Any other attribute keeps the
  model in PHP, the reason naming the attribute's full name and where it stands: `#[Connection]`, `#[RouteKey]`, `#[Touches]`, `#[ScopedBy]`,
  `#[UseEloquentBuilder]`, `#[CollectedBy]`, `#[WithoutIncrementing]`, `#[WithoutTimestamps]`,
  `#[DateFormat]`, `#[UsePolicy]`, `#[UseFactory]`, `#[UseResource]`,
  `#[Boot]` / `#[Initialize]` methods, an attribute of the app's own or a package's, any other
  attribute on a method, a property or a parameter, and `#[Table]` unless it names only the
  table model:show reports. `#[Refreshes]` is one of them, and so is a `$refreshes` that isn't
  empty (Laravel 13.33), on the model, a parent or a trait: Eloquent reads those columns again
  after every save. Exact support comes per attribute. A `#[Table]` naming that table
  still makes the cast set not provable, as a hooked property and a method named
  `initialize..` do. The set is then
  Laravel's: the incrementing key's `$keyType`, `datetime` for the timestamps and for
  `SoftDeletes`' column, then `$casts`, then `casts()`. Any other column model:show didn't list
  is left out, the gap naming the cast and the column type, or why the cast set isn't provable
  (a parent, a trait, `mergeCasts()`, computed casts, an attribute); it never keeps its bare
  column type. A
  column model:show lists without the cast the model's own source declares is left out too,
  the gap naming both sides. A model that leaves out its key column stays in PHP (a Laravel
  Rust model needs a key), and so does one that leaves out its table's `id` column beside
  another key (the generated code reads a model's `id`); code that uses either answers 501
  naming why. A relation keyed on a column its model leaves out (a belongs-to's foreign or
  owner key, a has-one's or has-many's foreign or local key, a morph relation's `*_type` or
  `*_id`) isn't generated, the model's gap naming the relation, the column and why; its reads
  and eager loads answer 501. A belongs-to-many keys its rows on the pivot table and on both
  models' keys, and a model leaving out its key stays in PHP; has-one-through and
  has-many-through are a gap of their own. Leaving a column out fails closed wherever it is
  used: `$model->col` and `$model->getAttribute('col')` answer 501, as does a write that
  Eloquent stamps a left-out `created_at` (an insert) or `updated_at` (every write) on, and a
  view that reads a property named like a column a model of its data, or one their relations
  reach, leaves out. A write whose keys aren't known (an array that is neither literal nor
  [validated](#writes-of-a-validated-array)) answers 501 already, whatever the model leaves out.
- **Hidden** attributes (`$hidden`, or outside `$visible`) get `#[serde(skip)]`. For a column
  `model:show` didn't list, the model's own `$hidden` and `$visible` decide, with the names
  its `#[Hidden]` and `#[Visible]` add, when its source proves them: both literal arrays of
  names, no method writing `$this->hidden` or `$this->visible`, and no attribute or hooked
  property that makes the cast set not provable. Otherwise the column is left out, the gap
  naming why its visibility isn't provable.
- **Accessors and mutators** aren't translated into models. A column with one
  (`get…Attribute()`, `set…Attribute()` or a method returning `Attribute`, as `model:show`
  reports it or, for a model it reported no attributes for, as the model's own source declares
  it) is left out with a gap, so its JSON, a read and a write answer 501 as for any left-out
  column; the model's key column is kept. An appended attribute (`$appends` or `#[Appends]`,
  from `model:show` or the model's source) and an accessor on no column are gaps on the model.
- **JSON beyond the columns**: PHP's JSON of a model also shows its appended attributes, goes
  through the model's own `serializeDate()`, `toArray()`, `toJson()`, `jsonSerialize()`,
  `attributesToArray()`, `relationsToArray()`, `getArrayable…()`, `getHidden()` or
  `getVisible()` when the model, a parent or a trait in the app declares one, shows what an
  override of another of Eloquent's visibility methods (`setHidden()`, `makeVisible()`, their
  `..If` and `merge..` forms) lets it show, and shows what the
  model's own code hides or makes visible (a `makeHidden()` in `booted()`). A statement that
  makes such a model JSON answers 501 naming the attribute, the method or the call. A call that
  changes at run time what one model shows (`makeHidden()`, `makeVisible()`, `setHidden()`,
  `setVisible()`, `append()`, their `..If` and `merge..` forms) is a gap where it is made, and is
  never taken for a package's method.
- **Relations** from `model:show`, with their arguments read from the relation method's
  `return $this->belongsTo(...)`: `belongs_to`, `has_one` (always `Option`), `has_many`,
  `belongs_to_many`, `morph_to`, `morph_many`, `morph_one`. A `belongs_to` is an `Option`, and so
  is the field of its key column, unless the column is NOT NULL and a foreign key of the
  database guarantees the row: PHP answers `null` for a row that isn't there. A model with
  `SoftDeletes` and, on MySQL, a key that isn't a whole number have no such guarantee. Key arguments are written only when
  they differ from Laravel Rust's conventions, and they name Rust fields. The arguments
  are bound to Eloquent's parameters by place or by name, and a key that isn't given is
  Eloquent's default, from the models' own `$primaryKey`. A relation is checked against the
  schema (its key columns, its pivot table and the pivot's two columns) and left out with a gap
  if it doesn't fit, or if PHP joins on a key that can't be read or generated: a computed or
  unpacked argument, a helper of the app's instead of Eloquent's own method, a `parentKey` or
  `relatedKey` other than the models' own keys, a morph's custom columns. What reads it answers
  501. So does what reads a relation called
  `crate()`, `self()` or `super()` in the Rust target: Laravel Rust names the JSON key after the
  field, and Rust has no field of that name. Filtered relations (`->where()` on the relation) and `*Through` relations aren't generated yet.
- **Morphs**: the parents of a `morph_to` are the models whose `morphMany`/`morphOne` point at
  it. They become a `#[morph]` enum, the `*_type` column becomes `MorphType<Enum>`, and every
  model's `morph` name is its alias in the app's morph map (`Relation::morphMap`/
  `enforceMorphMap` in the app's providers) or, without one, its PHP class name, which is what
  PHP stores. When the child can't hold the morph (its columns aren't there, a column already
  has the relation's name, the key types differ, its own `morphTo()` isn't modelled), neither
  side is generated.
- **Composite keys**: a model whose table has no single-column primary key and no `id` column
  stays in PHP; neither target has a model without one key column.
- **Soft deletes** and **tenancy**: noted on the struct. Laravel Rust has no query-level soft
  delete, so the generated code adds the condition to each query ([Soft deletes](#soft-deletes)).
  stancl/tenancy has no counterpart.
- **A query inside one that names its connection** (`Quay::on('pgsql')->where('id',
  Barge::query()->count())`, or a model on stancl/tenancy's central connection) is a gap,
  `query inside one on a named connection`: PHP reads the inner rows on the current connection
  first, and the generated query would read them on the named one. So is a call of one of the app's
  functions there, unless its body shows that it uses no database. Read the value into a variable
  before the query, and it is translated.
  On MySQL the observers of such a model, which `firstOrCreate()`, `updateOrCreate()` and the
  `save()` of a model `firstOrNew()` gave run, are translated: as in PHP a row they write without a connection of
  its own goes to the one that was current, the tenant's database inside a tenant, and only a
  transaction of that one takes it back. One that sends a job, may start or end a tenant or runs a
  method of the app's services that isn't translated with all it calls, or that calls an interface's
  method, stays the same gap, and so does one with a query when the write names its connection
  with `on()` or the model has another one than the central connection. A known limit: on
  PostgreSQL an observer with a query is still this gap, and what writes such a model there answers
  501.
- **A query on another connection** than the ones the generated application sets up is a gap in both
  targets, `query on a connection the generated application doesn't set up`. It sets up PHP's default
  connection, under the name `config/database.php` gives it, which is stancl/tenancy's central one
  too, and a tenant's own where the tenant starts. A second connection, one to the same database
  under another name included, needs PHP: `Quay::on('reporting')`, a model with `protected $connection
  = 'reporting'`, a relation to it, a route binding, a login, a job property and an `exists` or
  `unique` rule of it. The action answers 501 before it writes, on the default connection too, and
  so do the jobs, commands, observers and services with such a query. A connection a setting names is
  one of them, but for `config('tenancy.database.central_connection')` where the config files give it
  the default connection's name or read both from one variable. An ability of a policy with one
  denies, as every ability that isn't translated does.
- **A model of a named connection** keeps it in PHP: what `Quay::on('pgsql')` finds or makes is
  saved, deleted, read again and followed to its relations there, whatever the current connection
  is. The generated model has no connection, so the query runs on the named one, and so does the
  `save()` of what its `firstOrNew()` gave; the columns can be read and answered. `create()` there
  and every other use (`save()`, `update()`, `delete()`, `increment()`, `refresh()`, a relation, the
  model given to a function, a job, an event, a view or a resource) is a gap, `use of a model read on
  a named connection`, before the action writes. A model with a connection of its own (`protected
  $connection = 'pgsql'`, `getConnectionName()`, stancl/tenancy's central models, with or
  without a tenant) is the same: its queries name the connection, `on()` changes it only where
  `$connection` gives it, and a `belongsTo`, `hasOne` or `hasMany` between two models of the same
  connection is read there. Its other relations, its `create()` and `save()`, a route binding, a login,
  a job property and an `exists` or `unique` rule of it answer 501. Where `config/database.php`
  names that connection as the default without `env()` and the app has no tenants, it is the
  default one, and nothing changes. On MySQL that holds for `$connection = 'mysql'` with `env()`
  too, and a model with any other connection than that one and the central one stays in PHP
  ([MySQL connection settings](#mysql-connection-settings)).
- **A tenant's attributes** (stancl/tenancy's tenant model, or an app model with its
  `VirtualColumn` or `HasDataColumn`): PHP spreads the row's `data` column over the attributes, so
  the generated model keeps only `id`, where `getCustomColumns()` is the package's own or a literal
  list that names it. A handler that reads another attribute, or writes such a model, isn't
  generated. One difference stays: in a row whose `data` holds an `id` key, PHP takes the model's
  `id` from `data` and the generated code from the `id` column. The package doesn't write that key
  while `id` is in the list, so it happens only to a row written by hand, or before the list named
  `id`.
- **The user model** (config/auth.php's `users` provider, `App\Models\User` by default) with a
  non-null hashed `password` and a text `remember_token` it keeps derives `Authenticatable`,
  its `remember_token` becomes `RememberToken`, and `src/app.rs` registers the session guard
  with it (`with_auth`), which `Authenticate` needs. The derive requires both fields
  (laravel-rust-http-macros 0.1.5): a user model without them, one PHP keeps, or none at all
  leaves the app with no session guard, and every route that runs `auth`, `guest` or
  `verified` answers 501 naming why.

## PHP attributes outside models

An attribute (`#[..]`) changes what PHP does only through whoever reads it: the container
(`#[Singleton]`, `#[Scoped]`, `#[Config]`, `#[Give]`, ...), the queue (`#[Tries]`, `#[Backoff]`,
`#[Timeout]`, ...), the console (`#[Description]`, `#[Signature]`, ...), the router (a
controller's `#[Middleware]`, `#[Authorize]`), a package or the app's own code. Outside models
(whose attributes the model rules read, above) the generator reads none of them, so it reads
them default-deny: an attribute on a class it translates, on the class, a method, a parameter, a
property or a closure in a method's body (an app parent's and an app trait's included), stops
that class, and the gap (`attribute the generator doesn't read`) names the attribute where it
stands. PHP's `#[\Override]` is the one attribute allowed: it only asks PHP to check, when it
compiles the class, that a parent or an interface declares the method. Each kind of class fails
closed the way it does for any construct it doesn't translate:

- a controller: each of its handlers answers 501 (an attribute anywhere in the controller stops
  all of them); a route's closure: its handler answers 501;
- a middleware: the routes that run it answer 501;
- a job or a command: its `handle()` fails, and the code that sends the job answers 501 before it
  writes; a policy: its abilities deny;
- a service: its methods fail with `Cognate\NotTranslated`, and a call of one is a call of an
  untranslated method; an app class's method called as a function (`src/app_code.rs`) isn't
  translated, nor is a value object that holds models;
- an event or one of its listeners: the dispatch isn't translated; an observer: the writes of
  its model aren't.

A controller's `#[Middleware]` and `#[Authorize]` are denied like any other: reading them from
route:list (which may already list them) isn't proven yet. Attributes on class constants and on
enum cases aren't read by the parser, nor are an exception class's or a seeder's.

## The base migration

> **Never run `migrate:fresh` on the database PHP uses.** The command is Laravel Rust's and Laravel Go's own.
> It drops every table and view of the database, whoever made them, and `--force` skips its question. A
> generated app refuses it where `migrations` has a row for a migration the app doesn't have (PHP's), or where
> the base schema's tables are there and the base migration never ran. It can't tell on a database whose tables
> were made without PHP's migrations, once `migrate` has run there. An app generated by 0.1.0-beta.1 never refuses it. PHP's own `migrate:fresh` and `db:wipe` drop
> the generated app's tables too.

**On the database PHP uses, run one command, `<app> migrate --force`.** It adds what the app lacks and leaves
PHP's tables as they are:

| Tables of the base schema that are there | What the base migration does |
|---|---|
| all | nothing: it says so, and is recorded as run |
| none | creates them |
| some | stops, names the ones there and the ones missing, and creates nothing |

Then the migrations of [the queue's tables](#the-database-queue) and of [the app's own sessions and
cache](#the-apps-own-sessions-and-cache) run, in an app that has them. PHP's tables are
found by name; their columns aren't compared.

Both apps record their migrations in the same `migrations` table, each skipping the names it doesn't know. PHP's
`migrate` and `migrate:status` go on as before. Right after the generated app's `migrate`, though, the last batch is
the app's: PHP's `migrate:rollback` finds no file for it, says "Migration not found" and undoes nothing. Name
PHP's batch (`php artisan migrate:rollback --batch=<n>`). The generated app has no command that rolls back:
Laravel Rust and Laravel Go have no down migrations.

One migration, `0001_01_01_000000_cognate_base_schema.rs`, from the live schema, not from the PHP
migration history: every table of the default schema with its columns, primary keys, unique
and plain indexes, then the foreign keys in a second pass (so the order of tables doesn't
matter), then the views. A column the schema builder can't express is added with raw SQL in the
same transaction. Left out, and listed: Laravel's own `migrations` table, tables in other
PostgreSQL schemas (tenant schemas), expression or partial indexes, and the queue's, sessions' and cache's
tables of an app generated before.

## Configuration

Each app config file (`config/<name>.php` that isn't Laravel's own and doesn't belong to a
package) becomes a `Section` in `src/config/<name>.rs`, one field per `env()` leaf, named after
its config key path (`billing.stripe.key` → `stripe_key`):

| PHP | Rust field |
|---|---|
| `env('X')`, `env('X', null)` | `Option<String>` |
| `env('X', 'text')` | `String`, `default = "text"` |
| `env('X', 40)`, `(int) env('X', 40)`, `intval(...)` | `i64`, `default = 40` |
| `env('X', false)`, `(bool) env(...)`, `filter_var(env(...), FILTER_VALIDATE_BOOL)` | `bool` |
| `explode(',', env('X', ''))` | `Vec<String>`, `separator = ","` |

PHP casts a missing variable to `0`, `false` or `""`; the defaults follow that. A setting PHP
writes as a constant becomes an associated constant of the section (`'module_key' => 'shop'` →
`pub const MODULE_KEY: &'static str`, `'levels' => [10, 20]` → `&'static [i64]`; a list of ints
and floats is `f64`); a section with only constants is a plain struct. Computed values and
constants that aren't scalars or lists of one kind of scalar are listed, not generated. Laravel's own config files (`app`, `database`,
`session`, ...) are `partial`: Laravel Rust reads those settings into its built-in sections from
its own environment variables, whose names don't always match PHP's. `config/cors.php` is applied
([Routes](#routes), "The settings of Laravel's middleware"). Package config files
(`horizon`, `tenancy`, ...) are `kept-in-PHP`.

One difference to keep in mind: PHP's `env()` turns the strings `true`, `false`, `null` and
`empty` into values; Laravel Rust reads the variable as written.

## Routes

**Every route in `route:list` becomes a Laravel Rust route**, in the file of its middleware
group (`web`, `api`, or neither), with its methods, URI, domain, name (as a comment: Laravel
Rust identifies routes by handler) and middleware chain:

- `GET|HEAD` → `route.get`, every method → `route.any`, other sets → `route.on(&[...])`. `QUERY`
  (in Laravel 13.45's `any`) has no laravel-rust counterpart: it is left out with a
  `no_equivalent` gap.
- `api` routes lose the API prefix (Laravel Rust adds it); a prefix other than `api` becomes
  `api_prefix`.
- Domain routes go in `route.domain(..).group(..)`, before the others.
- Redirect routes (`Route::redirect`, `Route::permanentRedirect`; the destination and status are the
  ones the router holds) get a handler of their own that answers as PHP's `RedirectController` does ([below](#redirect-routes)).
- Laravel's health route `/up` renders the page PHP renders (below).

**Matching like PHP.** Laravel compiles each route to a regex with Symfony's RouteCompiler: a
parameter gets its `where()` constraint, or a default that stops at `/` and at the separator
after it (`{component}.css` gives `[^/.]+\.css`), and the first route in router order that
matches answers. Laravel Rust 0.5.0 searches a separate route tree for each HTTP method
(`laravel-rust-http/src/routing/dispatch.rs`). A parameter must end its segment and the
generated dispatcher checks PHP's `where()` constraints.

- A route Laravel Rust can register as it is, alone on its pattern, is registered as it is.
- A segment with text after a parameter (`{component}.js`), two parameters in one segment, or a
  `where()` constraint becomes a plain parameter segment, and the route goes through a
  generated **dispatcher** (`src/http/handlers/dispatch.rs`) that checks PHP's regex.
- A constraint is taken as Symfony sanitizes it before it compiles the route
  (`Route::sanitizeRequirement`: one leading `^` or else `\A`, one trailing `$` or else `\z`
  removed), so `[a-z]+$` on `{ply}-{fold}` matches `ab-cd` as in PHP. An anchor left after that,
  outside a class (`^`, `$`, `\A`, `\z`, `\Z`, `\G`; `^\d+$|^new$` leaves `\d+$|^new`), or a word
  boundary (`\b`, `\B`), reads the whole path in PHP's compiled regex, not the parameter's value,
  so no check of the value can decide it: the route answers **501** on its pattern (not
  translated here, a gap and a review entry), and the connector keeps it on PHP. So does a
  constraint the sanitize leaves empty (Symfony refuses to compile the route) or ending in a
  backslash (`a\$`).
- PHP routes that land on one Laravel Rust pattern with overlapping methods
  (`{component}.css` and `{component}.global.css`) share one dispatcher, which tries them in PHP's
  router order (php-facts' `order`). If none matches, the dispatcher checks the
  [allowed methods](#the-routers-own-answers) before returning a router `404`.
- A constraint that allows `/` (`->where('path', '.*')`) becomes Laravel Rust's wildcard
  `{*path}`; an optional one (`horizon/{view?}` with `(.*)`) is registered twice, with and without
  the wildcard, since `{*path}` needs a character.
- **PHP's order across patterns.** laravel-rust's router (matchit) tries a literal segment before
  a parameter and a parameter before a wildcard, whatever the order the routes were registered
  in. Where PHP tries a route before a later one that matchit would take first on a path both
  match (`labels/{label}` before `labels/new`; `shelves/{shelf}/top` before
  `shelves/archive/{kind}`, on `shelves/archive/top`), the paths both match get a dispatcher of
  their own: their intersection (`/shelves/archive/top`), or the later route's pattern when the
  earlier one covers all of it (`/labels/new`). matchit takes it before either route's pattern,
  and it tries the routes in PHP's order: the earlier route's parameter takes the text of the
  pattern (`shelf` is `archive`), checked against its constraint. A method only one plain route
  takes on that pattern stays registered on that route. When no candidate takes the method but
  some match the path, the dispatcher answers PHP's 405, with `Allow` from those
  (`RouteCollection::checkForAlternateVerbs`, in `Router::$verbs` order).
- **Alternate methods.** PHP can pass over a route for its method or its constraints.
  For example, with `POST spools/new` and `GET spools/{spool}` restricted to digits,
  `GET /spools/new` reaches the parameter dispatcher and fails the digit check.
  The dispatcher includes the literal route in `Allow` only at the matching path and
  domain. The result is `405` with `Allow: POST`, or `200` with the same header for
  `OPTIONS`. A request to `/spools/abc` still gets `404`.
- A pair a dispatcher can't express answers **501** (not translated here, a gap and a review
  entry), never the wrong route's handler: for **both routes** where matchit takes the later one
  first, for **the later route** where PHP passes over the earlier one (the earlier route answers
  the paths PHP gives it as PHP does). Where matchit takes the later route first, a dispatcher
  can't express different middleware (laravel-rust attaches middleware to the registered route),
  an optional parameter, a wildcard, a constraint the generator can't read, or text after a
  parameter in either route, a domain against none or another, or parameters at one position with
  different text before them. Where PHP passes over the earlier route, it can't express the same, except
  that the later route may have an optional parameter alone in its segment, and the two must have
  as many segments. An earlier route the app doesn't register (its URI can't be expressed) is a
  501 candidate on the paths it shares with a later one. The connector keeps exactly those routes
  on PHP: one rule decides both (`route_order.rs` `order_resolution`, `pass_resolution`), and a
  test checks the generated report against the connector's table for every fixture app.

A route stays out of the router only when Laravel Rust can't express its URI even so, and the
report names the rule: an optional parameter before a required segment, a wildcard constraint
that isn't the last segment, or a `where()` regex Rust's `regex` crate rejects (look-around,
possessive quantifiers).

**The connector's route check.** Every generated app has `src/route_check.rs`: the PHP route each of
its routes answers (the dispatchers' choices through generated selection functions) and a check,
first in the `web` and `api` groups and on every other route, that its match is the route the
connector named in `X-Cognate-Route`; otherwise an empty `409` with a signed `route_mismatch`
([connector.md](connector.md#the-generated-apps-route-check)). With `TRUSTED_PROXIES` set the
app refuses every request without the header with `409`, before routing, whatever it would match
(the connector's health probe names its route). The answer is signed with the `hmac`, `sha2`, `hex` and `base64` crates, already in
laravel-rust's dependency tree, which every generated `Cargo.toml` now lists.

**Behind the connector** ([connector.md](connector.md)) the generated app is a plain upstream:
`src/app.rs` trusts the proxies `TRUSTED_PROXIES` names (comma-separated addresses or CIDRs,
the connector's), so only the connector names the client in `X-Forwarded-For`, `-Proto` and
`-Host`; unset, the proxies are the PHP app's own (below, "The settings of Laravel's middleware"). `cargo cognate connector-table --php-facts F
--generated OUT [--generated OUT2] [--placement P]` writes the connector's routing table
(`OUT/cognate/routes.json`) for a Rust app, a Go app or both
([The three layouts](connector.md#the-three-layouts)): a generated app owns the routes its report
says it generated in full, and PHP owns the rest, throttled routes included.

**`/up`** renders the app's own `health-up.blade.php` (or, without `vendor/`, Laravel 11-13's copy
in `templates/laravel/`) by Blade's rules: the app's name escaped like `e()`, `$exception = null`,
and the "Response rendered in N ms" line PHP prints when `LARAVEL_START` is defined (it always is
over HTTP). The time is measured from the handler's start, so the number differs from PHP's, as it
does between two PHP requests; the differential test's noise baseline filters it. An app with a
`DiagnosingHealth` listener, or an app name that isn't `env('APP_NAME', 'Laravel')`, keeps
Laravel Rust's own `.health()` and a gap.

Since Laravel 13.45 the route is the `HealthCheck` controller, which also answers `{"status": "up"}`
to a request that expects JSON. The generated page does the same. When the app listens to
`DiagnosingHealth`, or the page can't be rendered by rules, that route goes to PHP.

**`Route::view('/about', 'about')`** renders the converted view, and Sanctum's
**`/sanctum/csrf-cookie`** answers PHP's empty `204` with the `web` group's `XSRF-TOKEN` cookie. The
cookies a generated route sends are written as Symfony writes them, with `expires` beside `Max-Age`. A `Route::view()` with data, another status or headers, or whose view isn't converted in full, goes
to PHP as before.

**Whether the app needs PHP.** `needs_php` in `cognate/report.json`, printed after the coverage,
lists every route, handler, guard and tenant the generated app answers through the PHP app. With
an empty list it runs on its own. With any entry it needs the PHP app running. Changing or removing
the listed parts makes it independent.

**Whose session it uses.** `session` in the same report is `php` or `own`, and is left out of an app
without `web` routes. The `web` routes use PHP's session where PHP answers a forwarded page that has
one, logs in the users of another guard, resolves the tenant or reads a key the app writes. A call of
a package and a forwarded route without a session leave the app its own. Behind the connector an app
with its own session answers every route that has one, or none
([connector.md](connector.md#compilation)).

**Middleware** with a Laravel Rust counterpart is mapped: `auth` (default guard) →
`Authenticate`, `guest` → `RedirectIfAuthenticated`, `verified` → `RequireVerifiedEmail`,
`signed` → `ValidateSignature`. The `web` group's members (cookies, session, CSRF) and
`SubstituteBindings` are covered by the group. The app's own middleware is translated
([below](#the-apps-middleware)); every other one, and an app middleware whose `handle()` isn't
translated in full, becomes a stand-in in `src/http/middleware/` that answers
`501 Not Implemented`: a check that isn't written must fail closed, never pass.

That holds for a middleware the route doesn't name, too. `route:list` prints a group's name and no
global middleware, so php-facts records what the booted app holds (`laravel.http_middleware`,
[php-facts.md](php-facts.md)), whether `bootstrap/app.php`, an `app/Http/Kernel.php`, a service
provider or a package put it there, and `src/http_middleware.rs` gives each route what it runs:

- **A member of `web` or `api`** that isn't Laravel's own there is a middleware of every route in
  the group, applied or a stand-in like one the route names (`appendToGroup`, `web(append:)`,
  `throttleApi()`, `Route::pushMiddlewareToGroup()`). Any other group a route names is a
  stand-in itself.
- **A global middleware** runs on every route the generated app answers. One that isn't translated
  makes all of them answer `501`, `/up` too. Those that need nothing are in one list with the
  reason for each (`GLOBAL_KNOWN`): Laravel's defaults, Cognate's own and Livewire's back-button
  headers. A class that isn't in the list is never taken for harmless.
- **Sentry's global middleware** (`GLOBAL_SKIPPED`) is left out, and the report has a line for each
  that says so: sentry-laravel adds `SetRequestMiddleware`, `SetRequestIpMiddleware`,
  `FlushEventsMiddleware` and its tracing `Middleware` when a DSN is set, and each returns the
  answer as it is. What the generated app answers isn't monitored.
- **A global middleware of Nightwatch, Filament or Inertia 3** is known when its source in the app's
  `vendor/` is a version Cognate was checked against (`GLOBAL_READ`, by SHA-256: Nightwatch 1.1.2
  to 1.30.7, Filament 4.15.2 to 4.17.7 and 5.10.2 to 5.12.7, Inertia 3.0.5 to 3.8.0), and the
  report has a `skipped` or `applied` unit for it. With another version, or without `vendor/`,
  every route answers `501`, and the report names the package, the installed version and what to
  do. Nightwatch's `GlobalMiddleware` never changes an answer. Filament's
  `PublishNotifications` changes one kind: when a request with an `X-Livewire` header gets a JSON
  object whose `components` is a list, it adds the notifications waiting in PHP's session. On its
  `web` routes the generated app answers `501` there, and to every such request that isn't a
  `GET`, `HEAD` or `OPTIONS`, before the handler runs. Routes outside `web` have no session and no
  such check, and forwarded routes stay PHP's. Inertia's `EnsureGetOnRedirect` is applied: a `302`
  to a `PUT`, `PATCH` or `DELETE` with an `X-Inertia` header is a `303`. Its
  `EnsureDeferredCallbacksRun` is left out: it only decides whether what `defer()` queued runs
  after a `409`, and a handler that queues that way isn't translated, nor is a job sent to a
  [`deferred` or `background` queue](#transactions-jobs-and-model-events). The app's
  `HandleInertiaRequests` is a middleware of the `web` group and stays a stand-in there.
- **An alias** counts as Laravel's only while it stands for Laravel's class: `can` that the app
  points at `App\Http\Middleware\Can` is that class. An alias of an app middleware, with its
  parameters (`role:manager`), is translated as the class is. An app class that extends a framework
  middleware isn't the framework's: it is translated or a stand-in.
- **An app upgraded from Laravel 10 or older** often still has `App\Http\Middleware\TrimStrings`,
  `TrustProxies`, `EncryptCookies` or `VerifyCsrfToken`, which extend Laravel's. They are app
  classes, so every route that runs one answers `501`, even when the class changes nothing: a
  global one stops all routes the generated app answers, one in `web` stops that group. Where the
  class only sets properties, move them to `withMiddleware()` in `bootstrap/app.php` and take
  Laravel's own class.
- **What the generated app can't leave out**: a route without `EncryptCookies`,
  `AddQueuedCookiesToResponse`, `StartSession` or `ShareErrorsFromSession` of the `web` group, an
  app without the global `TrimStrings` or `ConvertEmptyStringsToNull`, and a route with only part
  of the session middleware answer `501`.
- **The order** is the router's (`middleware_expanded`), which Laravel's priority list decides.
  What PHP runs before the `web` group's cookies, session and CSRF check (the app's global
  middleware, `web(prepend:)`) starts the generated `web` group when every `web` route starts with
  it. One that only some routes start with, or that runs between the group's own middleware,
  answers `501`, and so does a global one that reads the request's input before `TrimStrings`
  trims it (`$middleware->prepend()`).
- **A missing model's `404`** comes from `SubstituteBindings`, before the middleware PHP sorts after
  it (`verified`, `signed`, `guest`, most of the app's own). The handler looks the model up, so a
  route with such a middleware gets one more in that place (`src/http/middleware/bind_*.rs`),
  which does the same lookup and answers the `404`: one more query on these routes, and on no
  other. A route answers `501` instead when a middleware in between may write, starts a tenant or
  reads the bound parameter (`$request->route('note')`), or when a parameter has a constraint
  (`where()`).
- **`withoutMiddleware()`** works by class as in Laravel: `->withoutMiddleware(Authenticate::class)`
  takes `auth` out.

With php-facts from before `laravel.http_middleware` every route answers `501`: run php-facts
again.

**A middleware under a condition.** php-facts read what one booted app holds. Where the app's code
adds, takes out or moves a middleware only on some starts (`if (env('AUDIT')) {
$middleware->append(Audit::class); }`), or from a value it computes, PHP may run another list where
the app is deployed. Those routes answer `501`, and the report names the file and line. Only these
forms count as every start; anything else that touches the middleware is a `501`:

- a statement of its own, with nothing before it that may leave early, in `withMiddleware()`'s
  closure or in the `boot()` or `register()` of a service provider;
- the same in a method of the class those call that way, in a function with a parameter typed
  `Middleware` that is given it that way, in a closure for `booted()` or `afterResolving()`, and in
  a loop over a literal list without `continue` or `break`.

The provider must be registered on every start too: in the list `bootstrap/providers.php` returns,
in `config/app.php`'s `providers` or `withProviders([..])`, or by `$this->app->register(X::class)`
as a statement of such a provider's `boot()` or `register()`. A
change that touches one group (`web(append:)`, `pushMiddlewareToGroup('api', ..)`) stops that
group's routes, any other all of them.

**Run php-facts again before every `generate`.** What the facts say of a route's middleware and action, a model's
table, a macro or a package isn't looked up in the source again. So `generate` first compares the app with the hashes
in the facts ([php-facts.md](php-facts.md#sources)), and stops with exit code 1 when a file the facts were taken from
has changed, is gone or has a new one beside it:

```text
error: the php-facts are older than the app: routes/api.php changed. What they say of its routes, middleware and
models may not be so any more: run php-facts again, then this command
```

No option turns this off. A change in the rest of the app's PHP files is a warning, since `generate` reads those
itself. It can't see a changed `.env` or environment, or a package whose files were edited under `vendor/`. Facts
without hashes, from 0.1.0-beta.2 or older, are read as before, with a warning. Collect the facts, run the audit,
generate, and compile the connector's table in one script, from the same source you deploy.

**Run php-facts with production's configuration.** Like `php artisan route:cache`, the facts are a
picture of the routes under the configuration of the moment. Where a route file decides a route or
its middleware by `config()`, `env()` or the environment (`->middleware(config('x') ? 'auth' :
'guest')`, a route inside `if (env('X'))`), the generated app keeps what was collected. The report
has a warning for each such line, with the middleware collected for the route where the line names
its URI.

Known limits: a condition inside a package or in a controller's own `middleware()` isn't reported, a
middleware added only for some requests, or by a listener once the route is matched
(`RouteMatched`), isn't in the facts, and a request no route matches (`404`, `405`) doesn't run the
app's global middleware.

**The settings of Laravel's middleware.**

How the app configures Laravel's own middleware comes from the booted app as well
(`laravel.http_middleware.settings`), and `src/http_settings.rs` applies each setting or answers
`501` on the routes it reaches, with its name in the report:

| Setting | In the generated app |
|---|---|
| `config/cors.php` | applied when the file is one `return` of a literal array (`paths`, `allowed_origins` with one `*` in an entry, `allowed_methods`, `allowed_headers`, `exposed_headers`, `max_age`, `supports_credentials`). `501` on the routes `paths` may match, and on a request to such a path that no route takes (a `404`, a `405`, an `OPTIONS` or preflight request): a value the file computes (`env()`), one that isn't the file's once the app has booted, an option under another name than Laravel's (`allowedOrigins`, which PHP takes over `allowed_origins`), `allowed_origins_patterns` (PHP regular expressions), `paths` by host or on a whole URL, an empty list, `HandleCors::skipWhen()`, a middleware of the app's before `HandleCors`. `501` on every route and every request no route takes: code that writes `cors.*` to the configuration |
| `trustProxies(at:)`, `config/trustedproxy.php` | applied while `TRUSTED_PROXIES` is unset: addresses, networks, and the string `'*'` for whoever connects. `501` on every route: a value the code computes, a call under a condition or outside `withMiddleware()`, `REMOTE_ADDR`, `PRIVATE_SUBNETS`, a `*` inside a list (PHP trusts nobody for it), a middleware of the app's before `TrustProxies` |
| `trustProxies(headers:)` | Laravel's default, with or without `X-Forwarded-Prefix`; any other set is `501` on every route |
| `trustHosts()` | adds `TrustHosts` to the global middleware: `501` on every route. Without it any `Host` is served, in production too |
| `trimStrings(except: [..])` with a list of keys | applied, `*` included, next to Laravel's `current_password`, `password` and `password_confirmation`: that input reaches the app with its spaces |
| `trimStrings(except: [fn ..])`, `convertEmptyStringsToNull(except:)`, `TrimStrings::skipWhen()`, `ConvertEmptyStringsToNull::skipWhen()` | `501` on every route. Livewire's own callback isn't counted: it leaves the input of a request with an `X-Livewire` header as sent, and Livewire's script sends that header to its own endpoint only, which PHP answers. **Limit:** a request some other client sends to a translated route with that header is trimmed, and PHP wouldn't trim it. The callback is known by its code (Livewire 3.0.0, 3.6.4 and 4.0.0 read); one that differs is a `501` |
| `$exceptions->dontFlash('pin')`, `dontFlash(['pin', 'card.cvc'])`, an exception handler's own `$dontFlash` | the names are left out of the old input a refused form keeps, next to Laravel's `current_password`, `password` and `password_confirmation`; an explicit `withInput()` keeps them, as in PHP. `501` on the `web` routes: a list the code computes, a call under a condition or outside `withExceptions()`, a `$dontFlash` without one of Laravel's three. Rust answers `501` for a refused form whose input has a dotted name as one key (`{"card.cvc": ..}`) or loses an item of a list. **Limit:** laravel-rust keeps such a one key when the messages come from `ValidationException::withMessages()` |
| `encryptCookies(except:)` | nothing to do, unless it names the session cookie or `XSRF-TOKEN`: `501` on the `web` routes, as for `EncryptCookies::serialize()` |
| `validateSignatures(except:)` | `501` on the `signed` routes |
| `redirectGuestsTo()`, `redirectUsersTo()` | `501` on the `auth` and the `guest` routes. Laravel's default is applied: a guest goes to the route named `login`, a logged-in user to the route named (or at the path) `dashboard` or `home`, else to `/` |

A guest that doesn't expect JSON gets a `500` when the app has no route named `login`, as in PHP
("Route [login] not defined."), also where `shouldRenderJsonWhen()` says JSON.

Each of the other settings answers `501` as well where the call that makes it runs under a
condition or takes a computed value, even when it did nothing where php-facts ran.

The CORS headers come from the generated app's own middleware (`src/cors.rs`, `php/cors.go`), which
follows PHP's `HandleCors`: Laravel Rust's answers a preflight request `200` where PHP sends `204`,
and each framework's leaves out or adds headers where PHP doesn't.

A route that starts no session has nobody logged in, as in PHP: `auth` on it refuses every request.
On the Rust target a guard of the generated app's (`NoSession`) says so, where Laravel Rust's own
answers `500`. A user another guard finds isn't taken for a guest: `auth:sanctum` and every other
named guard but `web` answer `501`, and so do `auth`, `guest` and `verified` where the default guard
of `config/auth.php` isn't a session guard.

What differs:

- Neither framework reads `X-Forwarded-Port` and `X-Forwarded-Prefix`. Behind a trusted proxy that
  sends one, PHP's absolute URLs have the port or the prefix, and the generated app's don't. A port
  in `X-Forwarded-Host` is kept.
- On Forge's and Vapor's own domains (`*.on-forge.com`, `*.on-vapor.com`) newer Laravel releases
  trust the platform's proxy when the app names none. Set `TRUSTED_PROXIES` there, or `ip()` is the
  proxy's address and URLs start with `http`. On Laravel Cloud the generated app trusts it as PHP
  does.

**Rate limits.** A route that runs Laravel's rate limiter answers `501`, on the Rust and the Go
target: `throttle:60,1`, a named limiter such as `throttle:uploads`, `ThrottleRequests` or
`ThrottleRequestsWithRedis`, on the route, in one of its middleware groups or in the global
middleware. PHP counts requests in a fixed window and refuses every request over the limit until the
window ends. Both target frameworks use a token bucket, which gives requests back one at a time, so
a client would get its `429` at other times and with another `Retry-After`. Since Laravel 11, the
`api` group has no limiter unless the app adds one. An app that calls `throttleApi()`, or whose own
HTTP kernel lists a limiter in the group, gets a `501` on every route of the group, and the report
names the limiter on each of them. Behind the connector, PHP answers these routes.

**Who is logged in, in an app that uses PHP's session.** When `session` in the report is `php`, PHP
logs the visitors in, and the target framework's guard, which reads its own session, would take each
of them for a guest. So a route with a session that runs `auth`, `guest` or `verified`, and a handler
that reads the user, answer `501` there, and the report names each one. Behind the connector PHP
answers these routes. An app with a session of its own logs its visitors in itself
([below](#the-logged-in-user-authattempt-login-and-logout)).

### Redirect routes

`Route::redirect('/from', '/to', $status)` registers `any` (`GET`, `HEAD`, `POST`, `PUT`, `PATCH`,
`DELETE`, `OPTIONS`) on `Illuminate\Routing\RedirectController` with the destination and status as
route defaults; `permanentRedirect` is the same with `301`. laravel-rust's `route.redirect` answers
with another `Location` and no body, so the generator writes the handler itself
(`src/http/handlers/route_redirects.rs`, over `templates/laravel-rust/redirect.rs`),
registered with `route.any` on the source URI with the route's middleware, in its group (`web`,
`api`, or none). It follows `RedirectController::__invoke` (Laravel 13) and Symfony's
`RedirectResponse`:

- the `Location` is `UrlGenerator::toRoute(.., absolute: false)` on a route built from the
  destination: the source route's parameters fill the destination's placeholders of the same name
  (`Route::redirect('/old/{id}', '/notes/{id}')`; a parameter the destination doesn't name is
  dropped), an optional placeholder without a value is dropped, and a required one without a
  value is PHP's `UrlGenerationException` (a `500`); the request's query string isn't carried;
- the URI is percent-encoded like `rawurlencode()` except for `RouteUrlGenerator::$dontEncode`
  (`/ @ : ; , = + ! * | ? & # %`), so a parameter `a b` gives `a%20b` and `%41` in the destination
  stays `%41`;
- the result is relative: the URL generator's root (scheme and host, whatever the `Host` header)
  is cut off; a destination that doesn't start with `/` loses the leading `/` too, so
  `Route::redirect('/start', 'notes/create')` answers `Location: notes/create` and an absolute
  destination (`https://example.com/docs?x=1`) is sent as written; a destination starting with
  `//` keeps one `/`;
- the status is the route's, a number written in the route file (`302` by default; PHP
  answers the route, `forwarded`, for a computed one); Symfony accepts `201`, `301`, `302`, `303`, `307`
  and `308`, anything else and an empty `Location` are `InvalidArgumentException` (a `500`);
- the headers and body are what Symfony sends: `Content-Type: text/html; charset=utf-8`,
  `Cache-Control: no-cache, private` (none for a `301`, whose constructor removes it), and the
  `Redirecting to` page with the URL escaped like `htmlspecialchars(.., ENT_QUOTES)`.

Laravel 13.45's `any` takes `QUERY` too (13.15's doesn't). Laravel Rust 0.5.0's router
cannot register it (`laravel-rust-http/src/routing/router.rs`, `Router::on`). The route is registered
without it and keeps a `no_equivalent` gap, so it counts as `partial`, not `complete`. The same
holds for any route that takes `QUERY`.

Not followed: an app-level `URL::defaults()`, `URL::formatHostUsing()`/`formatPathUsing()`, an
app served under a sub-directory (`getBaseUrl()`), and an explicit `Route::bind()`/`Route::model()`
for a parameter the destination names (PHP would put the bound model's route key there). A
redirect route that lands on a dispatcher's pattern stays a gap, as before.

**Measured.** 35 `Route::redirect()` cases (`crates/cognate-gen/tests/fixtures/redirect-cases.json`:
plain; the statuses 201, 303, 307 and 308, and an invalid 200; permanent; parameters carried and
reordered; optional placeholders with and without a value; a value with a space, `ç`, `+`, `:`,
`@` or braces; a destination with a query string, a fragment, a space, a quote, `<`, `%41`, `ü`, a
leading `//`, no leading `/`, an absolute URL; an empty destination; a placeholder no parameter
fills; a placeholder named twice) went through Laravel 13.45's HTTP kernel (Symfony
http-foundation 7.4.25) and through the template's rules: status, `Location`, `Content-Type`,
`Cache-Control` and body were equal in all 35 (`tests/redirect.rs` keeps PHP's answers;
`COGNATE_REDIRECT_PHP=<file>` compares every field with a fresh run of `redirect-cases.php`). Then
the diff-app fixture's six redirect routes under `php artisan serve` and the crate generated from
it got the same 20 requests (`GET`, `HEAD`, `POST`, `PUT`, `PATCH`, `DELETE`, `OPTIONS`, another
`Host`, encoded parameters, a query string) with the same synthetic `APP_KEY`:

| Requests | PHP | Rust |
|---|---|---|
| 19 redirects (`web` and `api` group) | 301/302/307, the `Location`, `Content-Type`, `Cache-Control` and page above | the same, byte for byte |
| braces in the parameter (`/old-notes/%7Bx%7D`) | 500 (`UrlGenerationException`) | 500 |

Apart from the handler: laravel-rust adds `X-Request-Id` to every response; the `web` group's cookies have the same names and attributes, except that PHP also
sends `expires` and writes `samesite=lax` in lower case; `php -S` adds `Connection: close` and
`X-Powered-By`, the Rust server `Content-Length`; the `500` pages are each framework's own. In
`cargo cognate diff` of the diff-app fixture with the generated crate as the candidate, the seven
recorded redirect requests (`GET` and `POST`) pass.

### Served disks

For each local disk with `'serve' => true`, Laravel's `FilesystemServiceProvider::serveFiles()`
registers `GET {uri}/{path}` (`storage.<disk>`, `ServeFile`: a file for a temporary signed URL)
and `PUT {uri}/{path}` (`storage.<disk>.upload`, `ReceiveFile`: a temporary upload URL), with
`where('path', '.*')`. `route:list` shows them as closures in that provider. laravel-rust 0.1.4
serves a local disk from a mount, but with its own scheme (an `operation` query parameter, an
absolute signature payload) and its own headers (`nosniff`, another CSP, byte ranges; see
`laravel-rust-http-0.1.4/src/storage/web.rs`), so a URL PHP signed fails there and the answers
differ. The generator writes the handlers itself instead (`src/http/handlers/storage.rs`, over
`templates/laravel-rust/storage.rs`), registered on the PHP URIs as `{uri}/{*path}`:

- the disk's root and `visibility` come from `config/filesystems.php`, or from Laravel's own copy
  when the app doesn't configure the disk (Laravel merges `filesystems.disks` by name); `{uri}`
  comes from `route:list`. The root is resolved against the Rust app's base path
  (`storage_path('app/private')` → `<base>/storage/app/private`), so both apps must see the same
  directory;
- the signature is `UrlGenerator::hasValidRelativeSignature()`: HMAC-SHA256 of `/` + the raw
  path trimmed of `/`, `?` and the raw query string without `signature` (trailing `?` trimmed),
  under the raw `APP_KEY` string (`base64:` prefix included) or one of `APP_PREVIOUS_KEYS`,
  compared with `hash_equals`; `signature` and `expires` are read as PHP fills `$_GET`, after the
  global `TrimStrings` and `ConvertEmptyStringsToNull`; `expires` is compared to the time the way
  PHP 8 compares an int to a string. A disk whose `visibility` is `public` serves without one;
- `upload` must be false for `GET` and true for `PUT`. Laravel 13 changed where it is read: up to
  some 13.x releases `$request->boolean('upload')` (a JSON or form body first, then the query),
  later the query string only, and later releases also read `expires` from the raw query string
  when the cleaned one has none. The generator reads the app's
  `vendor/laravel/framework` and writes the rules it finds (the report's handler unit says
  which); without `vendor/` it writes Laravel 13.45's, and reads `expires` as php-facts' release does;
- an array where the URL has text (`signature[]=x`, `expires[a]=1`) isn't a valid URL since Laravel
  13.7, so it answers 404 or 403 as below. Earlier releases cast the signature, which answers 500
  (the last 12.x releases don't), and take an array `expires` for a time to come. The generated
  code does what the app's `vendor/` does. Since 13.50 `expires` is there once and digits alone,
  or the URL isn't valid. An array `upload` is false in every release. The `signed`
  middleware is Laravel Rust's: it answers 403 to such a URL whatever the release;
- a bad, expired or missing signature answers 404 when `APP_ENV` is `production` and 403
  otherwise (`abort_unless(..., $isProduction ? 404 : 403)`);
- the path is the route parameter Laravel binds (`rawurldecode()` of the path, slashes trimmed;
  not UTF-8: no route, 404), normalized like Flysystem's `WhitespacePathNormalizer`: `\` is `/`,
  `.` and empty segments are dropped, `..` past the root answers 404 (`PathTraversalDetected`), a
  control or format character answers 500 (`CorruptedPathDetected` isn't caught);
- a missing path answers 404; a directory 500 (`fileSize()` throws);
- a file is sent with `ServeFile`'s and `FilesystemAdapter::response()`'s headers as Symfony
  sends them: `Cache-Control`, `Content-Security-Policy`, `Content-Type` (libmagic's answer when
  it is conclusive, else League's extension map, `; charset=utf-8` on `text/*`),
  `Content-Length`, `Content-Disposition: inline` with Symfony's quoting and the `Str::ascii()`
  fallback name. `Range` is ignored, as the PHP `StreamedResponse` ignores it;
- `ReceiveFile` writes the body, creating the directories, and answers 204 even when the write
  fails (`put()` reports and returns false).

**Measured.** The same 43 requests went to a synthetic Laravel 13.45 app (`php artisan serve`, a
private `local` disk and a public `exports` disk, both served) and to the crate generated from it
(the same synthetic `APP_KEY`), and status, headers and body were compared. The URLs came from
Laravel's own `temporaryUrl()` and `temporaryUploadUrl()`, or were signed by the test with the
same key. All 43 were equal:

| Requests | PHP | Rust |
|---|---|---|
| valid signature: text, nested `dir/sub/data.json`, a space, `çay.txt`, `100%.txt`, PNG, CSS, XML, no extension, an empty file, `./`, `a/../`, a trailing slash, a `Range` header, `upload` in a JSON body (13.45 reads the query only); `HEAD` | 200, same headers and bytes | 200, same |
| public disk without a signature (`GET`, `HEAD`) | 200 | 200 |
| expired, tampered, upper-case or missing signature, `expires` alone, a parameter added after signing, `upload=1` on `GET` (private and public disk) | 403 | 403 |
| missing file; `../`, `..%2F`, `a/../../` past the root (signed) | 404 | 404 |
| a directory; `%01` in the path | 500 | 500 |
| `PUT` to a `temporaryUploadUrl` (a new nested file, an overwrite), then reading it back | 204, same file | 204, same file |
| `PUT` without `upload=1`, tampered, `../` | 403, 403, 404 | 403, 403, 404 |
| `APP_ENV=production`: valid; tampered, expired, missing signature, unsigned `PUT` | 200; 404 | 200; 404 |

Error responses are each framework's own error page: status and `Content-Type` are equal, the
page isn't. Every laravel-rust response also carries `X-Request-Id`, which PHP doesn't send. Its
`X-Frame-Options` and `X-Content-Type-Options` don't come with it: the generated app takes the
global `SecurityHeaders` middleware out, and a header the PHP app sets itself stays.

## The app's middleware

A middleware class of the app (`App\...`, `Modules\...`) has its
`handle(Request $request, Closure $next)` translated by the handler rules into a
`#[middleware]` function, in full or not at all. One with parameters after `$next` (`string
$role, string $mode = 'strict'`, which a route gives as `EnsureRole:manager`) becomes a struct
that implements `laravel::http::Middleware`, and each route builds it with its own text
(`ensure_role::EnsureRole(&["manager"])`): PHP's pipeline passes the text after `:` split on
`,`, a parameter the route leaves out takes its PHP default, one without a default is PHP's
`ArgumentCountError` (a `500`), and text past the last parameter is ignored, as PHP ignores extra
arguments. Only text parameters (`string` or untyped) with literal defaults are translated; an
`int` parameter (PHP coerces the text), a variadic, nullable or by-reference one is a gap. An app
middleware that only package routes run (a panel's tenancy middleware, registered on the panel's
routes) isn't translated: those routes are forwarded whole and PHP runs it there
([below](#the-bridge-http_forward)). On top of the handler constructs it covers:

- `$request->header('Name')` (the first value, as PHP reads it) and `$request->bearerToken()` by
  Laravel's rule (the text after the last `Bearer `, any letter case, up to a comma), both
  optional text; `$a ?: $b` on text (null, `""` and `"0"` are false); `hash('sha256', $x)`;
- `abort($status, 'message')` (`laravel::abort_with`);
- `if (! $x) { abort(...) }` and `if (! $x || <condition>) { abort(...) }` on an optional value:
  `let Some(x) = x else { ... }`, after which `$x` is the value (`$x->field` reads work);
- `Model::on('connection')->where(..)->first()` and `Model::on('connection')->find($key)`: the
  query runs on that connection (`laravel::db::using_connection`), where the generated application
  sets it up;
- `$model->field === null` / `!== null` on a nullable column of any type;
- `$model->forceFill([...])->saveQuietly()`: written only when a value changed, `updated_at` with it
  (a plain `save()` fires the model's events, so it stays a gap there);
- `$request->attributes->set('name', $value)` (typed request attributes,
  `crate::http::middleware::{set_attribute, attribute}`);
- `$request->input('key')`: the text PHP reads after its global `TrimStrings` and
  `ConvertEmptyStringsToNull` (the JSON or form body's field before the query string's, trimmed,
  null when missing or empty; 501 for a number, a boolean, a list or an object of a JSON body,
  which PHP keeps as they are: a `string` parameter refuses them, `===` finds them different).
  The body is read and put back for the rest of the request
  (`crate::http::middleware::input_text`). `$a ?: $b` is lazy, so the body is only read when PHP
  reads it. An answer has the value as it was sent, `7` or `true` as well as text, with a
  default of any type after `??` or `?:`. In a handler `$request->key` and `$request['key']` read
  the same, unless the app takes a file in that field, the route has a parameter of that name or the
  handler changes the input: those answer 501;
- `$this->service->method(...)` on a constructor-injected app class that the services generator
  translated ([below](#application-services)): the service is constructed with `new()` and called
  with text, integers, floats and booleans; its `php_rt::Value` result is a JSON value, as PHP's
  `json_encode` writes the array. Before the call, the configuration the services read with
  `config()` is installed (`crate::services::php_config()`: each key from the app's
  `config/<file>.php`, or Laravel's own copy, with `env()` read by PHP's rules). A service's
  exception is PHP's `500`;
- on a JSON value: `! $claims` (PHP's truthiness: null, `false`, `0`, `""`, `"0"` and an empty
  array are false), `$claims['key']` (a missing key is PHP's warning, an `ErrorException`) and
  `$claims['key'] ?? null`, and `Model::on('connection')->find($claims['key'] ?? null)` (the value
  as the model's key; null finds nothing);
- `$request->header('X-Name') !== $text` (and `===`): an optional text against a text, as PHP
  compares `null` with a string;
- `return $next($request)`; every path must end the request or run `$next`;
- a response changed after `$next`: `$response = $next($request);`, then
  `$response->headers->set('Name', $text)` (replacing the header's values; with a literal `false`
  third argument, adding one, as Symfony's `HeaderBag::set` does) and
  `$response->headers->remove('Name')`, then `return $response;`
  (`crate::http::middleware::set_header`). Laravel Rust's `Next::run` takes the request, so a
  statement after `$next` that reads `$request` is a gap.
- after `$next` (v0.11), the handler rules apply as in a handler (queries, collections, the app's
  functions and services, `tenancy()->initialized`, ...), the request aside. In an app that uses
  stancl/tenancy, when the rest of the middleware does more than set headers, `$next` runs in
  `crate::bridge::keep_tenant`, which keeps the tenant the request initialized
  (`tenancy()->initialize()` in the handler: stancl keeps it initialized for the rest of PHP's
  request, where the Rust handler's `in_tenant` scope ends with its future), and the rest runs in
  `crate::bridge::resume_tenant`: in that tenant (its connection, `tenancy()->initialized` true)
  when there is one, as it is otherwise. Locale reads (`app()->getLocale()`, translations) in a
  middleware are a gap: its code has no `Locale` extractor.

A translated middleware is a `generated` unit; one that isn't keeps its stand-in, and its unit
lists what stopped `handle()` with file and line.

The Rust app has no global `SecurityHeaders` (laravel-rust's own, `X-Frame-Options: SAMEORIGIN`
and `nosniff` on every response), so a header a middleware sets or removes after `$next` is what
the browser gets, as in PHP.

## The bridge: `http_forward`

A route whose code belongs to a package (a Filament page or resource, a Livewire component or
endpoint, a Horizon, Scramble or Boost controller, stancl/tenancy's asset route, any closure
registered from `vendor/` other than Laravel's own) isn't translated or stubbed: the generated
app forwards it to the PHP app whole, through the bridge ([bridge.md](bridge.md#http_forward-routes-a-package-owns)).

- **Prefixes from `route:list`.** For each package route, the generator takes its leading literal
  segments (up to the first parameter) and keeps the shortest run that holds no route of the
  Rust app's own; prefixes under a shorter one merge into it. `/admin` covers `/admin` and
  `/admin/users`, never `/administrator`.
- **Paths computed from `APP_KEY`.** Livewire 4's paths start with `/livewire-` and the first 8 hex
  digits of `sha256(APP_KEY . 'livewire-endpoint')`. `cognate-facts` reads the routes with two
  throwaway keys and writes `@livewire_key@` for that part, so the same app gives the same files each
  time. The prefix is `{livewire}` in the generated files. Rust, Go, the connector and PHP compute the
  real value from the running app's key. A part of a path that changes with the key in any other way is
  `@app_key@`: the generated app takes any value there, PHP's router decides, and the report warns.
- **Generated code.** `src/bridge.rs` supplies one list to the bridge provider and
  `cognate::forward::forward_routes_with_api_prefix`. In `src/app.rs` the default API
  miss handler comes first. The bridge registers next, outside the `web` and `api` groups.
  The application's route files come last, so a custom fallback wins at the same prefix.
  A root prefix of `/` forwards unmatched paths under the API prefix too. Native routes
  retain their method checks. See [forwarding order](bridge.md#http_forward-routes-a-package-owns).
  `.env.example` lists the prefixes in `COGNATE_BRIDGE_FORWARD` and
  `cognate/php/cognate-bridge.php` lists them in `forward.prefixes`.
- **Exact paths.** A route whose body only calls package APIs that read the browser's request (in
  a Filament app, the home page that redirects by `Filament::auth()->check()` to
  `$panel->getUrl()` or `getLoginUrl()`) is forwarded on its exact path (`/$`): an adapter call runs
  without the browser's request, so it would see a guest and the bridge's host.
- **Report.** Forwarded routes have the status `forwarded`, with `body: forwarded` and a `bridged`
  entry. They count in `routes.forwarded`, not in `routes.complete`: PHP answers them. The
  differential test still judges them through the generated app. Their package middleware needs
  no stand-in. A package's own config file is `kept-in-PHP` with a `bridged` entry when its
  package's routes are forwarded.
- **Classes only forwarded routes reach.** An app class that only code run by forwarded routes
  names (an admin panel's form-schema builders: `Section::make()`, `Grid::make()`, a `Schema`
  parameter) runs in PHP with those pages, so its (b) constructs are `bridged` with
  `http_forward`, not `adapter_call` gaps (`forwarded.rs`). "Only" is read conservatively: every
  file that names the class (its short name as a word) must be under `Filament/` (Filament's
  routes forwarded) or `Livewire/` (Livewire's forwarded), a forwarded route's action class, or
  another such class; a controller, a job, a route file or a view that names it keeps the gaps.
- **Methods only forwarded routes call.** A class other code reaches too (a catalog entry whose
  `key()` a controller reads) may still have a method only the panel calls (its
  `form(Schema $schema)`, declared by an interface every entry implements): the package types in
  that method's signature are `bridged` with `http_forward`. Read from the parsed sources: every
  call of the method's name (`->form(`, `?->form(`, `::form(`, any receiver) and every string that
  spells it (a callable array, `method_exists`) must be in code only forwarded routes run, and a
  Blade view that names it at all keeps the gap. A call through a variable method name
  (`$o->$m()`) isn't counted: the Rust app can't make one either (it is a (c) gap where it
  stands). Constructors are never moved this way.
- **Middleware only package routes run.** An app middleware every route of which is a package
  route (a panel's middleware that starts its tenant from the session) runs in PHP with those
  forwarded routes: its unit is `kept-in-PHP` with a `bridged` `http_forward` entry, and no Rust
  counterpart is written. One that any route of the Rust app's own runs is translated.
- **Never by default.** Only prefixes that hold package routes and nothing else are written; `/`
  is never a prefix.

## Routes left to PHP

A route is the generated app's only when it is translated in full. PHP answers every other one from the
start, whole, through the bridge:

- a route that isn't translated, or only in part, and one the target's router can't register;
- a translated route with code that may stop after it did something that can't be taken back (a
  [501 after a write](#a-501-after-a-write)), or with a [guard](#run-time-guards);
- a route that takes the session's lock (`->block()`, or `session.block` for all of them), which the bridge doesn't take;
- a throttled route, and the others [the connector's table](connector.md) gives to PHP. The owners are the same.

The choice is made when the app is generated. One kind of request changes hands later: one the app's code stops
at before it did anything.

**Code that stops.** Translated code may meet a value only PHP has the answer for: a text with wide characters in
`Str::limit()`, a stored date in a form it doesn't read. When the request did nothing up to there, the app
drops what it was about to answer, its cookies too, and PHP gets the request as it came, once.

- **What counts as something.** A row written outside a transaction, a commit, a statement the app doesn't know to
  be a plain `SELECT`, a write on another connection, a job, an HTTP request, a file, the cache on another store
  than the database, a call of PHP's code, a session that is saved or ended. Each is noted before it
  happens. After one of them PHP doesn't get the request, and the answer is `501`.
- **Transactions.** Rows written in a transaction count from the outermost commit on. A stop inside it rolls back
  first, and if the rollback fails, PHP doesn't get the request. On MySQL a table whose engine has no transactions
  counts at once.
- **A time that says "last used"** counts as any write does, Sanctum's `last_used_at` too: a trigger, a query of
  another program or a command of the app may have seen the first time before PHP sets it again. A route behind
  `auth:sanctum` whose code is known to stop at some value is therefore PHP's from the start.
- **A stored date the app can't hold,** past the year 9999 or before the year 1 say, read after such an effect. It leaves
  the route to PHP only when the route's code may look at that column: by name, in a view, or with the whole model in an
  answer, an event or a job. Otherwise the app goes on, as PHP does, which reads such a column when the code asks for it.
  Saving a row looks at the columns it sets, and at `updated_at`, to find what changed. SQLite's year 0 is read as PHP reads
  it, but a time of that year which is in the year before it in UTC, the first hours of `0000-01-01` in a zone ahead of
  UTC, is one the app can't hold.
  A known limit: a day before the year 1 in a PostgreSQL `date` column doesn't stop the Rust app. Code that uses it
  other than in JSON may go on where PHP throws.
- **Stored JSON the app can't use,** with a number past a float's range or arrays nested deeper than 256. A route that
  reads such a column before an effect and may use it after looks for these as it reads the row, so PHP gets the
  request. The Rust app knows the column by its name only, so a column of the same name in
  another table counts there too. Read after an effect, the column leaves the route to PHP from the start when its code uses it.
- **The session.** A page whose code or view is known to stop at some value holds PHP's session until it is through
  where PHP would otherwise miss something of it, one more call of the bridge: a flash, or, when the browser sends
  no `Referer`, the page before this one (`url()->previous()`). A session without them is saved at once, as on any
  other page. A page that writes the session holds it always. What the code puts there, or
  a new ID it asks for (`regenerate()`), is saved once the code is through and doesn't count before. A route outside
  the `web` group sends it to PHP at once, and there it counts.
- **A session of the app's own** isn't PHP's to read: a route with one keeps its `501`.

**Input only PHP can judge.** A translated route may read input the generated app can't read as PHP does: a list
where the code reads text, a date only PHP's validator knows. The app stays the route's owner and looks at such a
route's input first, on a copy, before its session, its middleware and its code. It reads the values the code
reads and runs the validation rules without their queries. Where the code would answer 501, PHP gets the request
as it came, for that very route.

- A multipart form and a body over 1 MiB on such a route always go to PHP.
- Input that is broken, such as JSON that doesn't parse, gets the `400`, `413` or `415` of
  [the check in front of PHP](php-request-guard.md), and PHP isn't asked.
- The look also runs the checks of the code's own operations on the request's values: an id that isn't written as a
  plain whole number (`0x1F`, `1_000`, ` 1`) in the path, the query or the input, a text that is no case of the
  enum, a password over 72 bytes, a page size the request names. Such a request is PHP's, any other one the app's.
- This needs the request's own value. Where the code changes it first (`trim($id)`), or an app function or
  middleware does the operation, the route stays PHP's.
- A route whose reads can't be told beforehand is PHP's from the start: input changed with `merge()`, a page size
  the code computes, more than one `validate()`, the rule `current_password`.

The app has PHP's whole route list, in PHP's order (`src/php_routes.rs`, `bridgeapp/phproutes.go`). It looks
there before its own router and before any other middleware, by method and by the route's own pattern: `GET /posts`
can be the app's and `POST /posts` PHP's. `cognate/php/cognate-bridge.php` lists the same routes under
`forward.routes`, and PHP refuses any other. An app route that shares a path with one of PHP's is on that list
too, under a comment of its own: for some requests there only PHP's router can tell which route it is.

- **Session.** When PHP answers some of the routes with a session and the app the others, both use PHP's
  session, as with `--session php`.
- **`AuthenticateSession`.** The middleware (`authenticateSessions()` in `bootstrap/app.php`) is translated only
  together with PHP's session. In an app with a session of its own, every route behind it is PHP's.
- **Without PHP.** An app that uses the bridge for nothing else starts without `COGNATE_BRIDGE_URL`. It logs one
  warning, and these routes, and input only PHP can judge, answer 501. An app that shares PHP's session, such as one
  generated with `--session php`, needs the address and [doesn't start without it](bridge.md#php-side), also with
  `--untranslated=501`.
- **When no route is left to PHP,** the app looks at the input all the same. A route with a session is the
  exception: PHP doesn't know the app's own session, so that input answers 501 unless you generate with
  `--session php`. A value its code can't take as PHP does answers 501 too, with a session or without: a stored date
  past the year 9999, a JSON column with a number past a float's range, `NaN` in a JSON answer, the text of a caught
  driver error. The command says how many routes that may be.
- **The report.** Such a route is `forwarded`, with the reason first. `routes.php` has how many there are, which of
  them are translated (`translated`), the app's own routes on PHP's list (`listed_too`), the ones whose input it
  looks at first (`looked_at`), the ones with code known to stop (`may_stop`), and the app's routes that may still answer 501 (`may_answer_501`:
  PHP doesn't get their requests). The command prints them. `looked_at` may be longer for Go: Laravel Go
  reads the body of every request before the route's code runs, so the app looks at the health page and a disk's files too.
- **Services.** A route that calls a service of yours is the app's when nothing in the service, or in what it runs,
  can answer 501: an integer that may overflow, a number the PHP versions you admit treat differently, a setting that
  isn't read. The report names the operation and its place.
- **Integers past 64 bits.** PHP goes on with a float there. A sum that can't get that far (columns of 32 bits, the
  clock, a count) leaves no route to PHP, and neither does one whose float ends in an error of PHP's: `+=` right
  before `save()` on PostgreSQL, whose column refuses it, and an `int` parameter that is given it. The app raises
  that error. A model's `increment()` still leaves its route to PHP: another request may have changed the row, and
  the model's own sum is then past what the column holds.
- **The PHP version.** PHP's versions round, convert and trim some values differently. An app whose composer.json
  admits several has such a route answered by PHP. Say with `--php=8.4` which one runs, and the route is the app's.
  PHP answers it until its signed health answer names that version, once for each process. If PHP runs another one it
  keeps the route, and the log has one warning. Restart the app after a PHP upgrade. Behind the connector the app sends
  the request back in the meantime; one whose body the connector doesn't hold gets a `503`. Without PHP nothing checks
  the version. The report lists these routes under `routes.php.of_version`.
  When the version isn't told, the command counts the translated routes that are PHP's for that reason alone.
- **Checked at the start.** What only the environment decides is the same for every request, so the app looks at it
  once and doesn't start without it: a database connection a setting names, and the queue connection its routes' jobs
  go to, with its tables. The error names the setting. Run `migrate` first; a command that doesn't serve skips the
  queue's check.
- **What can still answer 501.** A value no analysis of the app foresees, met after the request did something:
  a stored value PHP wrote in a form the app doesn't read, read after a write. Before it, PHP answers.
- **Behind [the connector](connector.md)** the app sends such a request, and one whose input only PHP can judge, back
  to the connector, which gives it to PHP.

Generate an app that is to run without PHP with `--untranslated=501`. The rest of this page says what answers
501 there.

With php-facts from before the router's order was in them, no route is left to PHP; the report has a warning.
Run `php-facts` again.

## The bridge: `adapter_call`

A handler that calls a package's method on a model (`$order->attachLabel('urgent', 3);`, the
model's class using the package's trait) can't run that method in Rust: the package has no Rust
counterpart. The generator writes the call into the adapter manifest instead
(`cognate/bridge-adapters.json`, `cognate.bridge-adapters/1`, [bridge.md](bridge.md#the-adapter-manifest-cognatebridge-adapters1)),
and the handler calls the adapter through the bridge where PHP made the call:

```rust
crate::bridge::call("acme_attachments", "attachLabel", serde_json::json!({
    "order": { "type": ("order".to_owned()), "id": (order.id) },
    "arg0": ("urgent".to_owned()), "arg1": (3_i64)
})).await?;
```

- **Recognized.** A statement whose result PHP drops, on a model variable, whose first method is
  neither the model's own (nor an app trait's) nor one of Eloquent's (`save`, `update`, `load`,
  ...), when the model's class uses exactly one trait from outside the app and Laravel. The
  package is the app's `composer.json` `require` entry named after the trait's namespace
  (`Acme\Attachments` → `acme/attachments`).
- **The adapter.** One per package (`service`: the package name in snake case, `class`:
  `<Service>Adapter`), one method per distinct call shape: `call.on` the model parameter, then the
  chain with the arguments as parameters (`arg0`, ...), `returns: void`. Arguments may be text,
  integers, floats, booleans and models; a model crosses as `{type: alias, id}`, so it needs a
  morph alias (`Relation::enforceMorphMap`; PHP's schema refuses a model without one,
  `php/src/Bridge/Schema/TypeMapper.php:263`). `cognate/php/cognate-bridge.php` adds the generated
  adapters to `services`. Run `cargo cognate bridge adapters --manifest cognate/bridge-adapters.json
  --out app/Cognate/Adapters` on the PHP app to write the class.
- **As whom.** The call runs as a guest. It is wired only when no route of the handler has a
  session (no `web` group, no `StartSession`): on a route with one, the package may read the
  logged-in user (`auth()->user()`), and running the call as that user (`acting_as` with the
  request's `PhpUser`) isn't wired yet, so the call stays a `third_party` gap rather than run as a
  guest where PHP runs it as the user.
- **The guard prefix.** A package call may write, so a body that isn't translated in full stops
  before its first package call, as before its first write.
- **Report.** The handler unit lists the call under `bridged` (`adapter_call`, the package, the
  location and the adapter method), counted in `bridge.wired.adapter_call`.
  Go counts only calls in the code it emits. For instance, a command that the Go target
  leaves partial can require an adapter on Rust alone. If the analysis found calls but Go
  emitted none, its report records an explicit zero and its PHP configuration needs no
  generated service list. See [PHP adapter setup for Go](bridge.md#installing-php-adapters-for-a-generated-go-application).

Not wired yet: a package call whose result the body uses, one with named or spread arguments or
arguments of other types, a call on something other than a model variable (a facade, a
function such as `activity()`), uploads and downloads (the bridge carries them, [bridge.md](bridge.md#files-uploads-and-downloads)),
and calls in jobs, commands and the app's own functions.

## The logged-in user, `Auth::attempt()`, `login()` and `logout()`

A handler reads the user of the app's own session guard with `$request->user()`,
`auth()->user()`, `Auth::user()`, `id()`, `check()` or `guest()`. PHP's guard gives every caller the
same object, so the generated handler reads the user once, right before the first statement that
needs it. Behind `auth` it is a user; elsewhere it may be nobody.

| PHP | Laravel Rust | Laravel Go |
| --- | --- | --- |
| `$request->user()` | `request.user::<User>()` | `auth.User[models.User](r)` |
| `Auth::attempt(['email' => .., 'password' => ..], $remember)` | `Auth::validate`, then `login` (`src/http/login.rs`) | `auth.Validate`, then `auth.Login` (`php/login.go`) |
| `Auth::login($user, $remember)` | `Auth::login` | `auth.Login` |
| the remember cookie | PHP's: its name, `id\|token\|MAC of the password's hash`, 400 days (`src/http/login.rs`) | the same (`php/login.go`) |
| `Auth::logout()`, then `$request->session()->invalidate()` | `Auth::logout` | `auth.Logout` |
| `$request->session()->regenerate()`, `invalidate()`, `regenerateToken()` beside a login or a logout | the framework's session | the framework's session |

The remember cookie is PHP's own, encrypted with the shared `APP_KEY`: a user PHP remembers is logged
in here, and the other way round. A changed password or a logout ends it in both.

A login gives the session a new ID. A logout ends the session and gives it a new CSRF token. A wrong
password and an unknown email give the same answer, after the same work.

These answer `501`, and the report says why:

- an app whose `web` routes use PHP's session (`session` in the report is `php`): a login of its own would
  be a second one. The report's `needs_php` lists what to change;
- a route without a session, or behind another guard (`auth:sanctum`);
- credentials other than an email and a password. A condition such as `'active' => 1` is never dropped;
- `logout()` without `invalidate()` after it, and a read of the user where the handler also logs in or out;
- `remember` where the default guard isn't `web`, or where `config/auth.php` gives the guard a
  `remember` lifetime of its own;
- an app that listens to Laravel's login events, or that changes the hash driver, `bcrypt.verify` or
  `rehash_on_login` in `config/hashing.php`;
- at run time, a user whose stored hash isn't bcrypt's `$2y$`. PHP throws there.

## What the logged-in user may do

`Gate::authorize('update', $post)`, `allows()`, `check()`, `denies()`, a controller's
`$this->authorize()`, and `can()`, `cannot()` and `cant()` on the user the handler read ask the
app's own policy (`src/body_gate.rs`). The policy is the one Laravel finds by the model's name
(`App\Models\Post` has `App\Policies\PostPolicy`), and its method is translated as any other method
of the app. `authorize()` answers a refusal with PHP's 403, `This action is unauthorized.`, and a
guest is refused, as in PHP. With a class instead of a model the method gets the user alone.

The handler answers 501 (`what the logged-in user may do`) where the answer isn't certain, never a
quiet no: no policy by that name or no such method, a policy with `before()`, a method that takes a
guest (`?User`) or answers with a `Response`, an ability with a `-` or one not asked about a model,
and an app or a package that calls `Gate::before()`, `after()`, `policy()` or
`guessPolicyNamesUsing()`, lists `$policies` or uses `#[UsePolicy]`. The `can:` middleware isn't
translated.

## A second session guard: `Auth::guard('name')`

laravel-rust has one session guard per application (laravel-rust-http 0.1.5
`src/auth/mod.rs:503-534`: `AuthConfig::session` panics on a second one; other user types
authenticate through a `RequestGuard`). A PHP app's other session guards (an admin guard next to
the users') therefore log users in only in PHP. `Auth::guard('staff')->check()`, `->guest()` and
`->id()` (and `auth('staff')->...`) on a session guard of `config/auth.php` whose provider isn't
the one the Rust app's own session guard logs in (the first provider, `with_auth`) ask the PHP
app through the bridge with the browser's cookies, as `PhpUser` does for the
default guard: `crate::bridge::php_user_on(&request, "staff")`, over the bridge's
`PhpBridge::user_on_guard` (`POST /_cognate-bridge/auth/user` with the guard). `cognate/php/cognate-bridge.php`
lists the guard in `auth.guards`, which the PHP side requires. `->id()` is the PHP key as JSON.
`->user()` and `->logout()` aren't translated: the bridge reads the PHP session and never writes
it, and the user's model isn't mapped from the bridge's answer yet. The app's
own guard (`auth()->user()`) is translated above.

In the differential test (v0.11), an `X-Cognate-Replay-Act-As` for such a guard goes on to PHP: the
generated replay shim, after its checks, puts a `cognate::ReplayActAs` on the request, and
`php_user_on` sends it in the bridge's signed body (`"replay": {"act_as", "token"}`), where PHP's
`auth/user` answers with that user only in a replay copy with the same token
([bridge.md](bridge.md#the-logged-in-php-user-phpuser)). Before v0.11 the shim refused such a
request (`403`), so a recorded request that acted as one never reached the app.

## The bridge: `tenant_context`

stancl/tenancy has no Rust counterpart: PHP decides the tenant and switches the database for it.
When a translated middleware calls `tenancy()->initialize($tenant)` on a tenant model it found
(the app resolves the tenant itself: by API key, by launch token, ...), the generated code asks the
PHP app to resolve the same tenant and runs the rest of the request on the tenant's data:

```rust
let (cognate_tenant, cognate_connection) = crate::bridge::tenant(&tenant.id.to_string()).await?;
request.extensions_mut().insert(cognate_tenant.clone());
crate::bridge::in_tenant(cognate_tenant, cognate_connection, async move {
    // the rest of the middleware, then Ok(next.run(request).await)
})
.await
```

- `crate::bridge::tenant` calls `resolve_context("tenant", "id", key)`
  ([bridge.md](bridge.md#tenant_context-php-decides-the-tenant)): the PHP app's `StanclTenancy`
  initializer finds the tenant and describes where its data is (its template connection and its
  PostgreSQL schema or MySQL database), never how to log in. `cognate::context_connection` registers
  `<connection>@<schema>` once, with `SET search_path TO "<schema>", public`, or
  `<connection>@<database>` with ``USE `<database>` ``.
- `crate::bridge::in_tenant` runs the rest of the middleware and the request after it (the handler
  included) with that connection as the default (`laravel::db::using_connection`), so the
  tenant models' queries read the tenant's schema; a query that names a connection
  (`Model::on('pgsql')`) still reads it. It also runs them in `cognate::with_context(tenant, ..)`:
  `tenant()?->getTenantKey()` is `cognate::current_context("tenant")`'s `id` and
  `tenancy()->initialized` is `is_some()` in every translated body and app function of the
  request, and the bridge's calls run in the tenant without naming it.
- The context is in the request's extensions for later bridge calls (`bridge.in_context(..)`).
- The generated `cognate/php/cognate-bridge.php` adds `'contexts' => ['tenant' =>
  StanclTenancy::class]`; `.env.example` names the Rust app's default connection like the PHP
  tenancy template connection (`DB_CONNECTION=pgsql`). The crate takes `cognate` with its
  `postgres` feature.
- The report: the middleware unit is `generated` with a `bridged` `tenant_context` entry, counted
  in `bridge.wired`. `tenant()` and `tenancy()` calls in bodies that aren't translated stay
  `third_party` gaps (`bridge.unwired`). `tenancy()->initialize($tenant)` in a handler or an app
  function that returns a response works the same way for the rest of its block.
- **The caller goes on in the tenant.** stancl's `tenancy()` is one per request: a tenant an
  app function initializes stays initialized after the function returns, for its caller and the
  rest of the request. Such a function is marked (`AppFn::tenant`), and so is every function that
  calls one, as each callee is translated before its caller; the call carries the mark
  (`AppE::Call { tenant }`). Where the call is the whole value of a statement of the caller's own
  block (`$x = $this->open($id);`, `$this->open($id);`), the generated code runs it in
  `crate::bridge::keep_tenant` and the rest of the caller's body in
  `crate::bridge::resume_tenant`, in the tenant the call left (its connection, its context); a
  `return $this->open($id);` needs nothing more. `resume_tenant` also keeps the tenant for the
  scope around it (the caller's caller, a middleware around `$next`), as `in_tenant` does, and
  `run_in` keeps a tenant its callback initializes to itself, as `run()` gives the one before it
  back. Before the generator did this, the caller went on outside the tenant: its writes went to the default
  connection, and to a table of the same name in the central schema when there was one. A call
  of such a function anywhere else (in a nested block, a loop, a `try`, a callback of
  `DB::transaction()`, `$tenant->run()` or `tenancy()->central()`, after the body's own
  `initialize()`, in a middleware, a job or a command, or anywhere inside a larger expression:
  an argument at any depth, an array, a closure, a `match` arm) is a `not_yet` gap: "call of a
  method that starts a tenant, where the code after it can't go on in the tenant".
  `tenancy()->initialize()` itself inside a callback other than a tenant's `run()` is one too
  ("tenancy()->initialize() inside a callback whose tenant the generated code can't carry"):
  stancl keeps that tenant after `DB::transaction()`, after `tenancy()->central()` when no
  tenant was initialized before it, and after a collection's callback, where the generated
  code's tenant ends with the callback.

**`$tenant->run(fn)`** (v0.8; stancl/tenancy's `TenantRun::run`) on a tenant model (a class that
extends stancl's `Tenant` and doesn't define its own `run()`) is translated where it stands:
`$x = $tenant->run(..)`, `return $tenant->run(..)` (in one of the app's functions) and
`$tenant->run(..);`. The callback's statements are translated by the body rules, as a
`DB::transaction()` callback's are ([below](#transactions-jobs-and-model-events)): it sees what it
`use`s (an arrow function, every variable), its `return`s give its value. They run inside
`crate::bridge::run_in(&tenant.id.to_string(), async { .. })`, which resolves the tenant like
`tenant()` above and runs the block in `cognate::with_context` and on the tenant's connection;
after it the tenant before it (or none) is current again, as `run()` restores it. A callback that
takes the tenant as its parameter is a gap. One difference: PHP's `run()` doesn't restore the
tenant when the callback throws, so PHP renders that exception inside the tenant and the Rust app
outside it; only an error page or render callback that reads the database would see it.

The tenant's other bootstrappers (cache prefix, filesystem root) aren't applied to the Rust
app's own cache and disk calls; translated bodies don't make such calls yet.

## PHP's session and CSRF check on the web routes

**Native web sessions.** Laravel Rust 0.5.0 issues a fresh ID for an unknown or expired
session in a server-side store. Laravel PHP can keep that well-formed ID. Both replace
malformed IDs. Keep the [stores and cookie names separate](compat.md#sessions).

On a native web route that checks CSRF, Laravel 12 requires a token for writes even with
`Sec-Fetch-Site: same-origin`. Laravel 13 accepts same-origin requests. For a token check,
a form or JSON object's `_token` takes precedence over the query key, even when null.
A falsey value falls through to `X-CSRF-TOKEN`, then to the encrypted `X-XSRF-TOKEN`
verified for the `XSRF-TOKEN` cookie name. A mismatch becomes `419` before the app's
error callbacks run. The native `X-CSRF-Error: token-mismatch` header is removed.
The check takes the app's own [configuration](#phps-session-and-csrf-check-on-the-web-routes)
as the bridge's does: the excluded paths and routes, `originOnly` (`403 Origin mismatch.`),
`allowSameSite`, `$addHttpCookie`, or no check when the app removes the middleware. While a part
of it can't be read, every write on the `web` group answers `501`; Cognate never falls back to
the defaults.

**Web routes using the PHP session bridge.** PHP owns the browser's PHP session and
decides which ID to keep. A signed session touch refreshes its lifetime and supplies
the token for the generated web routes. The target writes `src/php_session.rs` and
installs two middleware at the end of the `web` group in place of Laravel Rust's
`PreventRequestForgery`.

- **`php_session`**: PHP does to the session what `StartSession` does
  ([bridge.md](bridge.md#phps-session-on-the-web-routes-sessiontouch)): start it, run the
  garbage collection lottery, keep the previous URL and route name when `storeCurrentUrl` would
  (the full URL with the query Symfony normalizes, the route's PHP name from a table the target
  writes), save it. The request then names that session (its `Cookie` header), so the handler's
  session writes and guards reach the same one, a new one included. The Rust session's `_token`
  becomes PHP's, so `csrf_token()`, `csrf_field()` and `@csrf` in the converted views print PHP's
  token, as PHP's do (without it, a form the Rust app rendered would fail the check). Every
  response gets PHP's session cookie, an error page included (`next.run` gives the rendered
  error). A session write that gave the session another ID (`regenerate()`, `migrate()`) is
  touched once more for the new token, and its cookie is the one sent.
- **`php_csrf`**: the app's own Laravel major's CSRF middleware, as php-facts records the
  installed `laravel/framework` (`generator.laravel`; see below): Laravel 13.45's
  `PreventRequestForgery::handle` (`:95-112`) or Laravel 12.75's `VerifyCsrfToken::handle`
  (`VerifyCsrfToken.php:79-95`). A reading method (`GET`, `HEAD`, `OPTIONS`), an excluded path
  (`Str::is` against the decoded path and the full URL), on Laravel 13 only `Sec-Fetch-Site:
  same-origin` (or `same-site` with `allowSameSite`; `hasValidOrigin`, `:143-160`), or a token
  that matches the session's: `_token` from the input (the body, then the query string, after
  TrimStrings and ConvertEmptyStringsToNull), else `X-CSRF-TOKEN`, else `X-XSRF-TOKEN` decrypted
  with its first 41 characters cut unchecked (`CookieValuePrefix::remove`), PHP's truthiness at
  each step, compared in constant time. Otherwise `419 CSRF token mismatch.` (`403 Origin
  mismatch.` with `originOnly`), raised as PHP's exception handler renders them. A response that
  passed gets `XSRF-TOKEN` (not with `originOnly`, nor when the app's class turns
  `$addHttpCookie` off); a `419` has only the session cookie, as in PHP. A route that leaves the
  middleware out (`->withoutMiddleware(..)`) gets neither the check nor `XSRF-TOKEN`.
- **A form PHP refuses** leaves its messages and old input in PHP's session, which the Rust app
  can't write. They stay in the Rust app's own session only when this app served the browser the page
  it goes back to. For any other page `php_session` hands the request to PHP
  behind the connector, if the route validates before anything else (`VALIDATES_FIRST`), and
  answers `501` where it can't ([the rule](connector.md#a-form-the-generated-app-refuses)).
- **The cookies** are Symfony's: `expires` from the app's clock (`crate::clock`, the recorded
  time in a replay, as PHP's frozen Carbon) plus `session.lifetime`, `Max-Age` against the real
  time, the path, domain, `samesite` and `partitioned` from `config('session')`, `secure` from
  `session.secure` or, when it is null, whether the request is HTTPS (Symfony's
  `Response::prepare` sets the default after the middleware ran), `httponly` for the session
  cookie only; `expire_on_close` makes the session cookie (not XSRF-TOKEN) a browser-session
  cookie. The `web` group's `EncryptCookies` encrypts both on the way out, as PHP's does.
- **In a replay copy** the check lets every request through, as the PHP app's replay shim does
  (`VerifyCsrfToken::except(['*'])`, [diff.md](diff.md)): the recorded requests come from tests,
  where Laravel never checks the token. `XSRF-TOKEN` is still sent.

**The CSRF configuration** is read from the app's code into the IR (`ir::CsrfConfig`, `csrf.rs`),
with `file:line` evidence, so every target checks with the same facts: `bootstrap/app.php`'s
`withMiddleware` closures statement by statement (`preventRequestForgery(except:, originOnly:,
allowSameSite:)` with literal values, `validateCsrfTokens(except:)`, which sets both flags back to
false, the class's static `except()`, `allowSameSite()`, `useOriginOnly()`, and a group change
that takes the middleware out of the `web` group or puts an app class that extends it in its
place; php-facts' group must hold the same class, or the `web` routes answer `501`), that class's
`$except` and `$addHttpCookie`, and the routes that leave it out (php-facts records each route's
`excluded_middleware`: exactly those routes skip the check). A value the code computes, a call
inside a condition, a static call in a service provider or a route file, or an app class that
overrides a method is never guessed: a `csrf` review entry (`csrf:web`) lists what was found, and
the generated check answers `501` on the `web` group (on its writes only, without the PHP session
bridge) until the code owner writes the configuration literally.

**Which major's rules.** The check is generated from the Laravel major php-facts records, never
guessed. On Laravel 13 a `POST` whose `Sec-Fetch-Site` says `same-origin` passes without a token;
Laravel 12's `VerifyCsrfToken` has no such step and answers it `419`. Those two cases (no token, a
wrong one) are the only ones of the shared table where the majors differ:
[`php/tests/fixtures/csrf-rules.json`](../php/tests/fixtures/csrf-rules.json), 80 requests,
written and checked by PHP itself on both majors (the example app's `CsrfRulesTest`, which the
`bridge` workflow runs on Laravel 12 and 13), and carried by both runtimes' tests. php-facts that
record no version, or a major the generator has no rules for, get the token only: the check fails
closed and never takes the origin step. An `originOnly` configuration can't be honoured without
that step, so there it is unread (a `csrf` review entry, `501`).

**Older php-facts** omit middleware exclusions. When `withoutMiddleware()` may remove CSRF
protection, the generator records a `csrf` review entry and keeps the middleware. This uncertainty
alone does not cause a `501`. The check exempts `GET`, `HEAD`, `OPTIONS` and known exceptions.
Laravel 13 can also accept a valid request origin. An origin-only policy can reject a request
with `403`. When a token is required, a missing or invalid token can cause a `419` on a route
that PHP exempts. Each entry gives the source file and line. For a literal URI or a route
group with literal prefixes, it also lists the affected routes by their php-facts names.
For a computed URI, `Route::resource` or a call outside a route chain, the entry identifies
only the call site. Regenerate php-facts with this release to record the actual exclusions.

**A replay doesn't judge the CSRF check.** PHP's replay shim lets every request through and so
does the generated check in a replay copy (the recorded requests come from tests, which carry no
token), so `cargo cognate diff` never sees a `419` from it. `generate --diff` marks each route the
`csrf` review names in `details.diff.csrf` and counts them in `diff_coverage.csrf_not_judged`.
The note explains that a replay skips CSRF checks and points to the review site. The check
itself is measured against the PHP app served outside a replay copy (below).

<a id="session-cookie-name"></a>
**The session cookie's name** is the app's own: `app_rust_session`, or `app_go_session` in the Go app. Two sessions
under one name would end each other, and a browser sends the PHP app and both generated apps the same cookies.
`SESSION_COOKIE` names another, unless it is the name PHP's `config('session.cookie')` had when php-facts read it, as in
PHP's own `.env`. PHP makes its name of `APP_NAME`: where that gives the app's own, as with `App Go`, the app's is
`app_go_session_cognate` (`app_rust_session_cognate`). `COGNATE_SESSION_COOKIE` is taken as it is: once PHP answers no route, set it to PHP's name if
your clients look for that. Neither app can see another's settings: give the Rust and the Go app different names if you
name them, and run php-facts again when PHP's own name changes.

An app with the bridge also asks PHP for the name when it starts to serve. If that is the name it would have, it takes its own default instead,
with `_cognate` at the end until the name is free, and says so in its log. When PHP doesn't answer within 3 seconds, the app goes by php-facts.
On the `web` routes that keep PHP's session it then sends no session cookie of its own, on an error page neither, until PHP has said its name. If
that is the app's name, it goes on without one and says so in its log: the browser gets PHP's cookie alone, and logins and forms work. The framework's own
session then ends with each request: what code you add keeps there is gone, and a refused form may answer `501` where the app would have known its own page.
Restart the app while PHP runs, and it takes another name. The start stops if `COGNATE_SESSION_COOKIE` itself is PHP's name. `COGNATE_BRIDGE_BOOT_CHECK=false` turns the question off in the Rust app.

Sessions without the bridge aren't shared, so a login in one app isn't one in the other.

**The app's own session cookie beside the bridge** (`SESSION_COOKIE`, `app_rust_session`) is laravel-rust's
framework session, kept apart from PHP's by design; PHP never sends it. The generated
`cognate/cognate-diff.toml` leaves it out of the differential test with an `[[ignore]]` of
`cookie/app_rust_session`, and `cognate/report.json` names it under `known_differences` ("an extra
Set-Cookie app_rust_session that PHP doesn't send"), which `cargo cognate generate` prints. PHP's
session cookie and `XSRF-TOKEN` are compared, through the three named cookie rules only
([diff.md](diff.md)). The report names one more known difference: laravel-rust's
`EncryptCookies` writes every `Set-Cookie` again through the `cookie` crate, so the attribute
names and SameSite's value come out in another case (`SameSite=Lax` for PHP's `samesite=lax`) and
the attributes in another order. Browsers read both the same, and `cargo cognate diff` compares
them under the rules `cookie-attr-case` and `cookie-attr-order`, which it counts in every run's
summary.

**What stays in the Rust app's own session.** Its `_token` (set to PHP's on every request,
above), laravel-rust's own previous URL, and its guard's login. What the PHP app reads is read and
written in PHP's session through the bridge (`session/write`, the guards). One thing is a gap that
fails closed with `501`:
`session('key')` in a view when the app or one of its packages writes that key other than by a flash,
or the app writes a key the code computes
(`session() in a view with the PHP app's session`). For any other key the value is a flash, below. A
key that only a package writes, under a name it computes, isn't seen: the page shows no value for it.

**One save, at the end.** A request that may write PHP's session (every `web` request but a `GET`,
`HEAD` or `OPTIONS`, and the pages in `SESSION_WRITERS`, whose handler validates, flashes or writes
the session) holds it: the touch opens it and saves nothing. What the handler wrote, and what it
flashed (`redirect()->with(..)`, `withErrors()`, `withInput()`, a refused form's messages and input),
goes to PHP in one `session/write` after the action and its error page, as Laravel's `StartSession`
saves it. When PHP can't be reached for that save, the answer is `502` and what the handler wrote to the
database stays.

**The pages PHP's session names.** `back()` and a refused form go to the `Referer`, wherever it leads;
without one, to the last page PHP's session saw, else to `/`: the touch tells it. `redirect()->intended()`
goes to the page a guest was sent to the login from, once. That page is kept as Laravel's
`redirect()->guest()` keeps it, by `auth` and by `verified`: the page's own URL for a `GET`, the page before
it for any other method, and nothing for an answer in JSON. On a page whose first middleware is `auth`
(`GUEST_PAGES`) the touch keeps it for a visitor the session alone shows to be a guest, in the save it makes
anyway; every other time it is one `session/write` more.

**PHP's flash: shown, or fail closed.** A page whose every read of the flash is known by its key
(`old()`, `$errors`, `@error`, `session('status')`) asks the touch for those keys (`FLASH_KEYS`) and
shows them, whoever flashed them; `cognate/php/cognate-bridge.php` lists the keys in `session.flash`,
which the PHP app must have. The rest of this section is about every other page. When PHP redirects with a flash (a failed validation's errors and
old input, `->with('status', ..)`), the next request of the `web` group consumes it: PHP's
StartSession ages the flash when it saves the session (`Store::save`, `Session/Store.php:181-185`),
and so does the touch (`flash_consumed` in its answer). A PHP page there shows the flash; the Rust
page can't, since it doesn't know what to ask for. So a route that may show it answers `500 Server Error`, PHP's rendering
of an exception it can't handle (the error page, or `{"message": "Server Error"}` for a JSON
request), when the touch says PHP's flash was there; never a page without it. Every other route
drops the flash, as PHP does on a page that doesn't show it. Behind the connector
([connector.md](connector.md)) PHP shows it instead: for a request the connector holds whole
(`X-Cognate-Replayable: 1`) on a route that may show the flash, `php_session` asks the touch only
to peek; a pending flash stays in the session, and the answer is an empty `409` with a reroute
directive signed with the app's `laravel-rust` peer key and bound to the connector's nonce
(`cognate::protocol::flash_reroute_directive`). The connector sends the same request to PHP, which
renders the page with its flash, byte for byte as PHP alone does. The routes that may show it are
`src/php_session.rs`'s `FLASH_READERS`, each with why: a route is one unless the generator proves
its page doesn't read the flash. A handler or an app function it calls that isn't translated in
full, a middleware stand-in, a view that uses `old()`, a view with a gap (`session()`, `$errors`,
`@error`, a component, an include it can't resolve) or a computed view name that may be one, and a
view composer, creator or shared data the app or a package registers (other than for a package's
own namespaced views) each make it one. A `web` route with no view and a translated handler is
never one.

**Cost.** A page that shares PHP's session makes at least one bridge call per request, and a second one where
it writes the session, or [may leave the request to PHP](#routes-left-to-php) while the session has something for it. Each is a request to the PHP app, which boots Laravel for it, so
a light page can be slower than PHP's own. An `api` route without a session doesn't make this call. Measured on the observatory fixture (1,000
`GET /charts` after 50, one browser, the PHP app under PHP 8.4's `php artisan serve` with one
worker and database sessions): p50 33.6 ms and p99 48.8 ms with the session touch, against 1.7 ms and 2.5 ms
before it; an `api` route has no session and stayed at 1.8 ms and 2.5 ms in the same run. A second
run of the same code measured 22.9 ms and 40.6 ms, so read the numbers as an order of magnitude.
Under PHP-FPM with OPcache a touch costs what one small PHP request costs there.

## Exceptions: `abort()`, app exception classes and `withExceptions`

`src/errors.rs` is PHP's view of an error. Translated code raises PHP's exceptions as
`crate::errors::Exception`: its class and every class and interface it extends (for
`instanceof`), its message, an `HttpException`'s status, an app exception class's own properties
and a `ValidationException`'s messages.

- `abort($status, $message)`, `abort_if` and `abort_unless` raise Symfony's `HttpException`
  (`NotFoundHttpException` for a 404, as Laravel's `abort()` does) with PHP's message, which is
  `""` when none is given. laravel-rust's own `abort` can't carry that: its `HttpError` is private
  (`laravel-rust-core-0.1.4/src/error.rs:618`) and fills an empty message with the status's reason.
- `Exception::of(error)` turns any error the request ended with into the exception PHP's render
  callbacks would see, after Laravel's `Handler::prepareException`: laravel-rust's
  `ModelNotFound` is a `NotFoundHttpException`, its `InvalidInput` a `ValidationException` with
  the messages by field, another 4xx an `HttpException` with that status.
- An app exception class (one that extends PHP's `Exception`, `RuntimeException`,
  `LogicException`, ... directly or through other app classes, whose constructor only promotes
  properties and passes `$message` to its parent) is followed by `exceptions::app_exception`: its
  class chain, constructor parameters with their defaults, getters (`return $this->x;`) and static
  factories (`return new self(...)`).

**`withExceptions`.** The render callbacks in `bootstrap/app.php`
(`$exceptions->render(function (Throwable $e, Request $request) { ... })`) are translated into a
tree (`error_ir`, see [Layers](#layers-facts-ir-target)) that the target prints as `render` in
`src/errors.rs`, and `src/app.rs` registers them with
`with_errors(|errors, _| errors.respond(crate::errors::respond))`: the callbacks get
`Exception::of(error)`, the first one that answers replaces Laravel Rust's response, `null`
leaves it. The callback body is translated by its own rules:

- `$request->is('api/*', ...)` (`Str::is` on the decoded path);
- `$e instanceof X`, `$e->getMessage()`, `$e->getStatusCode()`, `$e->errors()` and an app class's
  getters;
- `[$a, $b, ...] = match (true) { cond => [...], ..., default => [...] }`, `match ($x)` on integers
  or text, `?:`, `? :`, `&&`, `||`, `!`, `===`, concatenation and interpolation, arrays (keys,
  lists and `...$spread`);
- arrow functions assigned to a variable and called (`$f($x)`), inlined;
- `config('app.debug')` (`env('APP_DEBUG')` by PHP's rules), `Lang::has($key)` and `__($key)`
  (the generated translator, in the request's locale);
- `return response()->json($data, $status)`: the body as PHP's `json_encode` writes it with
  Laravel's default flags (`/` and non-ASCII escaped, key order kept), `Content-Type:
  application/json`.

Anything else in the callback is a gap of the `exceptions` unit, and then the app keeps Laravel
Rust's own error rendering. `$request->expectsJson()`, `wantsJson()`, `ajax()` and `pjax()` are
translated by Laravel's and Symfony's rules (the `Accept` header parsed and ordered as Symfony's
`AcceptHeader` does). The `shouldRenderJsonWhen` callback (`fn (Request $request) =>
$request->is('api/*') || $request->expectsJson()` in Laravel 13's skeleton) is translated by the
same rules into a tree the target prints as `should_render_json`, which decides between Laravel's HTML error page (below) and
[the JSON PHP's handler sends](#json-error-bodies).

### Floating-point values

A route returning a scalar sends PHP's text as HTML. For example, returning `0.1 + 0.2`
writes `0.3`. Passing the same value to `response()->json()` writes `0.30000000000000004`.
The first uses PHP's 14 significant digits. A JSON response uses `serialize_precision=-1`.
A JSON response's text is `json_encode`'s without flags on both targets: `/` as `\/`, a character
outside ASCII as `\uXXXX`. `response()->json()` with encoding options answers 501.

### A null as a response's body

`response()->json($value)` whose value is null answers `{}`: Symfony's `JsonResponse` puts an empty
object in its place. Null inside an array stays `null`. A null a route returns, and the null
`response(null, $status)` is given, is an empty `text/html` page. Where only the run tells what a
returned value or `response($value)`'s is (a model `first()` may not find, a column with an `array`
cast), both targets decide then, as Laravel does: an array or a model is JSON, any other value is
its text.
Laravel binds a floating-point SQL parameter using the same text as the scalar response.
For a typed double the Rust target parses that text before binding it.

The report identifies uses of PostgreSQL `real` columns where widening a binary float
would change the value PHP obtains from the column's text. The Rust generator also keeps
a model in PHP when a float cast would decode a `numeric` or `decimal` column as a double.
Loading that model could fail even if a handler reads only its key. The affected handlers
stop at the reported gap. A direct `count()` or `exists()` query can still run without
loading a row. Its `where` filters must use ordinary integer or double columns that the
driver can bind directly. Comparisons other than equality require a numeric literal,
since PHP can turn an inequality with a null operand into an `IS NOT NULL` query.
A filter on the affected numeric column keeps the gap. The same applies when a
model overrides the query methods or customizes how Eloquent builds the query.

The Rust driver preserves PostgreSQL's declared scale for `numeric(8,2)`. Reading zero
as a decimal gives `0.00`, and reading `0.1` gives `0.10`. The
[driver fixtures](../crates/cognate-gen/tests/fixtures/driver-values.rust.json) record
both reads and writes. This check concerns decimal values stored with a fixed scale.

SQLite can return an integer, a float or text from the same `numeric` or `decimal` column.
PHP preserves the stored type for a raw attribute and applies a cast such as `decimal:2`
when reading a cast attribute. If a model's JSON exposes either kind of column, generation
reports `JSON of a model with a SQLite numeric column` and the affected handler answers
`501`. This includes a single model, a collection and models in a loaded relation.
The decision depends on the fields the response exposes, even when a particular row
contains null. A proven hidden field alone does not trigger this guard. An answer that
returns only the ID, `count()` or `exists()` remains eligible. Reading an ID from a loaded
model still requires the driver to decode the row.

### SQLite model values

A `tinyint(1)` declaration gives a column integer affinity in SQLite. For an ordinary
non-key attribute, the model's cast determines the JSON type on both targets. The table shows the
JSON values that PHP and the generated models return.

| SQLite value | No cast or `integer` | `bool` or `boolean` |
|---|---|---|
| `2` | `2` | `true` |
| `-1` | `-1` | `true` |
| `1` | `1` | `true` |
| `0` | `0` | `false` |
| `NULL` | `null` | `null` |

Hidden attributes stay out of the response. On both targets, reading a `tinyint(1)` attribute
stored as text, a real number or a blob returns `501` with the diagnostic
`SQLite tinyint(1) value outside INTEGER or NULL storage`. Loading a model just to
read its key does not trigger this check.

When PHP writes `2026-02-28` to a SQLite `DATE` column, it stores `2026-02-28`
without a cast and `2026-02-28 00:00:00` with a `date` cast. Both generated apps
return `501` before writing either form. Reading an existing row is a separate case.
The Rust target serializes a visible `date` cast from a valid `Y-m-d` or
`Y-m-d 00:00:00` value at midnight in the application time zone. For example,
`2026-02-28` in `Europe/Berlin` becomes `2026-02-27T23:00:00.000000Z`.
Null stays null. Other visible values return `501`. A hidden date does not prevent
the model from loading.

### Run-time guards

Some values decide at run time whether the generated code can do what PHP does. Where it can't, it
stops the request through one helper, `crate::php::not_translated(message)`
([Go](go.md#run-time-guards): `php.NotTranslatedHere`). The error is a `501` of Cognate's own class,
`Cognate\NotTranslated`, which extends none PHP has:

- no `catch` of the app takes it, `catch (\Throwable $e)` included, and a view doesn't wrap it in a
  `ViewException`;
- the app's `withExceptions` render callbacks don't see it, since PHP has no such error there;
- the response says `Not Implemented` (the app's JSON or page for an error, or Laravel Rust's own);
- the error log names the reason (`message`) and the place in the generated code. With `APP_DEBUG`
  on, Laravel Rust's own page shows the message too, as it does for any error.

What PHP itself throws isn't a guard and keeps PHP's class, so a `catch` takes it as in PHP: the
app's own `abort(501)` is Symfony's `HttpException`, `intdiv(1, 0)` a `DivisionByZeroError`,
`setLocale()` with a slash and a cache store config/cache.php doesn't define an
`InvalidArgumentException`.

The guards, each with its reason:

- **A stub**: a handler, middleware, job, command or service method whose body isn't translated,
  and the rest of a body past its [guard prefix](#handler-bodies). The message names the PHP method
  or the `file:line` where the translation stops; the report's unit lists why. Also a route a
  dispatcher can't decide, a request without an optional route parameter the handler needs, and a
  view a computed name picks that didn't convert.
- **`round()` and `number_format()` of a float** when the app's PHP range (`require.php` in
  composer.json) admits PHP 8.3 and a later version. 8.3 rounds to 15 digits first, 8.4 doesn't, so
  a few values have two answers (`round(57.49999999999999)` is `58` on 8.3, `57` from 8.4; most
  prices and averages have one). The generated code computes both and stops only where they differ
  in any bit, a zero's sign included. The report names each call in the
  `details.run_time_guards` of its unit and of every route whose handler or middleware reaches it,
  through the app's functions and services; they stay `generated`. A route doesn't name a call it
  reaches only through a model event, an event listener, a queued job or a service provider's own
  code. An int's `number_format()` rounds nothing and isn't named. `~8.3.0` or `^8.4` in
  composer.json, or `--php` with the version the app runs, removes the guard. A range that admits a version older than 8.3, or none, is a gap
  instead: those aren't measured. `number_format()` with a count of decimals past 32 bits stops on
  every range.
- **A value whose answer PHP changed between 8.3 and 8.6**, when the app's PHP range admits versions
  that answer it differently ([the rules](#what-php-changed-from-83-to-86)). Only the value stops:
  `trim(" a ")` never does, `trim("\fa")` does under `^8.3`. The report doesn't name these calls: a
  float no int holds, NAN and a form feed at the edge of a text are too rare for a warning on every
  `(int)` and `trim()`.
- **A letter whose title case isn't its upper case** (`ß`, `ǆ`, `ﬁ`, Georgian) as the first of a
  translation's `:Name` replacement: Laravel 13 gives `Ss`, Laravel 12 `SS`.
- **A character whose case PHP 8.3 to 8.6 change differently** (their Unicode versions differ: a few
  dozen newer letters, and Σ beside some newer marks) in `mb_strtolower()`, `mb_strtoupper()`, a
  translation's `:Name` or `:NAME` replacement, and a value under the `lowercase` or `uppercase`
  rule.
- **A JSON response** stops before writing its status or body if the value contains a
  non-finite number or more than 512 nested arrays and objects. The outer response
  counts toward that limit. Rust strings always contain valid UTF-8. The same depth
  and number checks apply to JSON from an error renderer.
- **An intermediate JSON value** can lose a non-finite float when Rust converts it to
  `null`. The request records the failure before conversion and stops before sending the
  value to a view, session or bridge. A command or job outside a request stops at the
  conversion itself. A later request starts with a clean state.
- **A database value** stops a write or filter when SQLite would store `NAN` or either
  infinity as text and the generated parameter has type `f64`. PostgreSQL can also return
  special `numeric` values as text that the Rust decimal decoder refuses. The guard matches
  those specific column errors. Other database errors follow the usual exception path.
- **An integer overflow in `+`, `-` or `*`** (`++`, `--`, `+=`, `-=` and a model's `increment()` and
  `decrement()` too): PHP goes on with a float, which the typed integer can't hold. A model's column
  stops before its row is written.
- **`hash()` and `hash_hmac()` with another algorithm than `sha256`** in a translated service:
  only `sha256` is written.
- **`in_array()` without `strict` of an array in an array**, when both have the same size, and
  **`unique()` of arrays, booleans or `null`**: PHP's loose comparison of those isn't translated.
- **`in_array()` without `strict` in a list of numbers written as text**, such as `['1e1']`, `['1.5']`
  or `['01', 'a']`: PHP compares them byte by byte with opcache and as numbers without it. This is
  about a list the file writes, in the call or elsewhere, whose values are all text and none of them
  an integer in its usual form: `['1', 'a']`, `['a', 'b']`, `[1.5]` and a list the request sends are
  translated, as is the same call with `strict`.
- **`orderBy()` with a direction that isn't `asc` or `desc` written in the code** (in any case):
  one sent with the request, held in a variable, or text PHP refuses with an exception.
- **`in_array()` with a third argument that isn't `true` or `false` written in the code**, in a
  controller or a middleware.
- **An array given to `where()` or `find()`** on a text or integer column: PHP binds its first
  value, or turns the query into `whereIn()`.
- **Text written to a date or time column** that the forms above [Models](#models) and
  [Handler bodies](#handler-bodies) name don't cover: text only `strtotime()` reads, an overflowing
  day, or a driver that would keep the text as given.
- **A time column's text in another form than `Y-m-d`, `Y-m-d H:i:s` or ISO 8601**: Carbon reads
  some of it (`tomorrow`) and throws at the rest, and the generated code can't tell which.
- **A date beyond the years -9999..9999**: jiff's range ends there, PHP goes on.
- **A value over 72 bytes for a `hashed` column**: PHP's bcrypt hashes its first 72 bytes, the
  Rust hasher refuses the value.
- **A request's input in a shape that isn't read here**, where PHP's reading depends on its
  version, on the app's Laravel major, or differs from laravel-rust's. The message names the
  method, the path and the shape.
- **The app's CSRF configuration wasn't read** (`cognate/review.json` names what), so the check
  can't follow PHP's.
- **The PHP app's cache** ([the shared store](#the-php-apps-cache-store-shared-v012)): a store the
  generated app doesn't share, an entry its codec can't read, or a cached scalar of another type
  than the function returns in a file without `strict_types`, which PHP converts or refuses.
- **A job PHP pushes to a queue before the transaction commits**
  ([why](#transactions-jobs-and-model-events)).
- **A job on a `deferred`, `background` or `failover` queue connection** the environment chose
  ([why](#transactions-jobs-and-model-events)).
- **`tenancy()->end()` inside a tenant**, and a text key in an array whose docblock gives integers.
- **A `catch` that can't tell whether PHP would take the error**: a database error the runtime
  doesn't model, under a `catch` that names `QueryException`, `PDOException` or `RuntimeException`.

Tests: each generated file that raises a guard asserts it with `src/errors.rs`'s
`guard_tests::assert_guard`, and `what_isnt_translated_answers_through_one_helper` (both targets)
reads every golden app's source for a guard raised another way.

<a id="connections-a-setting-names"></a>

### Connections a setting names

The generated app has the one database connection `DB_CONNECTION` names. With
`QUEUE_CONNECTION` on the database, `DB_QUEUE_CONNECTION` and `DB_QUEUE_FAILED_CONNECTION` may name another. PHP
opens it; the generated app doesn't start, on both targets, and the error has the setting and the
connection: a request would fail there after its first write. An empty name is the default connection.
The queue's settings count in an app that sends jobs. [The app's own sessions and
cache](#the-apps-own-sessions-and-cache) are always on the default connection. A job sent to another queue connection than the
default one is asked for before the request writes, and answers 501.

### A 501 after a write

A known limit. The generated code doesn't put a handler's writes into a transaction PHP doesn't
open, so a run-time guard that stops the request after a write leaves what was written before it.
PHP would have gone on. Where the request's own value decides, the check runs before the first
write ([Validated inputs](#validated-inputs)) and nothing is written. These stay behind it:

- a conversion of a value computed in the body (`trim($data['tons'])` for an integer column);
- a stored value the generated model checks when it is read;
- what a function or service of the app checks when it is called after a write;
- a view rendered after a write;
- in a queued job, whether `config('tenancy.database.central_connection')` names a connection the
  generated application has. The environment decides that when the application runs. A handler or a
  function of the app asks before its own first write;
- the same in a queued job the handler sends, which the `sync` queue runs in the request. The
  report names the job, too.

The report names each such handler and its routes in `details.stops_after_write`, with the
`file:line` and the reason, and `cargo cognate generate` prints the list. Their status doesn't
change. With PHP connected such a route is [PHP's from the start](#routes-left-to-php). Without PHP, compare
these routes with the values your app gets.

The list doesn't name what almost any route could meet: a number in the answer that isn't finite,
an answer nested deeper than 512 levels, a PostgreSQL `numeric` that is no number, and code of a
middleware that runs after `$next`.

A `$request->validate()` that runs after a write isn't translated: its rules have run-time guards
of their own. The handler answers `501` before the write.

### JSON error bodies

PHP answers an error on a request that wants JSON (`shouldReturnJson`, above) with
`prepareJsonResponse` (Laravel 13.45 `Illuminate/Foundation/Exceptions/Handler.php:1120-1128`):
`convertExceptionToArray` (1136-1147) encoded with `JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES`.
With `APP_DEBUG` off that is `{"message": ...}`, the message of an HTTP exception (an `abort()`, a
model that isn't found, the router's 404 and 405) with its status, or "Server Error" with a `500`
for any other error, indented four spaces, with `/` as it is and characters past ASCII as
`\uXXXX`. Every generated app's error handler (`respond` in `src/errors.rs`, registered in
`src/app.rs`) sends those bytes (`error_json`), with the response's status and headers and
`Content-Type: application/json`; its cache headers are every response's
([Cache headers](#cache-headers)). As in PHP,
it leaves alone a validation error and an unauthenticated request (their own `response()->json()`),
an exception class with its own `render()`, and what the app's render callbacks answer. With
`APP_DEBUG` on PHP adds the class, the file, the line and the trace, and the app keeps Laravel
Rust's JSON. An app whose `withExceptions` changes rendering in a way that isn't translated keeps
Laravel Rust's JSON too. `php/tests/fixtures/error-json.json` is what PHP sent for each kind of
error (written and checked on Laravel 13 and 12 by the example app's `ErrorJsonTest`), and both
runtimes' tests check their bytes against it.

### The router's own answers

A request no route takes gets PHP's router's answer (Laravel 13.45 `Routing/RouteCollection.php`
`match`, `Routing/AbstractRouteCollection.php` 56-139):

- no route matches the path: a `NotFoundHttpException`, "The route {path} could not be found.";
- routes match it but take other methods: a `MethodNotAllowedHttpException`, "The {method} method
  is not supported for route {path}. Supported methods: {methods}.", with `Allow` the same methods
  joined by `, `, in `Router::$verbs` order (Laravel 13's, which ends with `QUERY`; Laravel 12's
  doesn't);
- an `OPTIONS` request to such a path: a `200` with `Allow` joined by `,`, no body and
  `text/html; charset=utf-8`.

`{path}` is `$request->path()`: the path as sent (not decoded) without its outer `/`. The route
check's global half (`route_claim` in `src/route_check.rs`) turns Laravel Rust's own router
answers (a `404`, `405` or `OPTIONS` answer no route check met) into these, unless the bridge
forwards the path to PHP. A dispatcher's last `404` and its `405` are the same answers. The error
handler gives them their message (`Exception::of_request`) and their JSON or page, and their cache
headers: PHP's router throws before any route runs (`Router::dispatchToRoute` calls `findRoute`
before `runRoute`, whose `prepareResponse` prepares a route's response), so only the handler's
`prepareResponse` (the page) prepares the answer, and the JSON and a render callback's response go
out without HTTP/1.0's `Pragma` and `Expires` (`miss_cache_headers` in `src/route_check.rs`, which
`respond` calls, and the route claim then leaves alone). An `OPTIONS` answer is a route's, prepared
as every response is ([Cache headers](#cache-headers)).
`php/tests/fixtures/router-errors.json` holds PHP's answers to 23 requests, 5 of them over
HTTP/1.0, with their cache headers (written and checked on Laravel 13 and 12 by the example app's
`RouterErrorsTest`); both runtimes' tests carry it, and every app answers its HTTP/1.1 requests
in-process (`the_router_answers_as_php` in `src/boot.rs`). Not the same: the
`405` of a path whose routes sit on several Laravel Rust patterns, whose `Allow` has the methods of
the pattern Laravel Rust's router picked.

### HTML error pages

PHP answers an HTTP exception on a request that doesn't want JSON with a Blade view: Laravel's
`errors::404` and the others, or the app's own `resources/views/errors/404.blade.php`. The
generated app answers with the same page. The rules, from Laravel 13.45's
`Illuminate/Foundation/Exceptions/Handler.php`:

- `render` (705-733): the app's render callbacks first; an `AuthenticationException` and a
  `ValidationException` their own way (a redirect, a `401`); any other error goes on to
  `renderExceptionResponse` (840-845);
- JSON when `shouldReturnJson` (925-930) says so: the app's `shouldRenderJsonWhen` callback, or
  `$request->expectsJson()`. That is [the JSON PHP's handler sends](#json-error-bodies);
- otherwise `prepareResponse` (952-965): an HTTP exception renders its view whatever `APP_DEBUG`
  says; any other error becomes an `HttpException(500)` when `APP_DEBUG` is off (on, PHP shows its
  debug page, and the app keeps Laravel Rust's);
- `getHttpExceptionView` (1074-1089): `errors::<status>`, else `errors::<d>xx`. The `errors`
  namespace (`RegisterErrorViewPaths.php:15-22`) is the app's `resources/views/errors` first,
  then Laravel's own `Foundation/Exceptions/views`, so an app's `404.blade.php` replaces
  Laravel's, and an app's `4xx.blade.php` answers a `418` but not a `404` (Laravel has a `404`);
- the view gets `['errors' => new ViewErrorBag, 'exception' => $e]`, with the exception's status
  and headers (1044-1047). The `403` page prints `__($exception->getMessage() ?: 'Forbidden')`.

**Generated.** `error_pages.rs` converts every view `getHttpExceptionView` can reach (Laravel's
`401`, `402`, `403`, `404`, `419`, `429`, `500`, `503` and the app's overrides, with the views they
extend: `minimal`, `layout`, the app's own layouts) by the Blade rules above, with
`$exception->getMessage()` and `$exception->getStatusCode()` read from the data the page passes.
Laravel's views come from the app's `vendor/`. Without one they come from the copy of the
Laravel major php-facts records (`generator.laravel`), because the pages differ between majors:

- Laravel 13: Laravel 13.45's views in `crates/cognate-gen/templates/laravel/errors/` (MIT);
- Laravel 12: the same views, with Laravel 12.76's `minimal.blade.php`
  (`templates/laravel/errors/12/`). It is the only error view the two majors don't share: its
  `<body>`, main `<div>`, `<h1>` and message `<div>` classes differ (lines 19, 20, 23, 27), so the
  `401`, `402`, `403`, `404`, `419`, `429`, `500` and `503` pages do;
- another major, or none recorded: those eight pages can't be known, so they answer `501` (not
  translated here), on both targets, and the report's `error_pages` unit says why
  (`php-facts records no Laravel version`). The 501 is loud, like every runtime 501: a client
  of a route the generated app answers gets it as it is. To avoid it, generate with the app's
  `vendor/` present (its own views are converted, whatever the major), or with php-facts from
  php/bin/cognate-facts, which records the installed Laravel.

**A status without a view** (a `405`, a `418`, when the app has no `4xx` view). PHP renders the page
of Symfony's `HtmlErrorRenderer` (Handler.php:973-980), and so does the generated app, for every
status from 400 to 599 with `APP_DEBUG` off (`symfony_page` in `src/errors.rs`,
`php/symfony_page.go`; the page is symfony/error-handler's, MIT, and the file carries its notice).
symfony/error-handler 7.2 to 8.1 have the same page but for one line, a `viewport` `<meta>` since 7.4.28
and 8.1.16, and symfony/http-foundation 7.2 to 8.1 the same status texts; 8.2 changed the page. The
app's `vendor/`, else its `composer.lock`, says which version it runs, and the page has that line or
not (without either, a Laravel 12 app gets the page without it: it takes only Symfony 7). For another
version, or an unknown one, the app keeps its framework's page and the `error_pages` unit names the
version. `php/tests/fixtures/symfony-error-page.json` holds PHP's page for each status,
with that line and without it, written on Laravel 13 and 12 by the example app's
`SymfonyErrorPageTest`. The app's own 501s (code that isn't translated) don't get the page.

The copies are Laravel's own bytes: `the_bundled_views_are_laravels_own` pins both
`minimal.blade.php` files' sha256 (13.45: `62228df0…`, 12.76: `683b6181…`), so a new copy shows
up. php/tests/fixtures/router-errors.json carries each HTML page's sha256 per major, written on
Laravel 13 and on Laravel 12, each in an app with fresh caches (Blade reuses a compiled view whose
source file is older, so a second major in the same directory renders the first one's page).
The templates go to `resources/errors/`,
which `src/app.rs` registers as the `errors` view namespace (`views.namespace("errors",
"resources/errors")`), away from Laravel Rust's own `errors.<status>` lookup. `src/errors.rs`
gets `page`, which `respond` calls after the app's render callbacks:

```rust
pub fn respond(response: Response, error: &laravel::Error, request: &Request) -> Response {
    let mut e = Exception::of(error);
    let stopped = e.is(NOT_TRANSLATED[0]); // a run-time guard
    if stopped { e.message = "Not Implemented".to_owned(); }
    // if !stopped && let Some(response) = render(&e, request) { return response; }  (with render callbacks)
    page(&e, response, request)
}
```

`page` takes PHP's view of the error (`Exception::of`: an `abort()`, a missing model, Laravel
Rust's own `404` for an unknown path, its `419` for a CSRF mismatch, its `429`, its `503`), skips
an `AuthenticationException`, a `ValidationException` and an app exception class with its own
`render()`, asks `should_render_json`, picks the view, renders it with the exception and the
request's locale, and answers with the view's status and the headers Symfony sends
(`Content-Type: text/html; charset=utf-8`, `Cache-Control: no-cache, private`) over Laravel
Rust's other headers (a `429`'s `Retry-After`, the session cookies). Blade prints what a view
that extends another prints outside its sections before the layout, keeps the layout's last
newline and left-trims every view it renders (`View/Engines/PhpEngine.php:62`); MiniJinja drops
the first two, so the page adds them as fixed text and left-trims the whole: it is byte for byte
PHP's.

**The locale.** The page translates in the request's locale: the last `App::setLocale()` of the
request, else `config('app.locale')`. Laravel Rust's error handler gets the request as it was
before any middleware ran (a snapshot taken where the router starts: laravel-rust-http 0.1.4
`src/errors/boundary.rs:79-101`, `src/errors/mod.rs:352-389`; 0.1.5 `src/errors/boundary.rs:177-196`),
so a locale a middleware put in the request's extensions isn't there. `Locale::set` therefore
also keeps the locale in the request's context (`laravel::context::add_hidden`, which every clone
of the context shares), and `crate::lang::locale(request)` reads it from there first. Without
language files, `__($key)` in an error view prints its key, as PHP's translator does when no line
matches.

**Report.** The `error_pages` unit lists every view by name and where it came from (`views`), the
ones converted (`converted`), and gaps with file and line: a Blade construct the converter
doesn't cover, a `withExceptions` statement that changes how errors render and isn't translated
(then no page is generated: PHP's pages can't be followed), an exception class that renders
itself, and Symfony's page for a status without a view (Handler.php:1055) where the app's Symfony
isn't one whose page the generator has.

**Measured.** A synthetic Laravel 13.45 app (`php -S` with Laravel's `server.php`, `APP_DEBUG`
off; the `errors-app` fixture's sources: closures that `abort()`, a `Note` model bound by route,
a CSRF-protected `POST`, the app's own `errors/404` and `errors/4xx`, `lang/tr.json`, a
middleware that calls `App::setLocale('tr')`, the skeleton's `shouldRenderJsonWhen`) and the
crate generated from it (with the app's `vendor/`, so Laravel's own views) got the same 26
requests, once with `APP_LOCALE=en` and once with `APP_LOCALE=tr`; status, `Content-Type` and
the body after the harness's normalization (`text_lines` for HTML, JSON compared as values) were
compared. In each run the status was equal on 26 of 26, `Content-Type` on 25, and the body on 24,
22 of them byte for byte (every error page; the other two are JSON, equal as values):

| Requests | PHP | Rust |
|---|---|---|
| `abort(404)`, browser `Accept`, an unknown path (one and four segments), a missing `Note`, a non-numeric key: the app's `errors/404` (`Bulunamadı: Aradığınız sayfa burada değil.` with `tr`) | 404, page | 404, the same bytes |
| `HEAD` of `abort(404)` | 404, no body | 404, no body |
| `abort(403, 'No entry here')`, `abort(403)`: Laravel's `403` with the message, translated, or `Forbidden` | 403, page | 403, the same bytes |
| `abort(401)`, `abort(402)`, `abort(429)`, `abort(500)`, `abort(503)`: Laravel's views | 401, 402, 429, 500, 503 | the same, the same bytes |
| `abort(418)`: the app's `errors/4xx` (`getStatusCode()`, the message or a default) | 418, page | 418, the same bytes |
| `POST /notes` without a token: Laravel's `419` (Laravel Rust's own CSRF check) | 419, page | 419, the same bytes |
| `/tr/*` behind the `App::setLocale('tr')` middleware: `404`, `403` with a message, `500` in Turkish | the `tr` pages | the same bytes |
| `X-Requested-With: XMLHttpRequest` with `Accept: text/html` (not JSON for PHP) | 404, page | 404, the same bytes |
| `Accept: application/json`, `X-Requested-With: XMLHttpRequest` (JSON) | `{"message": ""}`, pretty | `{"message":""}`: equal as JSON |
| `GET /api/missing` (no route; `shouldRenderJsonWhen` says JSON) | 404, `The route api/missing could not be found.` (JSON) | 404, Laravel Rust's HTML page |
| `DELETE /missing`: the app's `errors/4xx` with the router's message | 405, `The DELETE method is not supported for route missing. Supported methods: GET, HEAD.`, `Allow: GET, HEAD` | 405, the same page with `Method Not Allowed`, `Allow: GET,HEAD` |

The two differences are Laravel Rust's: a path no route matches is JSON in PHP but Laravel
Rust's error handler renders HTML there (its `expects_json` sees no route: laravel-rust-http
0.1.4 `src/routing/request.rs:13-28`, and the page leaves JSON answers alone), and Axum adds the
`405`'s `Allow` to the router's placeholder response, which the error responders never see
(`src/routing/table.rs:700-708`, `src/errors/boundary.rs:99-103`), so the page can't rebuild the
router's message. Every error page also carries PHP's `Cache-Control: no-cache, private`; the
responses the page doesn't make (the two `200`s, `/` and `/notes/1`, and the JSON errors) lack
it, as Laravel Rust's responses do.

Since this measurement, the error handler also sends the JSON PHP's handler sends
([JSON error bodies](#json-error-bodies)), after asking `should_render_json` for every error, and
the router's own answers are PHP's ([The router's own answers](#the-routers-own-answers)): the
JSON row's bodies are equal byte for byte, `GET /api/missing` answers PHP's JSON, and
`DELETE /missing` has PHP's message and `Allow: GET, HEAD`. Every response a route answers now
carries PHP's cache headers too ([Cache headers](#cache-headers)), the two `200`s and the JSON
errors included.

### Cache headers

Every response PHP sends has a `Cache-Control`: Symfony 7.4's `ResponseHeaderBag` (`__construct`,
`set`, `computeCacheControlValue`) gives it `no-cache, private` when the app set no directive, or
`private, must-revalidate` when it set `Last-Modified` or `Expires`; when it set directives, them
parsed (`HeaderUtils::split` and `combine`: names in lower case, a repeated name's last value),
sorted by name and joined by `, ` (`getCacheControlHeader`, `HeaderUtils::quote`), plus `, private`
unless one is `public`, `private` or `s-maxage`. `Response::prepare` adds `Pragma: no-cache` and
`Expires: -1` to an HTTP/1.0 request's response whose `Cache-Control` has `no-cache` (and setting
`Expires` computes `Cache-Control` again: `private, must-revalidate` without directives), and drops
`Cache-Control` from an attachment for Internet Explorer before 9 over HTTPS, or makes it `private`
since symfony/http-foundation 7.4.28, 8.1.16 and 8.2.3. A cookie, the session's included, changes
nothing.

The same releases of symfony/http-foundation read a locale's region of three digits
(`getPreferredLanguage(['es-419'])` is `es_419`, not `es`), and keep a query's pairs in their order in
`fullUrl()` where PHP reads two names as one (`?a_b=1&a.b=2`). For all three the generated app answers
as the version in the app's `vendor/`, else its `composer.lock`, does (`symfony_rules.rs`); without a
version, as before those releases.

An error page the exception handler renders (`prepareResponse`) goes through
`toIlluminateResponse`, which copies the page's headers into a new response, the `Cache-Control`
its first header bag computed among them; from then on that value is the response's own. So over
HTTP/1.0 an error page keeps `no-cache, private` (with `Pragma` and `Expires`), where a JSON error
or a page a route answered gets `private, must-revalidate`.

The generated app does the same (`php_cache_headers` in `src/php.rs`) once per response, in the
route check's global half (`route_claim` in `src/route_check.rs`): every response a route answered,
an error's too, and Laravel Rust's router's own `OPTIONS` answers. An error page first takes its
computed `Cache-Control` as its own (`page_cache_control`, which `respond` in `src/errors.rs` calls
through `page_headers`), as PHP computes it twice. The router's `404` and `405`, which PHP sends
unprepared unless it renders a page, get theirs from the error handler
([The router's own answers](#the-routers-own-answers)). A file from `public/` stays without one, as
a web server sends it without PHP. `php/tests/fixtures/cache-control.json` is what PHP sent for 36
responses, `error_page` marking the error pages (written and checked on Laravel 13 and 12 by the
example app's `CacheControlTest`): both runtimes' tests carry it, and every app answers its
HTTP/1.1 cases in-process (`the_cache_headers_are_phps` in `src/boot.rs`).

## Replay: the generated app as a diff candidate

Every generated app has `src/replay.rs`, the Rust side of the differential test's ActAs shim
([diff.md](diff.md#5-the-contract-a-candidate-meets)), prepended to the global middleware. It
does nothing unless the process is a replay copy: `COGNATE_DIFF_REPLAY=1`, `APP_ENV` set and not
`production`, and a `.cognate-diff-replay` marker in the app's directory, in the PHP marker's
format. Then a request with a replay or bridge header (`X-Cognate-Replay-*`, `X-Cognate-Bridge-*`;
never the connector's own) must come from a loopback TCP peer, carry no
forwarding header and carry the marker's token (compared in constant time), or it gets `403`
with `X-Cognate-Replay-Diff-Error`; the headers are removed before the app sees the request.

- `X-Cognate-Replay-Act-As: <guard>:<id>` loads the user model by its key and logs it in for that
  request only, as Laravel Rust's test client `acting_as` does (laravel-rust-http's
  `RequestUser::acting_as`, which `laravel` doesn't re-export: the generated crate depends on
  `laravel-rust-http` for it). An unknown guard or user is `403`.
- On a forwarded path the replay goes on to PHP inside the signed forward envelope, and the PHP
  app's own shim checks and applies it.
- `X-Cognate-Replay-Now` freezes the generated code's clock for that request ([The clock](#the-clock)),
  as PHP's shim freezes Carbon's; the generated `cognate/cognate-diff.toml` sets
  `clock = "recorded"`, so every target runs at the time the test ran the request. It is applied
  only after every check above passed: a request that fails one is refused before the app runs,
  and outside a replay copy every replay header is ignored.
- `X-Cognate-Replay-Config` carries the config keys the recorded test changed before the request
  ([diff.md](diff.md#2-identity-replay-the-actas-shim)). The shim checks it after the other checks
  (a JSON object of dot keys; a secret key, by the same list as PHP's
  `ReplayGuard::SECRET_CONFIG_NAMES`, or a value that holds an absolute path refuses the request
  with `403`; a value's leading `{storage_path}` / `{base_path}` token becomes the app's own
  storage and base path, the base path as `laravel::config().app.base_path` made absolute) and
  runs the request with the overrides in a Tokio task-local value, like the clock, so two
  requests never see each
  other's config (`crate::replay::config_overrides()` / `config_override(key)`). The generated
  code's config reads see them: `crate::services::php_config()` sets each override into the tree
  as `config([...])` does (so `config('app.env')` in a handler, a middleware, an app function or a
  service, through `config_json`, `config_text` and the services' `config()`), and the error
  pages' `config('app.debug')` (`crate::errors::app_debug`). Not seen, as in PHP: `app.timezone`
  (PHP sets the zone at boot), `app()->environment()` (bound at boot), and the translator's
  locale (Laravel's translator keeps the locale it was built with, so the generated `Locale`
  doesn't follow an `app.locale` override). Not seen, unlike PHP: laravel-rust's own
  configuration (session, cookies, CSRF, the views' `app.name` and `app.url`), which it reads at
  startup. On a forwarded route (`http_forward`) the header's text goes on to PHP in the signed
  envelope (`ForwardReplay.config`), and PHP's shim parses and checks it as for a direct request.
  Not seen either: what the generated code reads from the environment itself rather than
  from the config tree, `QUEUE_CONNECTION` (`crate::queueing::target`, PHP's `queue.default`
  as `config/queue.php` writes it): run the candidate with the PHP copy's value. On the `database`
  driver the candidate writes to [its own tables](#the-database-queue), which its database needs
  too: run the migration `cognate_queue_tables` (Go: `cognate_go_queue_tables`) there, or a request that may send a job answers 501.
- `X-Cognate-Replay-Http-Fakes` (base64 of a JSON list) gives the request's HTTP client calls the answers
  the recording holds for them, in order, and refuses any other call
  ([Laravel's HTTP client](#laravels-http-client)); a replayed request without it gets no
  answers. A malformed value is `403`.
- The comparison tool sends `X-Cognate-Replay-Reconnect: 1` with the first authenticated
  replay request after it rebuilds the candidate database. On PostgreSQL,
  `DROP DATABASE ... WITH (FORCE)` terminates old connections. The Rust replay
  middleware calls `disconnect` for each connection name in the database manager
  before the handler runs. The Go replay middleware drains idle connections in the
  default writer pool. A stale connection in another pool can still affect a comparison.

```sh
cargo cognate diff recording --candidate-url http://127.0.0.1:8080 --candidate-db ... \
  --candidate-token <the marker's token> --config cognate/cognate-diff.toml
```

## The clock

`src/clock.rs` is the clock translated code reads: `now()`, `Carbon::now()` in a service,
`now()->format(..)`, `$date->isPast()`, and every timestamp a translated write sets
(`created_at`, `updated_at`, `now()` values). It is the system clock, except inside a replayed
request, where the replay shim freezes it at `X-Cognate-Replay-Now` (a Tokio task-local value scoped to
that request's future, so two requests never see each other's time).

- A time column's field is a `crate::clock::DbTime`: it binds what Eloquent's `fromDateTime()`
  writes, the app zone's wall clock without its fraction (`Y-m-d H:i:s`; `2026-01-02 03:04:05`
  in Europe/Berlin), and reads a stored value back in the app's zone (on SQLite from the stored
  text itself, which may carry an offset). A wall time in a gap moves forward, one in a fold
  takes the offset PHP picks. It serializes as the `Timestamp` it holds; the generated code
  reads that instant through `crate::clock::at()`.
- A time the generated code holds has no zone, and every one it makes is in the app's zone
  (`now()`, text read in it, a column's value), so `DbTime` writes the app zone's wall clock. PHP
  writes a Carbon's own wall clock, which differs only for a Carbon in another zone. No translated
  code makes one, and the runtime's tests pin that case. The Go runtime's `php.DBTime` writes a
  time's own wall clock, as PHP does.
- `created_at` and `updated_at` are declared as raw identifiers (`r#created_at`), which
  laravel-rust's `#[model]` derive doesn't stamp (it would bind its own UTC now). The generated
  code sets both on every write it translates, from this clock, which a replay can move.
- `config('app.timezone')` is read as PHP reads it (a constant, or `env('APP_TIMEZONE', ..)`),
  and PHP's `date()`/`format()` letters `d j m n Y y H G h g i s A a u v U P O` are written by
  `php_format`; another letter is a gap at generation time.
- PHP's `time()` isn't frozen by `Carbon::setTestNow()`: `php_rt::time()` reads the system clock,
  `php_rt::now_timestamp()` (Carbon) the frozen one (`php_rt::set_clock`, installed in
  `src/app.rs`).
- **Not carried:** work that isn't awaited inside the request reads the system clock: a task
  started with `tokio::spawn` or `laravel::task::spawn`, a queued job that runs later, an
  after-commit callback that runs after the response. Carried since v0.10: a job the request
  dispatches after the commit (`crate::queueing::run` re-enters the frozen time around it), since
  PHP's `sync` job runs at the commit inside the same request, under the same
  `Carbon::setTestNow()`. laravel-rust's own clock (session expiry,
  signed URLs, `laravel::now()`) can't be moved by an application: (a), see the paths above.

- **Carbon's arithmetic** (v0.12, `src/body_carbon.rs`, `src/clock.rs`): on a point in time
  (`Ty::Time`), `Carbon::now()` (`Illuminate\Support\Carbon`, `Carbon\Carbon`), `addMonths()` /
  `subMonths()`, `addDays()` / `subDays()` (and `addMonth()`, `subMonth()`, `addDay()`, `subDay()`), `copy()`, `lt()` / `gt()` / `lte()` / `gte()`,
  `toDateString()`, `toDateTimeString()`, `diffInMonths()` and `diffInDays()` follow nesbot/carbon
  3.13.2 on PHP 8.4's `DateTime` (timelib) in the app's zone: whole microseconds (what PHP holds);
  months overflow, Carbon's default (`Units::addUnit` with `rawAdd()` of a `CarbonInterval`: 31
  January plus one month is 3 March, timelib's `do_range_limit`); the wall time is kept and read
  back in the zone (a time a DST gap skips moves forward, an ambiguous one takes the earlier
  offset); `diffInMonths()` / `diffInDays()` are Carbon 3's signed floats
  (`Traits\Difference::diffInMonths` compares `Y`, `m`, then `dHisu`, then the fraction of the
  next month in days; `diffInDays` takes `DateTime::diff()`'s whole days, timelib's
  `timelib_diff_days`, then the fraction of the day between the two wall-clock day boundaries
  around it). `src/clock.rs`'s tests hold 48 cases PHP 8.4.28 printed; the full set (390
  additions, 120 differences, in UTC, Europe/Istanbul with its last DST year and New York's gaps
  and folds) matched bit for bit (chain `seed-clock1`).
- Carbon is mutable: `$d->addDays(1)` changes `$d`. The generated code holds a point in time as a
  value, so a method that changes its receiver is translated only on a receiver nothing else
  holds (`now()`, `Carbon::now()`, `->copy()`, or a chain of them); on a variable it is a gap
  ("Carbon method that changes a date another variable holds"). A count that isn't an integer
  (Carbon adds fractions by its own rules), a date given as text, named arguments: gaps.
- A time after 9999-12-30T22:00:00Z that a column holds (the last one jiff's `Timestamp` has)
  answers 501 on the Rust target where the row is read, whether or not the app's exception handler
  is translated. The Go target reads it as PHP does.
- A date beyond the years -9999..9999 (jiff's range; PHP goes on) answers 501 at run time (a
  [run-time guard](#run-time-guards)).

## Diff coverage: what the differential test judged

A route the generator calls complete (`routes.complete`: registered, every middleware mapped,
the body translated in full, in the code the target wrote) is still a candidate. It is accepted only when a recorded request
ran it and the differential test passed it. Generate once, run `cargo cognate diff` with the crate
as the candidate, then generate again with the diff's report:

```sh
cargo cognate generate path/to/app ... --out ../app-rust --diff diff.json
```

Each replayed request counts by what its answer measured ([diff.md](diff.md#reading-a-result-what-a-pass-measured)):
the success path (PHP answered `2xx` or `3xx`), the error path (`4xx`, as the test recorded it),
a refusal of what the test recorded as a success (the replay didn't reproduce the test), both
sides failing (`5xx`), a FAIL, a setup gap (the request failed in the recording for a setup
reason, such as a missing Vite manifest in the copy:
[diff.md](diff.md#setup-gaps-what-the-recording-copy-couldnt-reproduce)), or a request the harness
couldn't judge (unstable, skipped, an error). A setup gap is never a PASS, a FAIL or "both 5xx".
A route's class follows from its requests:

| Class | Meaning |
|---|---|
| `verified`, by `tests` | No FAIL, and a feature test's request passed on the success path. |
| `verified`, by `smoke` | No FAIL, and only smoke requests ([diff.md](diff.md#smoke-requests-routes-no-test-reaches)) passed on the success path. Counted apart: a smoke request isn't a test of the app's behaviour. |
| `verified_error_path_only` | No FAIL and no success-path PASS: only refusals were compared. |
| `fail` | At least one FAIL. |
| `setup_gap` | Requests, all of them setup gaps: not judged, because the recording copy failed them. |
| `not_judged` | Requests, none of them judged (both `5xx`, unstable, skipped). |
| `no_recorded_request` | No recorded request ran it. |

Every route unit gets `details.diff` (its class, `by`, and its requests by what they measured).
The report's `diff_coverage` sums them for complete routes (`complete`) and for the others
(`not_complete`, each with `setup_gap` among the classes; the split follows each route unit's
status in the finished report, so it matches `routes.complete` on every target), counts the requests (`requests`, with
`smoke`, `setup_gap` and `unmatched`: requests no route of the report answers), and lists the diff's `--only` globs when the run was filtered: routes
outside them weren't replayed. The terminal summary prints the same counts. A complete route
counts as accepted only as `verified` by `tests`; one verified by smoke requests only, or with no
recorded request, is listed as such, never counted as accepted.

## Proved, reviewed, decided

Some answers the generator must not guess. Today: who may submit an input whose routes carry no
`auth` middleware, and which classes a container resolution of a class computed at run time
(`app($x)`) can name ([below](#a-class-computed-at-run-time-appx)). The flow is the same for every
such question:

1. **Proved → generated.** The generator reads the code for a proof, and when it finds one it
   generates the answer and writes the proof into the report, with `file:line`.
2. **Not proved → reviewed.** Otherwise the generated code fails closed (an input's `authorize`
   returns `false`), the question goes to `needs_decision`, and the review list
   (`cognate/review.json`, the report's `review`) says what the generator found, why it isn't a
   proof, the decision it proposes, and what the code owner can change in the PHP so the next
   run proves it.
3. **Approved or fixed.** A human approves the proposal (a decisions file, below), or the code
   owner changes the PHP and generates again. Nothing else turns a refusal into an answer.

### Authorization the app's own middleware proves

An app's own middleware may authenticate the caller (an API key, a signed token) instead of
Laravel's `auth`. The generator proves it from the middleware's PHP (`src/derive.rs`):

- every route that reaches the input runs a middleware that qualifies;
- its `handle()` is translated in full (a stand-in can't be relied on);
- `handle()` ends with the only `return $next($request);`, and on the one path that reaches it
  there is at least one guard that refuses with 401 or 403 (`if (...) { abort(401, ..); }`,
  `abort_if(.., 403)`, `abort_unless(.., 401)`) and, after the first guard, a statement that
  records who the request is for (`$request->attributes->set(..)`) or starts its tenant
  (`tenancy()->initialize(..)`). No other statement returns or runs `$next`. A check in one of the
  class's own methods (its app parents' and its traits' included) that `handle()` calls as a
  statement is followed, with its own lines as evidence.

A proved input is `derived`: its `authorize` lets the request through only when one of those
middleware did (each translated middleware marks the request it lets through), and the report's
`derived` lists, per middleware, its file, its SHA-256 and the `file:line` of every guard and
record. The proof is made again on every run from the code as it is. `anyone` is never derived:
the generator only derives that a middleware authenticates.

### The review list

`cognate/review.json` (`cognate.review/1`) has one entry per question the generator couldn't
answer:

- `found`: what it read, route by route and middleware by middleware, with `file:line` (the
  guards it found, the records, the statement that broke the proof);
- `why`: why that isn't a proof;
- `proposed`: the decision it proposes, as a `cognate.decisions/1` entry: `middleware` with the
  middleware that refuse with 401/403 when every route has one, otherwise `authenticated`; never
  `anyone`. Its `by` says it is a proposal;
- `owner_fix`: what to change in the PHP so the generator proves it (put a guard before
  `$next`, record the caller, put an authenticating middleware on the route, ...).

The file's `decisions` object is a decisions file: after review, put your name in `by` and give it
to `--decisions`, or follow `owner_fix` and generate again.

Each entry has a `kind`: `authorization` (an input), `resolution` (a class computed at run time,
below) or `session_write` (a session key the code doesn't prove, below). An entry whose question is the project owner's to
answer has `proposed: null` and lists its `options` instead; it isn't in the `decisions` object.

### A write to the PHP app's session: `session_write` (v0.11)

The Rust app's sessions are its own ([compat.md](compat.md#sessions)), so a handler statement
that writes the PHP app's session (`$request->session()->..`, `session()->..`, `Session::..`,
`session([..])`) writes it through the bridge's `POST /_cognate-bridge/session/write`
([bridge.md](bridge.md#writing-the-php-session-session_write)), under these rules
(`body_session.rs`):

- **The keys are proved from the code.** A key is a literal, a class name (`X::class`, `self::class`),
  a class constant of the app's whose value is one of these, or text built from them with `.`,
  interpolation, `sha1()`, `strtolower()` and `strtoupper()`, computed by the generator as PHP
  computes it (`'login_staff_'.sha1(SessionGuard::class)`, the key Laravel's session guard
  `staff` keeps its user under, is a constant). Every proved key goes to `cognate/php/cognate-bridge.php`'s `session.keys`, the PHP
  side's allow list, with the `file:line`s that write it, and the handler unit lists the write
  under `bridged` (`session_write`, counted in `bridge.wired`). A key the code doesn't prove (read
  from the request, a variable, `static::class`) is a gap: the handler's guard prefix answers
  `501` from there, and a `session_write` review entry (`session:<file>:<line>`) says what was
  found, with no proposal: the code owner makes the key provable, or the route is forwarded. A
  pattern of keys is never allowed.
- **The writes.** `put($key, $value)` and `put([..])`/`session([..])`, `forget($key)` and
  `forget([..])` (and `remove()`/`pull()` whose value the statement drops), `regenerate()` and
  `migrate()` with a literal `$destroy`. A value is a scalar, a list or a map (the bridge carries
  JSON, and PHP's `json_decode(.., true)` gives back the same value); a model or a date would be
  stored serialized by PHP, which the bridge never carries: a gap. `flush()` and `invalidate()`
  would write every key, which no list of exact keys covers; `flash()`, `push()`, `increment()` and
  the others aren't translated: gaps.
- **When.** The writes are queued where PHP makes them (`crate::bridge::SessionWrites`, one per
  handler) and sent once, with PHP's order, when the handler has its outcome, as PHP's
  `StartSession` saves the session once after the action (also when the action threw: the
  routing pipeline renders the exception first). The body's database writes and transactions
  run before it, as in PHP. A handler that calls `regenerate()` and renders a view with a CSRF token
  (`@csrf`, `csrf_token()`) answers `501`: PHP prints the new token, which the app doesn't have yet.
  When PHP's session got another ID (`regenerate()`, `migrate()`, a
  new session that a `put` started), the answer carries PHP's session cookie, which the response
  sets; the `web` group's `EncryptCookies` encrypts it as PHP's does (the same `APP_KEY`,
  [compat.md](compat.md#cookies)). An outcome that is an error can't carry it: the session is
  written and the browser keeps its old cookie. With PHP's session on the web routes
  ([PHP's session and CSRF check](#phps-session-and-csrf-check-on-the-web-routes)) the request
  already names the session `php_session` touched, so a `put` never starts a second
  one, and `php_session` sends the new ID's cookie with the new token's `XSRF-TOKEN`.
- **Which session.** The one the browser's PHP session cookie names, never an ID the Rust app
  picks. Without one, a write that only forgets changes nothing.
- Only in route handlers: in one of the app's functions, a job or a command the statement stays a
  gap (no response to carry the cookie).

**`tenancy()->end()`** (v0.11) in a handler or one of the app's functions: stancl/tenancy's
`Tenancy::end()` fires `EndingTenancy`, then returns at once when no tenant is initialized. With
no listener of the app's on `EndingTenancy`, the generated `crate::bridge::end_tenant()` does
nothing outside a tenant. php-facts' `laravel.events` lists the app's own events only, so the
app's code is read instead: any mention of `EndingTenancy` under `app/` or `Modules/` other than an
import and an empty entry of stancl's event map (`Events\EndingTenancy::class => [],` in the
app's `TenancyServiceProvider`), or a wildcard listener that matches it, makes the statement a (b)
gap. Inside one, the rest
of the request would have to leave the tenant's connection, which the generated scopes can't (they
end with the future that holds them), so it answers `501` there: a runtime gap, unless no
middleware of the handler's routes starts a tenant and nothing before the statement in the body
does, in which case that path can't happen and the handler is translated in full.

### A class computed at run time: `app($x)`

`app($x)` and `resolve($x)` whose argument isn't a class constant (v0.8, `src/resolve.rs`) let
PHP choose the class when the request runs. The generator proves the set of classes from the code
or asks:

- **Proved.** The class is a method's answer (`app($format->renderer())`), the method takes no
  arguments, and the receiver's type is declared in the code: a typed property or promoted
  constructor parameter (`$this->formats->get(..)` and its declared return type), a parameter's
  type, `new X`, or a static call's return type, with one assignment to the variable. Every
  concrete class of the app that is that type (its subclasses, every implementation of an
  interface, `app/**` and `Modules/**` alike) answers the method with one `return X::class;`. The
  set is those classes, each with its `file:line`. A set of one is translated as `app(X::class)`.
  A set of several is a dispatch (v0.10, `body_resolve.rs`): the class string picks the class
  as Laravel's container does (case-insensitively, a leading `\` allowed), and the object is the
  one app interface every class that implements one has in common, as a boxed trait object. Each
  class is built as the container builds it: `new()` when its constructor takes nothing the
  container would resolve, PHP's `BindingResolutionException` when a required primitive
  parameter has no default (`Container::unresolvablePrimitive`, with Laravel's message), and a
  gap when a service provider binds it to something else or its dependencies would be built.
  A class the container builds that doesn't implement the interface is a gap too: the call on it
  fails later in PHP, which the dispatch doesn't follow.
- **Not proved** (a value from `config()`, a string built at run time, an implementation that
  computes its answer, a receiver whose type isn't declared): a `dynamic` (c) gap with
  `file:line`, a `needs_decision` question and a review entry (`kind: "resolution"`, unit
  `resolve:<file>:<line>`) that lists what was read and proposes the classes the generator found.
  A human approves the set (answer `classes`), bound to the file of the call and the files of the
  classes it was read from; or the code owner names the class (`app(X::class)`) or makes the value
  come from a method the generator can follow.

### Decisions: `--decisions`

A human's answers. Without an answer (and without a proof) the input's `authorize` returns
`false` and the report asks the question (`needs_decision`), with the code an answer must be
bound to (`binds`: the input's file and every app middleware on its routes, each with its
SHA-256). An answer takes precedence over a proof.

```json
{
  "format": "cognate.decisions/1",
  "decisions": [{
    "id": "D-1",
    "unit": "input:AdmitStoreInput",
    "answer": "middleware",
    "middleware": ["App\\Http\\Middleware\\ResolveClient"],
    "by": "who decided",
    "at": "2026-12-03",
    "binds": {
      "input": {"file": "app/Http/Controllers/AdmitController.php", "sha256": "..."},
      "middleware": [{"class": "App\\Http\\Middleware\\ResolveClient", "file": "app/Http/Middleware/ResolveClient.php", "sha256": "..."}]
    }
  }]
}
```

- `answer`: `authenticated` (`#[validate(authenticated)]`), `middleware` (the route's own middleware
  authenticates: `authorize` lets the request through only when one of the named middleware did,
  which each translated middleware records on the request), or `anyone` (`#[validate(anyone)]`).
  `anyone` is never a default: it is generated only from an explicit answer, and the report warns
  about each one.
- **Bound to the code.** When the input's file or a named middleware's file changed since the
  answer, the decision is stale: the input denies again, and the report's `needs_decision` entry
  says why (`stale`). A `middleware` answer also holds only when every route that reaches the input
  runs one of the named middleware and that middleware is translated in full.
- **Audited.** Every input that takes its authorization from a decision is listed in the report's
  `decided` (unit, decision, answer, by, at), and the generated input names the decision.
- The file is checked before anything is generated: the format, unique ids, one answer per unit,
  `by` and `at`, the hashes a `middleware` answer needs.
- **Resolutions** (`resolve:<file>:<line>`, [above](#a-class-computed-at-run-time-appx)): the answer
  is `classes`, with `classes: ["App\\..", ..]`; `binds.input` is the file of the call and
  `binds.classes` the classes' files (`{class, file, sha256}`). A changed file makes it stale.

## Validated inputs

Each inline `$request->validate([...])` (and `request()->validate`) is generated with its rules as
the app wrote them (`src/http/inputs/`), in PHP's order, and the generated `src/http/rules.rs` runs
them as Laravel's validator does:

- **On the value as the request sent it.** `7`, `7.0`, `"7"` and `true` stay different values.
  Validation never converts one: `integer` takes `"7"`, and `$data['count']` is then the text `"7"`,
  as in PHP. An answer that returns it sends `"7"`.
- **Field by field, rule by rule**, with `bail`, `nullable`, `sometimes`, the rules that run on a
  missing value (`required`, `present`, `filled`, `accepted`, ..) and Laravel's English messages.
  The second and third arguments of `validate()` (messages and attribute names) are read when they
  are literal arrays.
- **Nested keys** (`address.city`, `tags.*`, `lines.*.name`) are opened on the request's own data, and
  the validated array is put together as PHP does it.
- `Rule::enum`, `Rule::in`, `Rule::notIn`, `Rule::exists` and `Rule::unique` are read as the rules they
  stand for, `->ignore($model)` and `'unique:posts,slug,'.$post->id` included.
- Text is trimmed first, as the `TrimStrings` middleware does it: the same characters, and not under
  `password`, `password_confirmation`, `current_password` and the names the app adds.
- **What it doesn't follow answers `501`, and only when PHP would have run it**: another rule object, a
  closure, a key that starts with `*`, an argument or a kind of value that isn't covered. No rule is
  skipped. The report lists what can be told ahead of a request.
- `date` checks the calendar day. Both targets accept `Y-m-d`, `Y/m/d`, `m/d/Y`, `d.m.Y`, `d-m-Y`,
  `Ymd`, and English dates such as `31 Dec 2026` and `December 31, 2026`. A matching weekday may
  precede the date. A time may follow with minutes, optional seconds and fraction, AM or PM,
  and an optional `Z`, `UTC` or numeric offset. An impossible day or a word like `tomorrow`
  fails validation. Relative suffixes, week dates and named regions can answer `501`.
- `exists` and `unique` ask the default connection, for a column of a model the app has.
- `current_password` compares with the hash of the user the handler's guard gives, where the app keeps the
  session itself; with a guard's name (`current_password:api`) or in a bridged app it answers 501.
- An uploaded file a rule asks for by its key (`file`, `image`, `max`) is read with `hasFile()` and
  `file('cover')->store('covers', 'public')`: a local disk whose settings `config/filesystems.php`
  names, a PNG, JPEG, GIF, WebP or PDF by its content, under 40 random characters as PHP names it. A
  handler that also takes the whole request (`all()`, `has()`, `$request->title`) keeps its `501`.
- An app with validation lines in its own language files gets its accepted requests answered; a
  refused one answers `501`, because the message would be the app's.

A validated value the translated code uses as a number, a text or a boolean must have that PHP type,
or the request answers `501`. On its way to a column of whole numbers, or into a query on one, the
text of a whole number is taken too, as the database takes it. PHP's model still holds that text until
the row is read again, so a handler that shows it is followed: the JSON of a model it created has the
number as the request sent it, and so has what a `created` observer reads with `getAttributes()`. A
resource that doesn't read the column shows nothing of it. Where the text could be seen another way (the
JSON of an updated model, `getChanges()`, a service the model is given to), and for text the column would
change (`+1`), the request answers `501` before anything is written. When the code may
write a row before it reads the value, the type is checked right after the validation, so that this
`501` leaves nothing written. So are, before the first write, the conversions of a request's value
that have a `501` of their own: text for an integer, date or enum column, a password over 72 bytes and
the ids of a many-to-many write.

`crates/cognate-gen/tests/fixtures/rules.json` holds the answers of Laravel 13 (PHP 8.4) and
Laravel 12 (PHP 8.3) for the rules with values of every JSON type. The tests require each answer to
be PHP's or a `501` whose reason the test lists.

**Query values.** For ordinary `input()` reads, a form or JSON object supplies the first
value for each key. The query fills only missing keys, so a body value of `null` still
wins. On a bodyless `GET` or a `text/plain` POST with `?name=A`, `input('name')` reads
`A`. The same query fallback works with an empty JSON body or a JSON list.

Validation reads the same input. `authorize` sees the original request and runs first: a denial is
`403`. A browser's refused request redirects back with its input. When that input includes query
values and there is no form or JSON object to merge them into, the redirect is a
[documented `501`](#run-time-guards).

**Who may submit it** is derived from the middleware of every route that reaches the method:

- every route runs `auth` → `#[validate(authenticated)]`;
- every route runs `can:...` → a policy check; the `can:` middleware isn't wired to the generated
  policies yet, so the input implements `ValidatesRequest` with `authorize` returning `false`;
- every route runs one of the app's own middleware that the generator proves authenticates →
  `derived` ([above](#authorization-the-apps-own-middleware-proves));
- anything else (no auth middleware, a middleware that isn't proved, routes that disagree) →
  `needs_decision`: `authorize` returns `false`, the report asks the question with the routes and
  a hint, and the review list says what was found and proposes an answer.

**`anyone` is never generated by the generator.** It is a human decision, written in a decisions
file ([above](#decisions---decisions)).

## Handler bodies

A controller method or route closure is translated into a typed body IR and then into Rust, in
full or not at all: a half-translated body can't compile. A body that isn't translated is a
handler that answers `501 Not Implemented`, with a doc comment that names the PHP method and
every gap, with file and line. These are the inputs for the next translation round.

The translator covers:

- returns of arrays and scalars (JSON or HTML responses), `response()->json($x, $status)`,
  `response($text, $status)`, `response()->noContent()`, `redirect('/path')`,
  `redirect()->to(..)`, `redirect()->route('name')` and `to_route('name')`, with parameters
  too (v0.8: `['param' => $value]`, a list, or one value; text, integers and models, a model by
  its `id`), each value encoded as Laravel's `RouteUrlGenerator` encodes it (`rawurlencode`, then
  the characters it keeps: `/ @ : ; , = + ! * | ? & # %`) and a missing optional segment dropped
  with its slash; values the path doesn't name (PHP's query string) and a missing required one
  (PHP's `UrlGenerationException`) are gaps;
- `abort($status)`, `abort_if`/`abort_unless` on boolean conditions;
- `$x = ...` assignments, `if`/`elseif`/`else` on booleans, `foreach` over model lists;
- string concatenation and interpolation, comparisons and arithmetic on matching scalar types,
  `(string)`/`(int)` casts of scalars, `Str::uuid()`;
- route parameters (`string $id`, `int $id`) and route model binding (`Note $note` →
  a query by the parameter, a missing row PHP's 404 naming the path's text; an integer key is
  compared with that text as the database reads it, so `/notes/abc` is a 404 on SQLite and
  PHP's 500 on PostgreSQL, and `/notes/01` finds the row 1 on both), on the column PHP's
  binding queries as php-facts' `bindings` record it: the key, a route's field
  (`{post:slug}`) or the model's `getRouteKeyName()` when it returns a literal column, which must
  be a text column the model maps (the path's text is compared with it). A binding php-facts
  don't describe (no `bindings`, or no `middleware_expanded` to show `SubstituteBindings` runs),
  a route without `SubstituteBindings`, a child binding scoped to its parent, `withTrashed()`, a
  model that overrides `resolveRouteBinding()` or its siblings, a `getRouteKeyName()` that
  returns anything but a literal, and a parameter a `Route::bind()` or `Route::model()` binder
  resolves are gaps, never a lookup by `id`. An `int` parameter
  gets the path's text as PHP coerces it at the handler's call (Laravel's dispatcher has no
  `strict_types`, so a `declare(strict_types=1)` in the controller changes nothing): the whole
  text a number, blanks around it allowed (`007`, `+7`, `%207` are 7), a float or an integer
  past the int range read as a float and truncated toward zero where it fits an int (`1.5` is 1,
  `1e3` is 1000; PHP's deprecation for the fraction is only logged), and anything else (`7abc`,
  `0x1A`, `1e100`, `9223372036854775808`) PHP's `TypeError`, a 500, after the route's models
  are bound (a missing model's 404 comes first) and before a `validate()` at the top of the body
  (its 422 comes after). A request that leaves an optional parameter out (`maps/{map?}` on `maps`) gets
  what PHP passes: the route's `defaults()` value, else the parameter's own literal default
  (`string $kind = 'all'`, `int $page = 1`), or `null` (`?string $map = null`,
  `?int $page = null`) where the handler only concatenates or interpolates the parameter, takes
  it on the left of `??` or compares it with `null`. PHP
  binds route parameters by position: past what the container injects (the request, a service),
  the handler's k-th parameter gets the k-th value of the route's list, the domain's parameters
  first, then the path's, then the route's `defaults()` (`RouteParameterBinder`). The
  translation binds them by name, so a handler is translated only under positional equality:
  each of those parameters has the name of the route parameter at its position, and none is
  variadic. Any other handler answers **501**: one with its parameters in another order, one
  with fewer parameters than the route (`$b` on `{a}/{b}` gets `{a}`'s value in PHP), and one
  with route parameters on a domain with parameters. An action on several routes is translated
  once for each route parameter list (the domain's and the path's names, which of them are
  optional, the route's `defaults()`). A request that leaves an optional parameter out answers
  **501** (not translated here) when the route's defaults aren't its first optional parameters
  in URI order, for a model bound to an optional parameter, for any other default or use of
  `null`, and with php-facts files from before the routes' `defaults` were recorded;
- Eloquent: `Model::find`, `findOrFail`, `all`, and query chains
  (`query`/`where`/`orderBy`/`orderByDesc`/`latest`/`oldest`/`limit`/`take`, then `get`,
  `get([columns])`, `first`, `firstOrFail`, `count`, `exists`), model field reads, `load()` of
  generated relations;
- a first `$data = $request->validate([...])`, which runs once the route's models are bound;
- `view('name', [...])`: the Blade view is converted to MiniJinja (below), the data passed as
  JSON, and the relations the view reads on a model (`$note->user->name`) are loaded before
  rendering, since Laravel Rust panics on a relation that isn't loaded and Blade loads it lazily;
- `Str::random(n)`;
- `__()`, `trans()`, `trans_choice()` (with literal replacement arrays and an optional locale),
  `app()->getLocale()`, `currentLocale()`, `isLocale()` and their `App::` facade forms, and
  `App::setLocale($x)` as a statement ([Localization](#localization)).

Since v0.6 a body also reaches beyond itself (`src/body_app.rs`):

- **The request.** `$request->attributes->get('x')` / `has('x')` read what the app's translated
  middleware set (`set_attribute`), typed as the middleware set it (a model, an array value);
  `$request->input('k')` and `$request->query('k', 'default')` read as PHP does after its global
  `TrimStrings` and `ConvertEmptyStringsToNull`, and (v0.8) `$request->boolean('k')` is
  `filter_var(.., FILTER_VALIDATE_BOOLEAN)` on that value (`crate::php::filter_bool`: `1`, `true`,
  `on`, `yes` in any case, otherwise false). A later `validate()` runs at that statement.
  `$request->input('k')` written straight into an integer, text or boolean column, or answered as
  JSON, is the request's own value: `{"active": false}` stores false. A boolean column takes
  JSON's booleans and `1`, `0`, `"1"` and `"0"` (only booleans without a `boolean` cast); another
  value answers 501. `input('k', 'default')` gives the default only when the request doesn't have
  the key: sent empty or null, it is null, as in PHP.
  The handler passes the original request to
  [the generated validator](#validated-inputs) in `src/http/php_input.rs`.
- **Form requests** (`src/form_request.rs`). A handler that takes a class extending
  `Illuminate\Foundation\Http\FormRequest` is translated as the handler PHP runs: `authorize()`
  first (PHP's 403 `This action is unauthorized.` where it says no), then `rules()` with the class's
  `messages()` and `attributes()`, then the body. The route's models are found before both, and an
  `int` parameter is read after them. `$this` in the class is the request, and
  `$this->route('post')` the handler's bound `$post`. `$request->validated()`, `validated('key')`,
  `safe()->only([..])`, `except([..])`, `all()` and `safe()->key` are the validated input.
  `authorize()` is one `return` of a condition the generator translates, and the other three each
  return one literal array; an app parent's methods count. A `prepareForValidation()` whose
  statements are all `$this->merge([..])` runs before `authorize()`. Anything else in the class keeps
  the handler at 501 (`form request parameter`), naming it: another method (`withValidator()`,
  `after()`, `failedValidation()`, one of the app's own), a property
  (`$stopOnFirstFailure`, `$redirect`, `$errorBag`), a trait, an interface or an attribute, computed
  rules, two form requests in one handler, one in a constructor, and an app that calls
  `FormRequest::failOnUnknownFields()`.
- **`$request->merge([..])`** with a literal array of plain keys and scalar values. The values
  replace the input as they are: PHP trims text and turns empty text into null before the handler
  runs, so not here. What `validate()` or a form request returned before keeps the old value. A
  nested key (`'address.city'`), a computed or numeric one, an array as a value and a request with
  uploaded files answer 501.
- **Another parameter the container validates when it resolves it**: a class implementing
  `ValidatesWhenResolved` in a handler's parameters or the controller's constructor makes the
  handler answer 501. So does an app class whose source the app hasn't got, or whose parents leave
  the app at a class whose source it hasn't got: whether the container validates it isn't known.
- **The app's own methods** (`src/app_code.rs`): `$this->helper(..)` on the controller or an app
  parent, `$this->service->method(..)` and a parameter the container resolves (`TokenIssuer
  $tokens`) when the services translator can't run the method (Eloquent, models in its
  signature), `Model::staticMethod(..)`, `self::..` inside them, `app(X::class)->m(..)`. Each PHP
  method is translated once into a typed `async fn` (a `Request` parameter becomes
  `&mut Request`, models are model structs, arrays are array values, a `View`/`JsonResponse`
  return is a response), called where PHP calls it. A method that can't be translated makes its
  caller's statement a gap with the method's first gap as evidence; a method translated up to a
  guard prefix makes its caller stop where it stops (and is refused after a write).
- **`throw`** of the app's exceptions (`new X(..)` with literal arguments, `X::factory()`), as
  `crate::errors::Exception::app`, which the app's `withExceptions` callbacks render.
- **Eloquent.** Queries on models and through relations (`$model->relation()->where(..)`, `?->`
  included): `where` (two or three arguments; a column with an enum cast takes `=` or `!=` and one
  of the enum's cases, `Status::Open` or its text), `whereKey`, `whereNull`/`whereNotNull`,
  `whereIn`/`whereNotIn` with a list, `orderBy`, `latest`/`oldest`, `limit`, `lockForUpdate`,
  local scopes (`->inSeason()` and `Crop::ofKind($kind)`, inlined from `scopeInSeason` or from a
  protected `inSeason` with `#[Scope]`; the body only chains on its query, and an argument is a
  value that reads the same each time, of the type its parameter's hint names; conditions joined
  by `orWhere` stay in a group of their own, as Laravel keeps them), then `get`,
  `first`, `firstOrFail`, `count` (of every row the conditions match: PHP drops the order, and a
  limit doesn't change it), `exists`, `find`/`findOrFail`, `pluck('col')->all()`; `$model->delete()`,
  `Model::findOrFail($id)->delete()` and `Model::destroy($id)` with one key, each with the model's
  `deleted` observers (a `deleting` one, which can stop it, answers 501); `Model::create([...])`,
  `$parent->relation()->create([...])`, `firstOrCreate`, `$model->update([...])`, `increment`/
  `decrement`, `fresh()`, `refresh()`, attributes set on a model and written by `save()`
  (below), `wasRecentlyCreated` after `create()`/`firstOrCreate()`. Relation properties
  (`$order->customer?->country`) run the query where PHP loads them lazily. A model pinned to a connection (`getConnectionName()` returning a constant or
  `config(..)`) is queried on it, and on the current connection where that setting is absent, null
  or empty. An `env()` without a default there is a gap, and so is a value the files don't say (code computes
  it, or a package may give it): whether it has a name shows only when the application runs. Where
  the variable of an `env()` with a default is empty then, the query answers 501 and doesn't start
  (a job or a command fails with that error). A value is converted into its column's exact type (`i32`
  columns, `Option`, PHP's `encrypted` cast with the app key); an optional value compared with a
  NOT NULL column matches no row, as PHP's `where(col, null)`. An array value in a `where`, a
  `whereIn`/`whereNotIn` list or a write is bound as PHP binds it (`Connection::prepareBindings()`):
  a null as `NULL` (a `whereNotIn` list that holds one matches no row), a bool as 1 or 0, a number
  as its text; an array in a `where` answers 501. A model's observers run with its
  writes ([below](#transactions-jobs-and-model-events)).
- **PHP's values** (`src/php.rs`): `in_array` (strict and not), `empty`, `(int)` and `(string)` of
  array values, `??` with any default (`?? collect()` on a list of models), `+` on arrays,
  `is_string`, `===`/`!==` between an optional value and a value, PHP's truthiness of models,
  optional text and arrays in `if`, `&&`, `||`, `!`, `?:`; `bin2hex(random_bytes(n))`; a value
  passed to a `string` parameter under `strict_types` (`TypeError` otherwise), and the text PHP makes
  of a number or a bool passed to one, or returned as one, without it; PHP's warning and
  error on `null` (`$x->field`, `$x->method()` on a value that may be null).
- **Control flow.** `if ($x === null) { throw/return }` and `if (! $x || ..)` narrow `$x` for the
  rest of the block; a variable every branch of an `if`/`else` assigns is declared before it with
  the type the branches agree on; `abort_if`/`abort_unless` with a message; `$x ??= ..`;
  `tenancy()->initialize($tenant)` in a handler or a function returning a response (the rest of
  the block runs in the tenant, as in a middleware; when the rest can't be translated in full,
  its guard prefix runs there and answers 501 where it stops); `$model->load(..)`/`loadMissing(..)` as
  statements are no-ops (relation reads query where they stand), and JSON of that model answers
  501 afterwards ([Relations in a model's JSON](#relations-in-a-models-json)); `config('file.key')` reads the value PHP's
  config files give it (with translated services).
- **The tenant.** `tenant()?->getTenantKey()` and `tenancy()->initialized` read the tenant the
  bridge put around the request (`cognate::current_context("tenant")`: the translated tenancy
  middleware runs the rest of the request in `cognate::with_context`).

Since v0.7, what the body rules leave as a gap on PHP values is translated by the services
rules instead (`src/body_island.rs`, an **island**):

- **PHP's values by PHP's rules.** An expression or a statement over arrays, text, numbers and the
  app's value objects (`array_filter($a, fn ($v): bool => $v !== null)`, `isset($a['k'])`,
  `(int) $a['n']`, `array_map('intval', ..)`, `round($m * $scale, 2)`, `$a['k'] = ..`, a `foreach`
  over an array) is translated over `php_rt` (below), exactly as a service method would be. The
  parts only the body rules know (a model's field, the request's input, a validated input's key,
  a helper's result) are translated by them first and handed to the island as values; the body's
  variables enter as PHP values (a JSON value as `json_decode($json, true)` reads it) and the
  result comes back as a body value (an array as `json_encode` writes it). The body rules are
  tried first; an island only translates what they leave.
- **Only what is translated in full.** An island never calls a method of the app's classes that
  the services rules translated only in part, or one that reaches such a method through its own
  calls (it would answer `Cognate\NotTranslated` when it runs): that call is translated by the
  handler rules (one of the app's functions, `Settings::resolve($key)` querying a model, say) or
  stays a gap. A service a body calls directly is held to the same rule. What a method runs is
  read off its translated tree, where every receiver has a class: a parameter, a property, a local
  variable, another call's result, an enum's case. `new X()`, `app(X::class)` and a service the
  container injects run the constructor, and a call on an interface counts as a call of that
  method on every class that implements it.
- **`config()` with a computed key** (`config($key.'.ttl', 1800)`) reads what PHP reads: when the
  app has services, `crate::services::php_config()` carries every setting of the app's own config
  files (lists included), so a whole file or a branch of one comes back as PHP's array, in the
  file's order.
- **`config()`'s default** is the answer for a key the config files don't have, one under a text or
  past a list's end included; a key whose value is `null` answers `null`. A setting PHP computes
  (`strtoupper('made')`), and an array that holds one, answers 501. A computed key that leads into
  one of Laravel's or a package's config files gives the default when nothing in the app names it.
- **A PHP or Laravel function's arguments.** Named arguments take their places
  (`env(default: 'x', key: 'Y')`). An argument nobody reads (`count($a, 1)`, a depth or flags for
  `json_decode()`, a depth for `json_encode()`, headers for `response()`), a named one after a gap
  and a spread one answer 501 (`count() with an argument that isn't read`); PHP's own default written
  out (`json_decode($s, true, 512, 0)`) is accepted. The parameters each translated function reads
  are listed in `crates/cognate-gen/src/php_args.rs`: a function without an entry isn't translated.
- **The validation rule `distinct`** compares the items its `*` stands for, as PHP's `==` or, with
  `distinct:strict`, `===`. `distinct:ignore_case` answers 501.
- **The app's value objects in handlers.** An object of one of the app's classes whose methods
  never change it (`readonly` value objects, the services translator's structs) is a value a
  handler or an app function keeps (`Ty::Obj`): returned by a function (`: PriceTag`),
  passed as a parameter, read in later islands (`$tag->amount`, `$tag->label()`), checked with
  `instanceof`. `abort_unless($tag instanceof PriceTag, 404)` and `abort_if($x === null, 404)` narrow an
  optional value for the rest of the block. An object whose methods change it isn't kept: PHP
  shares it by handle, and a copy would diverge.
- **The container.** `$this->x` and `app(X::class)` give a body the object the container gives
  PHP: a singleton the app's service providers fill (below) as they leave it, or a new object of a
  value class whose constructor takes nothing.
- `$request->route('name')` (the matched route's parameter, `Request::route`), `$request->ip()`,
  `url($path)` (`laravel::url::to`: the request's scheme and host, as PHP's `UrlGenerator::to`),
  and a parameter's `array $x = []` default.

Since v0.9 the handler rules also translate:

- **Collections** (`src/body_coll.rs`). What a query's `get()`, a to-many relation read as a property
  (`$order->items`, PHP's lazy `$order->items()->get()`, through `?->` too) or a `map()` gives is a
  collection, and its methods follow Laravel's `Collection` on the items it holds. A collection of
  models is a list while its keys are `0..n`, and a list of `(key, model)` pairs once a method keeps
  keys that may no longer be (`filter()`, `take()`, `keyBy('column')`, where a later model with the
  same key replaces the earlier one in its place, as `$a[$key] = $m` does); `values()` gives the list
  back. `map()` gives the PHP array of its values, with the keys kept (a list or a map, as
  `json_encode` writes it), and `filter()`, `take()`, `values()` and `count()` on it are PHP's
  `array_filter`, `array_slice(.., true)`, `array_values` and `count`. Also `first()`, `get($key)` on
  keyed models (PHP's key normalization: `"7"` is `7`), `isEmpty()`, `isNotEmpty()`, `count()`
  (PHP's `count($models)` too) and `all()`. Callbacks are closures with the item (and its key) whose body is one `return`. A chain
  behind `?->` stops at the first `null`. A `foreach` over a list variable takes a copy (the list is
  read again later); a loop that writes the models of a list variable is a gap, since PHP's
  collection keeps the written objects.
- **Queries.** A grouped `where(fn ($q) => $q->where(..)->orWhere(..)->orWhereNull(..))` is one OR
  group ANDed with the rest, and so are the conditions of `Model::where(..)->orWhere(..)->get()`
  beside the soft delete's, as PHP groups them (an `orWhere()` on a relation's query stays a gap) (`IS NULL` on a NOT NULL column is never true, `IS NOT NULL` always is);
  a nested eager load (`with('items.product')`) is accepted when every segment is a relation of the
  model before it (relation reads query where they stand, so loading ahead changes nothing the body
  shows); a constrained load (a closure) stays a gap. `withCount('posts')` counts a has-many
  relation's rows (a many-to-many one on Laravel Rust only) and leaves out the ones PHP
  soft-deleted; the model's JSON has `posts_count` where PHP puts it. A condition, an alias
  (`posts as total`) or an order of the JSON's keys the target can't give is a gap.
- **Dates.** Text written to a date or timestamp column is parsed like Eloquent's `fromDateTime()`
  (`crate::php::date_from_text`). Calendar text uses the forms listed for the `date` rule.
  The column keeps the text's own wall clock to whole seconds. An explicit offset inside a
  local clock gap answers 501 when the column cannot preserve that clock. Eloquent treats
  eight digits as Unix seconds on write, even when `date` accepted the digits as `Ymd`.
  Text outside the supported forms can answer 501, so the report keeps the route partial.
- **Arrays.** `$a[$k1][$k2] = $v` and `$a[] = $v` on an array variable (`crate::php::json_set`:
  missing levels become arrays, a list stays a list while its keys stay `0..n`, `[]` takes the next
  integer key, writing into a scalar is PHP's `Error`), when the value needs the body rules (a
  translation, a model's field); `$a[$key]` with a computed key (PHP's warning, an
  `ErrorException`, for a missing key or a `null` array) and `$a[$key] ?? $default`.
- **Loops.** `while` and `for` (the parser writes `for` as `init; while (cond) { body; step; }`)
  whose body needs the body rules, without `break` or `continue`; `$i++`, `++$i`, `$i--`, `--$i`,
  `$i += $n`, `$i -= $n` on integers. A `foreach` over a literal list whose value names something
  looked up at run time (`$model->getAttribute($attr)`) is unrolled: the body once per value, in
  order.
- **Models.** `$model->getAttribute('name')` reads what `$model->name` reads, `null` for an
  attribute the model doesn't have; an attribute with an accessor, or a column the model leaves
  out, is a gap. In a `created`
  observer, `$model->getAttributes()` is the raw attributes PHP's model holds after the create:
  the given ones in order, the foreign key a relation's create sets, `updated_at`, `created_at`,
  then the new key, each as PHP keeps it (a date as `fromDateTime()`'s text); the create binds
  them for the observer, and a value PHP keeps as given in another type (text into an integer
  column), an array or decimal cast is a gap. In a ternary,
  `$x ? A : B` on a model that may be null and `$x !== null ? A : B` on any optional value (and `$text ? A : B`, by PHP's truthiness of
  text) read `$x`
  in `A` as the value it holds; `$x ? $query->get() : collect()` (or `[]`) is a list either way.
- **A PHP session guard's user.** `Auth::guard('name')->user()` in a handler or in one of the app's
  functions (an observer's service, say) is the PHP app's user on that guard, asked through the
  bridge with the browser's cookies (`crate::bridge::GuardUser`: its provider model's class, key
  and attributes), the default provider's guard included: the Rust app recognizes a user logged in
  to PHP through the bridge ([compat.md](compat.md#sessions)). No cookies, no call and no user. A
  function reads the cookies of the request it runs in (`src/request_context.rs`, a task-local value
  a global middleware scopes to the request; none outside a request, as PHP's console has no
  session; `request()->ip()` there reads the client's IP the same way). `getKey()`, `::class` and
  `getAttribute('x')` / `->x` read it; the attributes read are
  written into the generated `cognate/php/cognate-bridge.php` (`auth.attributes`), and a `$hidden`
  attribute, which the bridge never sends, is a gap. A guard user passed to an Eloquent `Model`
  parameter translates the method once for it.
- **`php_rt`** gains `array_flip` and `array_diff_key`.

Since v0.10 the handler rules also translate (`src/body_upsert.rs`; the events each path fires
are in [Transactions, jobs and model events](#transactions-jobs-and-model-events)):

- **The find-or-create family** on a model (`Model::updateOrCreate(..)`), a query
  (`Model::query()->firstOrCreate(..)`) or a relation (`$bed->seedlings()->updateOrCreate(..)`,
  which also sets the foreign key), as Laravel 13.45's `Eloquent\Builder` and
  `Relations\HasOneOrMany` run them. `firstOrCreate($attributes, $values)` and
  `updateOrCreate($attributes, $values)` find the row with `$attributes`, else create it from
  `array_merge($attributes, $values)` in a savepoint inside a transaction, reading the row
  another request inserted first on a unique index instead (`createOrFirst`); they run on
  laravel-rust 0.1.5's
  `first_or_create` (`src/model/write.rs:557-571`, `insert_or_first` at :693-711), which does the
  same. `updateOrCreate()` then fills a found row with `$values` and saves it: the update runs only
  when a value differs from the row's, with `updated_at`. Both arrays are evaluated once, in
  order, before the query; a find value that may be null, a computed key, a key given twice and a
  query with other clauses are gaps.
- **`firstOrNew($attributes, $values)`** bound to a variable: the found row, or a new model built
  in memory from `array_merge($attributes, $values)` (and a relation's foreign key), the other
  fields at their defaults, that isn't in the database. `$m->exists` tells the two apart;
  attributes set on it change it where they stand (in any block), and its `save()` inserts the
  new model with the attributes `firstOrNew()` gave and the ones the code set (with the
  timestamps), or updates a found one as `save()` does. Reading an attribute of a new model that
  neither `firstOrNew()` nor the code gave, before `save()`, is a gap (PHP reads `null`); so is a
  `save()` in another block than the `firstOrNew()`, and a model with a field a new model can't
  leave unset (a NOT NULL timestamp, an enum).
- **The change check** that decides whether a write runs (`save()`, `update([...])`, the fill of
  `updateOrCreate()`) compares as Eloquent's `originalIsEquivalent` does: integers and text by
  value, booleans by value when the model casts them to `boolean` (or PHP reads them from
  PostgreSQL, which returns booleans; on SQLite and MySQL an uncast boolean column is an integer
  PHP compares with the boolean the code set, a gap), and an `array`/`json` cast column as the
  decoded arrays with their keys in order (`crate::php::json_identical`: a list is the array with
  the keys `0..n`, `"7"` is the key 7, an integer isn't a float). Other types, a value written in
  another type than its column's (an array bound into an integer column, date text) and an
  `encrypted` column are gaps. When the update runs, each column is written only if it changed
  itself, as PHP writes `getDirty()`: what another request wrote to the rest since the model was
  read stays, and so does a value the row holds in another form (2 for `true`, JSON text with
  other spaces, a time with a fraction). The model shows the time it was given either way.
  `updated_at` keeps the row's value in the second it was written in, but the statement names it,
  which PHP's doesn't: a trigger on that column alone runs.
- **Row locks.** `lockForUpdate()`, `sharedLock()`, `lock()`, `lock(true)`, `lock(false)` and
  `lock('<clause>')` with `for update` or `for share`, each optionally `skip locked` or `nowait` (in
  any letter case), on laravel-rust's builder (`lock_for_update()`, `shared_lock()`,
  `skip_locked()`, `no_wait()`; `src/db/builder.rs:620-670`). Laravel's grammars write the same
  clauses (`for share` is `lock in share mode` on MySQL, as laravel-rust writes a plain shared
  lock), and neither writes one on SQLite. Any other clause (`for no key update`, `for key share`)
  has no laravel-rust counterpart: an (a) gap with that evidence.
- **`Model::count()`** and the other methods that run a query stand alone on the model
  (`Model::exists()`, `Model::first()`, `Model::firstOrFail()`, `Model::get()`), as Eloquent
  forwards them to a new query.
- **`$model?->method(..)`** of one of the model's own methods on a model that may be null: the
  method on the model when there is one, `null` otherwise (a method that returns a model that may
  be null gives it as it is). A method that writes the model is a gap there.
- **A package's model.** A write to a model whose class extends a package's model (not Laravel's
  own) is a (b) gap: the package fires its own model events around it. For stancl/tenancy's
  `Tenant` the evidence names its `$dispatchesEvents` (`vendor/stancl/tenancy/src/Database/Models/Tenant.php`)
  and `TenantCreated`, which the app's tenancy service provider maps to the jobs that create and
  migrate the tenant's database: only PHP runs them, and the bridge doesn't carry a write yet.

PHP truthiness of other types, mixed-type comparisons and relation reads that would lazy-load
(Laravel Rust panics on an unloaded relation) are never guessed in handler code: they are gaps.

**Measured (v0.7).** A pilot app's 103 recorded requests, replayed with `cargo cognate diff` on
PostgreSQL at the recorded time (`clock = "recorded"`):

| | success path PASS | error path PASS | PHP rejects what was recorded as a success | both 5xx | setup gap | FAIL |
|---|---|---|---|---|---|---|
| v0.5 (`clock = "real"`) | 15 | 11 | 21 | 17 | | 39 |
| v0.6, no decisions file | 16 | 21 | 3 | 17 | | 46 (19 answer 501, 27 denied by an input that needs a decision) |
| v0.6, a file of proposed answers | 20 | 30 | 3 | 17 | | 33 (32 answer 501) |
| v0.7, no decisions file | 22 | 30 | 3 | 17 | | 31 (30 answer 501, 1 is a second session guard the replay can't act as) |
| v0.7, the same file of proposed answers | 22 | 30 | 3 | 17 | | 31 (the same) |
| v0.8, no decisions file | 40 | 32 | 3 | 17 | (counted as FAIL) | 11 (7 answer 501; 3 answer 501 where PHP answers 500 too, because the test failed when it was recorded; 1 is the second session guard) |
| v0.9, no decisions file | 44 | 32 | 3 | 17 | 3 | 4 (3 answer 501; 1 is the second session guard) |
| v0.10, no decisions file | 47 | 32 | 3 | 17 | 3 | 1 (the second session guard) |

A success-path PASS has a 2xx or 3xx primary answer and equal database changes (after the
harness's noise filter). 23 of v0.5's 64 PASSes held only because the real clock had expired the
recorded tokens, so both apps answered `401`; at the recorded time PHP accepts them. In v0.7 the
pilot's six inputs behind its own API-key and launch-token middleware are derived (the generator
proves both middleware authenticate), so the run without a decisions file no longer refuses them;
the derived answers are the same as the proposed file's, and the two runs give the same results.
Every remaining FAIL but one answers `501`: a handler that isn't translated in full fails closed
(none answers `500`). The other is a route behind a second session guard, which the replay shim
can't log a recorded user in to (`403`). 90 of the 104 routes are complete
(v0.6: 88); 223/292 bodies and 3592/7535 expressions are translated (v0.6: 207/284 and
2648/6893). The services translated by rules print the same bytes as PHP on 327 of 327 cases. On a
second pilot (37 routes, 5 replayable requests) nothing changed: 5/5.

**Measured (v0.8).** The same 103 recorded requests, on the merged v0.8 (the last row above;
smoke requests are counted apart, below). The try/catch, app events and loops turned the 20
requests v0.7 failed with `501` on one controller's handlers into 18 success-path and 2
error-path PASSes; nothing that passed in v0.7 fails. Of the 11 FAILs, 7 answer `501` (handlers
not translated in full; their first gaps: a ternary whose branches have different types, a
timestamp column written from optional text, an eager load of a nested, constrained relation),
3 answer `501` where PHP answers `500` too: the page's test failed in the recording
copy itself (no Vite manifest there), so they measure the recording, not the translation (since
v0.9 the harness counts them apart, as setup gaps:
[diff.md](diff.md#setup-gaps-what-the-recording-copy-couldnt-reproduce)); and 1 is the second session guard, whose handler's session writes are now on
the review list (`session_write`, two entries). 93 of the 104 routes are complete (v0.7: 90);
230/302 bodies and 4326/8025 expressions are translated (v0.7: 223/292 and 3592/7535; v0.8 counts
an app function a guard prefix cuts as partial, not generated), and 3 methods of classes only
forwarded routes reach run in PHP. The services print the same bytes as PHP on 327 of 327 cases.

The same run with the pilot's 22 smoke requests (as a guest only: the app's seeders fail in the
copy, so no guard has a user): 8 pass on the success path, 13 on the error path, and 1 fails. That
one is a `Route::redirect`: PHP's `RedirectController` answers with the relative `Location` it was
given and Symfony's HTML body, laravel-rust's `route.redirect` with an absolute `Location` and no
body, so redirect routes need a handler of their own (written since v0.9:
[Redirect routes](#redirect-routes)). Diff coverage of the pilot's complete routes
(`--diff`):

| complete routes | verified by tests | verified by smoke requests only | error path only | FAIL | not judged | no recorded request |
|---|---|---|---|---|---|---|
| 93 | 20 | 8 | 14 | 1 | 17 | 33 |

The 17 not judged are an admin panel's pages whose tests start the tenant in the test process:
the replay can't, and both apps answer `500`. Of the 11 routes that aren't complete, 6 failed
(the FAILs above), 2 passed on their error path only and 3 have no recorded request.

On the second pilot (37 routes, all complete) the merged v0.8 passes every one of its 43 replayed
requests with no difference: its 5 test requests as in v0.7 (2 success path, 2 error path, 1
both `5xx`), and 38 smoke requests (19 routes, as a guest and as the first user: 23 success path,
15 both `5xx`, where the panel's pages answer `500` for the logged-in user in the recording copy
too). Before the Livewire prefix fix 6 of those smoke requests failed (the asset routes under the
copy's key-derived prefix); now they pass. Its coverage:

| complete routes | verified by tests | verified by smoke requests only | error path only | FAIL | not judged | no recorded request |
|---|---|---|---|---|---|---|
| 37 | 1 | 19 | 1 | 0 | 0 | 16 |

Of its 66 bodies 23 are translated (as in v0.7) and 34 more run in PHP: methods of services only
its admin panel's forwarded pages use. The 9 left are its 3 console commands, which take an
injected service in `handle()` (one also runs a computed `require`, a `dynamic` gap), and 6 methods
of services the Rust app's own code reaches (an Eloquent model in a signature, a JSON flag, `date()`).

**Measured (v0.9).** The same recording on the merged v0.9 (the last row above), and the same
smoke requests. Four test requests that failed with `501` in v0.8 pass on the success path: a
home page (two requests: nested arrays of translations, a function cut after an early return,
a model method that reads a translation by a computed key) and an API endpoint that creates
rows in a loop (two requests: a date column written from optional text, a `for` loop that creates
models, an observer whose service reads two session guards' users through the bridge and
`getAttributes()`). The 3 requests whose test failed in the recording copy (no Vite manifest) are
setup gaps now, counted apart (the "both 5xx" column keeps only requests both apps answer `500`
to on their own). Nothing that passed in v0.8 fails. Of the 4 FAILs, 3 answer `501`: one
endpoint's service picks a class computed at run time from a stateful registry (a method that
returns an interface; the classes it can name extend an app class), builds a value object that holds a collection of models and throws an exception whose constructor passes
more than a message to its parent; the fourth is the second session guard (`session_write`, a
decision for the project owner). The smoke requests: 9 success path, 13 error path, 0 FAIL (v0.8:
8, 13, 1): the `Route::redirect` route now answers like PHP's `RedirectController`. 93 of the 104
routes are complete (as in v0.8: the two endpoints above stay partial, one because a date text
only `strtotime()` reads answers 501 there, the other because a function behind an early return
is still cut); 246/314 bodies and 5293/8370 expressions are translated (v0.8: 230/302 and
4326/8025). The services print the same bytes as PHP on 327 of 327 cases. The pilot's queued
webhook job (Laravel's `Http` client) and one of its three commands are generated in full; the
other two commands stop at `updateOrCreate()`, `firstOrNew()` and a `firstOrCreate()` of an
observed model. Diff coverage of the complete routes:

| complete routes | verified by tests | verified by smoke requests only | error path only | FAIL | setup gap only | not judged | no recorded request |
|---|---|---|---|---|---|---|---|
| 93 | 20 | 9 | 14 | 0 | 0 | 17 | 33 |

Of the 11 routes that aren't complete, 2 are verified by tests (the two above), 3 passed on their
error path only, 1 has only setup-gap requests, 2 failed and 3 have no recorded request.

The second pilot passes all 43 replayed requests with no difference, as in v0.8 (tests: 2 success
path, 2 error path, 1 both `5xx`; smoke: 23 success path, 15 both `5xx`), with the same coverage
(37 complete: 1 by tests, 19 by smoke requests only, 1 on the error path only, 16 with no recorded
request). Its commands take their injected services now (69 bodies counted, 23 translated); they
stop at `Model::count()`, a model method the rules don't read yet and, in
one, the computed `require` (a `dynamic` gap).

**Measured (v0.10).** The same recording and smoke requests on the v0.10 branch (the last row
above). The three requests that answered `501` in v0.9 (one endpoint) pass on the success
path, with the same body and the same rows: its service picks an engine, a
class computed at run time from a stateful registry through a method that returns an interface
(typed dispatch over the classes the code names), builds a value object that holds a keyed
collection of models, and throws an app exception whose constructor passes more than a message;
the job it dispatches after the commit (`sync` in the copy) is translated too, runs in the tenant
the request runs in (stancl's `QueueTenancyBootstrapper`) and at the request's recorded time.
On the way three translation errors showed up that the report didn't: a flag set again in a
branch was folded to its literal (`foldable_vars`), a sync job ran on the central database, and
it read the system clock. Nothing that passed in v0.9 fails. The one FAIL left is the second
session guard (`session_write`, a decision for the project owner). Smoke requests: 9 success
path, 13 error path, 0 FAIL, as in v0.9. 95 of the 104 routes are complete (v0.9: 93);
278/334 bodies and 6696/8984 expressions are translated (v0.9: 246/314 and 5293/8370). The
services print the same bytes as PHP on 327 of 327 cases. Both queued jobs and one of the three
commands are generated in full; the other two stop at a write of a password column of a type
the rules don't write yet, a package's model (stancl's `Tenant`, (b)) and `->run()`, and at methods of a module class the
rules don't read yet. Diff coverage of the complete routes:

| complete routes | verified by tests | verified by smoke requests only | error path only | FAIL | setup gap only | not judged | no recorded request |
|---|---|---|---|---|---|---|---|
| 95 | 21 | 9 | 14 | 0 | 0 | 17 | 34 |

**The re-recorded first pilot (v0.10, apart).** The pilot was recorded again with the harness's
per-request config capture (a deferred provider's config read in a separate process,
`{storage_path}`/`{base_path}` tokens) and smoke requests for parameterized `GET` routes with
parameters from the seeded copy's first rows: 127 requests (24 smoke), which replay against the
same copy with no difference. Its new requests measure the recording, not the translation, so
they are counted apart:

| recording | success path PASS | error path PASS | PHP rejects what was recorded | both 5xx | setup gap | FAIL |
|---|---|---|---|---|---|---|
| v0.9's (103 + 22 smoke) | 56 | 45 | 3 | 17 | 3 | 1 |
| v0.10's (103 + 24 smoke) | 55 | 46 | 0 | 18 | 3 | 5 |

Of the five FAILs in the new recording, one is the second session guard; four answer `501` on
routes only the new recording reaches: the home page behind one of the app's own middleware
(middleware bodies aren't translated yet, and this one reads the tenant after `$next`), and
three requests of a demo controller (`getAttributes()` of a model the caller didn't just
create, a method of a service resolved through `app()`, a helper called with a value that
isn't one of the app's models, a service call that leaves arguments to their defaults, `getTenantKey()`,
`url()`). Its coverage: 95 complete routes, 21 verified by tests, 9 by smoke requests only, 15
on their error path only, 0 FAIL, 18 not judged, 32 with no recorded request (v0.9's recording:
34). Of the 33 complete routes with no recorded request in v0.9, the new smoke requests reach 2;
the rest aren't `GET` routes or take a parameter the smoke run can't fill from the seeded copy
(a plain `{id}`, a model with no row; the manifest's `smoke.errors` says why per parameter).

The second pilot passes all 43 requests of its v0.9 recording with no difference, as in v0.9
(tests: 2 success path, 2 error path, 1 both `5xx`; smoke: 23 success path, 15 both `5xx`).
Re-recorded (5 tests and 42 smoke requests), its 47 requests give 27 success-path and 2
error-path PASSes, 18 setup gaps (its panel's pages, which answer `500` in the recording copy
too) and 0 FAIL;
coverage 37 complete, 1 by tests, 21 by smoke requests only (v0.9: 19), 1 on the error path
only, 14 with no recorded request (v0.9: 16). 72 of its bodies are counted, 24 translated, 34
more run in PHP; its seed command now stops at `Model::query()->delete()`, `Cache::rememberForever()`
in a model method and `->random()`.

**Measured (v0.11).** The v0.11 branch on both pilots' recordings, each counted apart: the
first pilot's v0.9 recording (103 test requests and 22 smoke requests), its v0.10 recording
(103 and 24) and the same v0.10 recording with v0.11's smoke requests (103 and 62, the smoke
run's new methods, parameters and bodies). Nothing that passed in v0.10 fails, on any of them:

| first pilot | success path PASS | error path PASS | PHP rejects what was recorded | both 5xx | setup gap | FAIL |
|---|---|---|---|---|---|---|
| v0.9's recording, v0.10 | 56 | 45 | 3 | 17 | 3 | 1 |
| v0.9's recording, v0.11 | 57 | 45 | 3 | 17 | 3 | 0 |
| v0.10's recording, v0.10 | 55 | 46 | 0 | 18 | 3 | 5 |
| v0.10's recording, v0.11 | 60 | 46 | 0 | 18 | 3 | 0 |
| v0.10's recording + v0.11 smoke, v0.11 | 79 | 53 | 0 | 30 | 3 | 0 |

Of those, the smoke requests alone: v0.9's recording 9 success path and 13 error path; v0.10's
9, 14 and 1 both `5xx`; with v0.11's smoke requests 28, 21 and 13 both `5xx` (their tests'
requests: 51, 32, 17 both `5xx`, 3 setup gaps, as in v0.10's recording). The six FAILs that
v0.10 left now pass on the success path: the second session guard's route (the session write
through the bridge, [above](#a-write-to-the-php-apps-session-session_write-v011)), the home page
behind the app's own middleware that reads the tenant after `$next`, and the demo controller's
three requests. 99 of the 104 routes are complete (v0.10: 95); 308/354 bodies and 7602/9381
expressions are translated (v0.10: 278/334 and 6696/8984; v0.11 credits a `while` or `for`
body once, where v0.10 credited it twice, so the expression counts aren't comparable one to
one). The services print the same bytes as PHP on 327 of 327 cases. Diff coverage of the
complete routes:

| recording | complete routes | verified by tests | verified by smoke requests only | error path only | FAIL | setup gap only | not judged | no recorded request |
|---|---|---|---|---|---|---|---|---|
| v0.9's | 99 | 23 | 9 | 16 | 0 | 0 | 17 | 34 |
| v0.10's | 99 | 25 | 9 | 15 | 0 | 0 | 18 | 32 |
| v0.10's + v0.11 smoke | 99 | 25 | 15 | 16 | 0 | 0 | 18 | 25 |

Of the 32 complete routes with no recorded request in v0.10's recording, v0.11's smoke requests
reach 7; the other 25 say why in the manifest's `smoke.errors`: ids that live in Redis, a
Livewire component or file name with no value to fill, export and import tables the app doesn't
have, model tables with no row in the demo tenant, a registry key that isn't a table row, and a
route the testing environment doesn't register. The five routes still partial are four pages
whose views don't convert yet (a Blade `@php` directive, `Js::from()`, a model method called in
a view, and a view name computed over views none of which converts) and one write of a date text
only `strtotime()` reads, a run-time gap by design. Of the three commands, one is generated in
full; the setup command now writes the password column, creates the stancl tenant through the
bridge (class (b)) and runs `->run()`, and stops at `getChanges()` in an `updated` observer after
`updateOrCreate()` found its row and at a user model's `creating()` observer (an observer that
runs before the write); the module-sync command reads the module classes' methods and stops at
`getChanges()` after `save()` on a found row.

The second pilot passes all 43 requests of its v0.9 recording with no difference (tests: 2
success path, 2 error path, 1 both `5xx`; smoke: 23 success path, 15 both `5xx`; coverage 37
complete: 1 by tests, 19 by smoke requests only, 1 on the error path only, 16 with no recorded
request), and all 47 of its v0.10 recording (27 success path, 2 error path, 18 setup gaps, 0
FAIL; 1, 21, 1 and 14). With v0.11's smoke requests (5 tests, 58 smoke requests): 36 success
path, 6 error path, 21 setup gaps (its panel's pages, which answer `500` in the recording copy
too), 0 FAIL; coverage 1 by tests, 27 by smoke requests only, 3 on the error path only, 6 with
no recorded request (of v0.10's 14, the smoke requests reach 8). 72 bodies are counted, 24
translated. Its seed command now runs `Model::query()->delete()` and `->random()`, and stops at a
model method's `Cache::rememberForever()` over its relations (a `not_yet` gap with a review
entry that proposes `recompute`), `Carbon::now()->subMonths()`, `new Model([..])` and a model
method that saves with a unique code.

**Measured (v0.12).** The v0.12 branch on the same recordings, each counted apart, and on a
new recording of the first pilot. Every request replays as with v0.11, with no FAIL:

| first pilot | success path PASS | error path PASS | PHP rejects what was recorded | both 5xx | setup gap | FAIL |
|---|---|---|---|---|---|---|
| v0.9's recording, v0.11 | 57 | 45 | 3 | 17 | 3 | 0 |
| v0.9's recording, v0.12 | 57 | 45 | 3 | 17 | 3 | 0 |
| v0.10's recording, v0.11 | 60 | 46 | 0 | 18 | 3 | 0 |
| v0.10's recording, v0.12 | 60 | 46 | 0 | 18 | 3 | 0 |
| v0.10's recording + v0.11 smoke, v0.11 | 79 | 53 | 0 | 30 | 3 | 0 |
| v0.10's recording + v0.11 smoke, v0.12 | 79 | 53 | 0 | 30 | 3 | 0 |
| v0.12's recording (pages), v0.12 | 7 | 6 | 0 | 0 | 0 | 0 |

(Smoke requests within those, as in v0.11: 9 and 13; 9, 14 and 1 both `5xx`; 28, 21 and 13 both
`5xx`; the v0.12 recording has none.) The four pages v0.11 left partial are generated now (103 of
104 routes complete; the last one is the date text only `strtotime()` reads). The older
recordings can't judge them: two of the pages' success path is a setup gap there (they were
recorded without a Vite build, so PHP answers `500`) and the other two have no recorded
request. So the first pilot was recorded once more, apart from the others: the app's own feature
test of two of the pages and one feature test written for the recording (a tenant and a signed
token for each of the other two), with a Vite manifest that lists the three entries the views name (the app ships no
build; the manifest exists only in the recording's work copy, and the replay gives the Rust app
the same file). Its 13 requests: the four pages pass on the success path (seven requests, the
pages' `@vite` tags included: [Laravel's `Vite`](#views-blade-into-minijinja)) and on their
error path (six). All three commands are generated (v0.11: one). 321/362 bodies and 7742/9529
expressions are translated (v0.11: 308/354 and 7602/9381, which counted some expressions twice:
11 units reported more than they have, see [the report](#the-report-cognategenerate2)); no
decision is needed. The services print the same bytes as PHP on 327 of 327 cases. Diff coverage
of the complete routes:

| recording | complete routes | verified by tests | verified by smoke requests only | error path only | FAIL | setup gap only | not judged | no recorded request |
|---|---|---|---|---|---|---|---|---|
| v0.9's | 103 | 23 | 9 | 17 | 0 | 1 | 17 | 36 |
| v0.10's | 103 | 25 | 9 | 16 | 0 | 1 | 18 | 34 |
| v0.10's + v0.11 smoke | 103 | 25 | 15 | 17 | 0 | 1 | 18 | 27 |
| v0.12's (pages) | 103 | 4 | 0 | 0 | 0 | 0 | 0 | 99 |

The second pilot passes every request of its three recordings as with v0.11 (v0.9's: 25
success path, 2 error path, 16 both `5xx`; v0.10's: 27, 2 and 18 setup gaps; with v0.11's smoke
requests: 36, 6 and 21 setup gaps; 0 FAIL on each). Its model method's
`Cache::rememberForever()` now shares the PHP app's `database` cache store, so the `recompute`
decision v0.11 asked for is gone (no decision is needed); 32/77 bodies and 1544/4947 expressions
are translated (v0.11: 24/72 and 910/4291; `switch` and `for` statements v0.11 left unsupported
count now). Its seed command still stops at a model method that saves with a unique code (a
`catch` that falls through, `save()` on a model parameter, and a trait's `creating` closure that
sets an attribute) and at a pipeline service (an island closure that calls the service's own
method, `DB::table()` writes, `array_chunk()`); the reindex command at `chunkById()`.

**Guard prefix.** A body that isn't translated in full keeps the statements before its first gap
or its first write, whichever comes first, and answers `501` from there: validation, `abort()`,
`abort_if()` and the other guards answer like PHP, and the success path fails closed. A write is
any statement that calls a method that writes or sends (`create`, `update`, `save`, `delete`,
`sync`, `attach`, `associate`, `dispatch`, `lockForUpdate`, `transaction`, `put`, `send`, ...), a
facade that does I/O (`DB`, `Cache`, `Http`, `Mail`, `Queue`, `Event`, `Bus`, `Storage`, `Log`,
`Session`, ...), a function that does (`dispatch()`, `event()`, `session()`, `cache()`, ...) or a
constructor-injected service, unless the services translator translated every method of its
class (plain computation over PHP's values, no I/O; `body::php_writes`). Nothing before the cut
writes, so stopping there leaves the same state a 501 stub does. The unit stays `partial`, with the cut's `file:line`
and reason in its `details` (`cut`, `cut_reason`) and its reasons, and every gap from the cut on.
A guard-prefix route never counts in `routes.complete`: the differential test judges its error
paths, and its success path answers 501. A prefix is kept only when the body's first statement
is translated, no handler parameter is a gap, and the prefix doesn't already end every path.

### Relations in a model's JSON

PHP loads a relation on the model object, and the object's JSON shows it from then on. The
generated model holds the relations of `with()` and of `load()` used as a value
(`response()->json($post->load('comments'))`); those are in its JSON as in PHP's. JSON of a model
answers 501, naming the relation, when PHP loaded it another way: a read of the relation
(`$post->author`), or a `load()` in a loop, a closure or a function the model was passed to.
`$post->load('author');` as a statement of its own counts as the value when a query or the route
gave the model, the handler doesn't write it, and its last statement returns it. The check doesn't
look at the order of the statements: a read after the JSON counts too.

A condition on a loaded relation (`$post->load(['comments' => fn ($q) => $q->where(..)])`) is
translated as a statement of the handler's own block, and later reads in the handler see the rows it
let through. `loadMissing()` leaves a relation that a `load()`, a `loadMissing()` or a `with()`
loaded as it is, as PHP does. It answers 501, naming the reason, where PHP's object would carry the
condition further than the generated code does: in a method or an action, on a model with a second
name (`$same = $post`), when the model then goes to a method that reads the relation, on
`loadMissing()` of a relation the code read before, and on a path through such a relation. Names from
a variable or a call, and a relation with some of its columns (`author:id,name`), answer 501 too.

PHP shows the models of a many-to-many relation with their `pivot`: the two keys of the join
table's row. The generated JSON has it for a plain `belongsToMany()`, under the name `as()` gives
it too. With `withPivot()` or `withTimestamps()` the JSON answers 501.

PHP leaves out a loaded relation that the model's `$hidden` names, or that its `$visible` doesn't,
and a `pivot` the related model hides in the same way. The generated model would show it, so JSON
of such a model answers 501 and the report names the relation.

A column whose name the generated code can't use for a field (`key`, `load`, `first`, `get`) has
another field name (`key_column`); JSON, queries and writes use the column's own.

### Writes of a many-to-many relation

`$post->tags()->sync($ids)`, `attach()`, `detach()`, `syncWithoutDetaching()` and `toggle()` run
PHP's statements in PHP's order: `sync()` reads the current rows, deletes the ones that aren't
asked for and inserts each new one, and a row that stays isn't written again. As in PHP they open
no transaction of their own, so what ran before a failed insert stays unless the handler has one.
`withTimestamps()` sets both times on an insert.

The ids are a value of the request: `$data['tags']` or `$data['tags'] ?? []` of the validated input,
`$request->input('tags', [])`, a model or a model's key.

These answer 501: attributes for the join table (`attach($id, ['note' => 'x'])`, `sync([1 =>
[...]])`), a relation with `using()`, `wherePivot()` or keys that aren't integers, and a model with
`$touches`.

**Measured.** 44 requests in order against Laravel 13.46.0 and 12.78.0
(`crates/cognate-gen/tests/fixtures/band-skills.php`): status, JSON body and the rows left after
each request, on both targets.

### API resources

`new PostResource($post)`, `PostResource::make($post)` and `PostResource::collection($posts)`
returned by a handler, or put in the array it returns. The resource's `toArray()` is translated
where the resource is built, as the array it returns: `$this->title` reads the model,
`$this->whenLoaded('user')` is left out when the handler didn't load the relation, and a resource
inside a resource is written in place. Laravel's `data` wrapper, `withoutWrapping()`, `$wrap` and
`additional([...])` are followed, and so is the status given with `->response()->setStatusCode()`.

The generator must know which relations the model holds, so `with()`, `load()` and `loadMissing()`
are followed through the handler's own statements. A relation that may have been loaded another way
answers 501. These answer 501 too: a resource class with more than `toArray()` (`with()`,
`withResponse()`), a `toArray()` that isn't one returned array, `when()`, `mergeWhen()`,
`whenCounted()`, `whenPivotLoaded()`, `whenLoaded()` with a value, a `ResourceCollection` class, and
a resource of a model that `firstOrCreate()` or `updateOrCreate()` may have created, for which
Laravel chooses between 200 and 201.

**Measured.** 17 requests in order against Laravel 13.46.0 and 12.78.0
(`crates/cognate-gen/tests/fixtures/api-resources.php`): status and JSON body on both targets.

### Clauses a request asks for: `when()` and `like`

`->when($request->search, fn ($query, $search) => $query->where('title', 'like', "%{$search}%"))`
adds the callback's clauses when PHP finds the value truthy: not for a missing key, `""` or `"0"`.
The callback is one chain of `where()`, `whereNull()`, `whereNotNull()` and `whereKey()`, a group of
`orWhere()` too. `like` compares a text column with the pattern as it is, `%` and `_` in the
request's text included; it ignores case on SQLite and not on PostgreSQL, as PHP's query does.

`$request->key` reads the input as `$request->input('key')` does. It answers 501 in a route with a
parameter of that name, and for a multipart form without that text, where PHP gives the uploaded
file.

These answer 501: a third argument of `when()`, a value other than a variable or the request's own
input, other methods in the callback (`orderBy()`, `whereHas()`), and `like` on a column that isn't
text.

### Pages: `paginate()` and `simplePaginate()`

A query's page as JSON: returned as it is, in an array, or through `PostResource::collection()`,
whose answer has `links` and `meta`. The page is the request's `page` where PHP takes it as one (a
whole number of 1 or more), else 1; a page after the last one has no rows and the same totals. The
URLs keep PHP's form, and `withQueryString()` adds the request's other query values.
`onEachSide()` is followed, and `withCount()`'s counts are in each row. The size is the call's
argument, or the model's 15.

These answer 501: `cursorPaginate()`, `appends()`, `fragment()`, `withPath()`, `through()`, the
other arguments of `paginate()`, a page of a many-to-many relation or of a limited or locked query,
and a model with a `$perPage` of its own.

In a view, a page is looped over and `links()` prints Laravel's own Tailwind view. An app that
publishes a pagination view of its own or calls `Paginator::useBootstrap()` gets a 501 there.

**Measured.** 62 requests against Laravel 13.46.0 and 12.78.0
(`crates/cognate-gen/tests/fixtures/api-pages.php`): status and JSON body on both targets.

### JSON of a model the request created

`create()` gives PHP a model with the attributes it was given and what Eloquent adds: a relation's
foreign key, a `HasUuids` key, `updated_at`, `created_at`, the new `id`, in that order. Columns the
request didn't give aren't in its JSON, not even as null. The generated model is the whole row, so
its JSON is written from the list of columns PHP's model has; `refresh()` and `fresh()` have every
column in both. A row `firstOrCreate()` or `updateOrCreate()` found shows every column, one it
created only what it was given.

JSON of a created model answers 501 where the generator doesn't know that list, or PHP keeps the
given value in another form until the row is read again: `create()` with an array
whose keys aren't known ([below](#writes-of-a-validated-array)), a model with `$attributes` defaults, a model
`firstOrNew()` gave, an attribute set in a branch, a variable set in two branches, a second name for
the same model, and a model another function returns after it changed it. Reading a column the
create wasn't given is null in PHP; where the table has a default for it, the read answers 501.

A model returned from a route (`return $post;`) answers 201 when the request created it and 200
otherwise, as PHP's router does. Where it may be either (`return Post::firstOrCreate(..)`) the route
answers 501.

### What Eloquent adds to a write, and leaves out

A model's write is translated only when what Eloquent does around the given values is known. The
rules are read from the model's classes in PHP's order (the class, its traits, its parent), up to
Eloquent's `Model`, `Foundation\Auth\User` or `Pivot`; a parent or a trait of a package that isn't
in the checked list makes them unknown, and the write answers 501 with the reason
(`model_writes.rs`).

- **Timestamps.** A write stamps the columns PHP stamps: none with `$timestamps = false`, not the
  one whose constant (`CREATED_AT`, `UPDATED_AT`) is null. 501: a constant that names another
  column, a value that isn't a literal, a class that overrides `usesTimestamps()` or another of
  `HasTimestamps`' methods or writes `$timestamps`, and a stamped column the table hasn't got
  (PHP's query fails).
- **`$touches`.** A model with a non-empty `$touches` writes its parents' `updated_at` after a
  save: its `create()`, `update([..])`, `save()`, `firstOrCreate()`, `updateOrCreate()` and
  `forceFill([..])->saveQuietly()` answer 501 naming the relations. `increment()`, `decrement()` and
  a query's `update()` touch no parent in PHP and are translated.
- **Mass assignment.** `create()`, `update([..])`, `new Model([..])` and the values of
  `firstOrNew()`, `firstOrCreate()` and `updateOrCreate()` keep the keys the model fills
  (`$fillable`, `$guarded`; on Laravel 13 `#[Fillable]`, `#[Guarded]` and `#[Unguarded]` too, which
  Laravel 12 doesn't read) and leave the others out, as PHP does. The arrays have literal keys, so
  the choice is made when the code is generated; so has a validated array
  ([below](#writes-of-a-validated-array)), and any other array the code builds is a gap. A key is
  left out only when PHP can't do anything else with it: php-facts says the booted app neither lifts
  the guards nor makes a dropped key throw (`laravel.mass_assignment`), no code of the app calls
  `unguard()`, `reguard()`, `unguarded()`, `shouldBeStrict()` or
  `preventSilentlyDiscardingAttributes()`, and the value left out computes nothing (a literal, a
  variable, `now()`). Otherwise the write answers 501, as does one on a model that guards every key
  (PHP throws a `MassAssignmentException`), with a key the table hasn't got on a model with
  `$guarded`, on a model that overrides or calls what decides its fillable keys, or where
  model:show's `fillable` flag says otherwise. `firstOrNew()` looks for a key that isn't fillable and
  leaves it out of the new model; the same in `firstOrCreate()` or `updateOrCreate()` is a gap.
  `forceFill()`, an assignment, a query's `update()` and the foreign key a relation's write sets
  aren't filtered. With php-facts from before `laravel.mass_assignment`, a write whose keys are all
  fillable is translated and any other is a gap.

### Writes of a validated array

`create($data)`, `update($data)`, `fill($data)->save()`, `new Post($data)` with `save()` and a
relation's `create($data)` are translated where `$data` came from `$request->validate([...])` with
rules the generator reads. The keys are the rules' keys, so the fillable filter is applied when the
code is generated. A key without `required` may be missing from the request: PHP then leaves the
column alone, and so does the generated write; `null` sent for a `nullable` key is written as null.
The model's JSON shows only what was sent.

The array may be changed on the way: `$data['user_id'] = ..`, `array_merge($data, [..])`,
`[...$data, ..]`, `unset($data['x'])`, `Arr::only()` and `Arr::except()`, and
`$request->safe()->only([..])` or `->except([..])`. Any other way to build it answers 501.

A form sends text. Written to an integer column, `"5"` is 5, and text that spells a number otherwise
(`"05"`, `"5.0"`) answers 501. A column with an enum cast takes a case or text: text that is no
case's value, which `Rule::enum()` refuses first, answers 501.

Between `fill($data)` and `save()` the body may ask `if ($user->isDirty('email'))` and set other
columns to literals there, as in `$user->email_verified_at = null;`. It is one `UPDATE`, with those
columns in it when the asked one changed. An `else`, other statements in the block, or a column
`fill()` doesn't set answers 501, and so does `update($data, [..])` with options.

### How many rows a mass write wrote

`Model::query()->..->update([..])` and `->delete()`, and a many-to-many relation's `detach()`, give
the number of rows. laravel-rust takes SQLite's `total_changes()`, which also counts the rows that
triggers and the actions of foreign keys (`ON DELETE CASCADE`) wrote; PHP takes `changes()`, which
doesn't. Where the code reads the number, `crate::php::affected` runs the write in a transaction (a
savepoint inside another) on SQLite and asks that connection for its `changes()`. A number nothing
reads isn't asked for, and PostgreSQL, MySQL and the Go target count as PHP does.

### Soft deletes

Neither Laravel Go nor Laravel Rust has a query scope for `SoftDeletes`, so the generated code
writes the condition into each query: `deleted_at` is null in route model binding, `find()`,
`all()`, queries, `count()` and `exists()`, a relation's reads and queries, and eager loads.
`withTrashed()`, `onlyTrashed()` and `withoutTrashed()` change it as in PHP. `delete()` sets
`deleted_at` and `updated_at`, `restore()` clears the first, `forceDelete()` deletes the row, on a
model and on a query; `trashed()` reads the column. The `unique` rule counts deleted rows, as
PHP's does.

Every translated statement is checked: one that reads such a model without the condition answers
501, so a deleted row is never shown by a read the generator missed. That includes today
`Model::destroy()`, `load()` and, in the Go target, the eager load through a required key of a parent
that is soft-deleted; the Rust target reads that parent as null, as PHP does.
`firstOrCreate()` and `updateOrCreate()` look only at the rows that aren't deleted. The model stays in PHP when it is the app's user, or when it renames
`DELETED_AT` or has its own version of one of the trait's methods.

Your own code in the generated app has to add the condition itself.

These rules only take writes away. A write that fires a model event is translated only when the
listeners of that event are known and translated too ([model events](#transactions-jobs-and-model-events)); a query's
`update()` and `saveQuietly()` fire none.

The [write examples](../crates/cognate-gen/tests/fixtures/writes-app/cases.json) give the
translated and refused forms, with PHP's answers on Laravel 12 and 13.

### More handler rules (v0.10)

- **App exceptions whose constructor passes more than a message.** The constructors of an app
  exception's classes compose: the caller calls the nearest one, each passes its parameters or
  literals up with `parent::__construct(..)` (by position or name, the parent's defaults for the
  rest), each promotes its parameters into properties, and the top one's first argument is PHP's
  message (`exceptions.rs`). A constructor that computes what it passes is still a gap.
- **A query builder kept in a variable** (`$q = Model::query()->scope();`) whose later
  statements read it once on every path (one read, or one in each branch of a single ternary)
  is inlined there. PHP's builder is mutable, so a second chain on it would see the first one's
  `where()`: then it isn't inlined, nor when a variable the builder reads is assigned before the
  use, nor inside a loop.
- **`$request->integer('key', $default)`** (Laravel 13 `InteractsWithData::integer`):
  `intval()` of the input as `TrimStrings` and `ConvertEmptyStringsToNull` leave it, the default
  only when the request doesn't have the key (`input_value`, which also reads `key[..]=` as an
  array, the last pair winning, as `parse_str` does).
- **`$request->filled('key')`** (`InteractsWithData::filled`): the same input, there and not null or
  text `trim()` leaves empty; false and an empty list are values. Several keys are still a gap.
- **`mb_substr()`** in UTF-8, PHP 8's negative start and length rules (`crate::php::mb_substr`).
- **Writes to a model that may be missing** (`->first()`): `$m->increment()`, `decrement()` and
  `update()` run on the model, PHP's `Error` ("Call to a member function decrement() on null")
  when it's null; a field read on it is already PHP's `ErrorException`.
- **`increment()`/`decrement()` of a nullable column.** laravel-rust 0.1.5's `update!` arithmetic
  takes non-null columns only (`Increment<T>`/`Decrement<T>`, laravel-rust-database
  `model/write.rs:295-310`), so the string-keyed update writes `col = col + n` as Laravel's query
  does (NULL stays NULL), and the model gets PHP's `null + n`. The row's `updated_at` is set and
  the model's isn't, as in PHP (Laravel 13 `Builder::addUpdatedAtColumn`): the model's JSON shows
  the time it had. Other columns written with it (the third argument) answer 501, and so do
  `incrementEach()`, `decrementEach()` and the `..Quietly()` forms.
- **`getChanges()` in an `updated` observer** after `increment()`/`decrement()` (Laravel 13
  `Model::incrementOrDecrement`): the column it moved, as its new value, when the amount is a
  non-zero literal. After `update()` (its dirty attributes) it is still a gap.
- **`app(Singleton::class)->method()`** on a container singleton (or a value class) whose method
  the services rules translate in full runs in an island over `cognate_booted()`, as an injected
  one does.
- **A nullable model field checked in the branch's condition** (`if ($m->f !== null && ..)`, any
  conjunct of a chain of `&&`) is read as its value inside the branch (`.expect("checked against
  null above")`), when the branch only reads `$m`'s properties: a method call on `$m`, `$m` as
  an argument, a write to one of its fields or an `unset()` could change the field (PHP's
  objects are handles), and then it stays optional.
- **`$m->json['key'] ?? $default`** on a JSON column that may be null: PHP's `??` reads a null
  column as missing, so the default (`json_or`).
- **`Model::query()->..->get()->filter(fn)->each(fn ($m) => Job::dispatch(..))`**: the query runs
  once, then a loop over its models (the `filter` closure as the loop's condition), as for a
  variable that holds the models.
- **`$m->fresh()->loadMissing('rel')` as a value** (`$this->notify($m->fresh()->loadMissing('rel'))`):
  `fresh()` loads no relation (Laravel 13 `Model::fresh`, `with([])`), so it is `load('rel')`, the
  model with the relation loaded as PHP serializes it; when the row is gone, PHP's `Error` ("Call
  to a member function loadMissing() on null"). `loadMissing()` on another model is still a gap:
  what it loaded before decides what it loads now.
- **A value known at translation time** (`$has = $request->hasSession();` in a global middleware,
  or a literal `true`/`false`) folds the branches on it only when the variable is set once, by a
  statement at the body's top level, and is no `foreach`/`catch` variable (`foldable_vars`). A
  flag set again in a branch (`$oversize = $grams > 20000; if (..) { $oversize = false; }`) keeps its
  run-time value: before v0.10 its `false` was folded, every later read was `false` on every
  path, and the body still counted as translated in full.

### More handler rules (v0.11)

- **A `map()` callback with statements** (`function (Shelf $s) use ($x): ?array { $g = ..; if
  ($g === null) { return null; } return [..]; }`): the statements run in an async block per item
  (`crate::php::block`), so a query or a bridge call in them runs where PHP runs it; their
  `return`s give the item's value (the callback's declared type, or the one type all its returns
  give; a block that can end without one gives `null`, a JSON value). PHP's `use ($x)` copies:
  a callback that assigns a variable it uses is a gap.
- **Collections of values** (`body_coll.rs`): `flatMap(fn ($m) => [..])` on models is Laravel's
  `map()->collapse()` (`Arr::collapse`: the arrays merged by `array_merge`, integer keys
  renumbered, a later string key replacing the earlier one's value in its place, a value that
  isn't an array left out); `map(fn (string $x) => ..)` on an array value types the item by the
  callback's hint (`string` under `strict_types`: PHP's `TypeError` for another type; untyped:
  the value as it is); `unique()` is `array_unique($items, SORT_REGULAR)` (the first of each group
  of loosely equal values keeps its key; two numeric strings compare as numbers); `implode($sep,
  $array)` converts each value as PHP does (an array is the "Array to string conversion"
  `ErrorException`).
- **`get(['a', 'b'])` and the model's own methods.** Eloquent's `get($columns)` selects only those
  columns, so the models hold no other attribute (a read of another is `null`, or
  `MissingAttributeException` with `preventAccessingMissingAttributes()`). When a `map()` or
  `filter()` callback reads only those columns of its item, directly or through the model's own
  methods (and the `$this->x()` they call), the full models read the same values, so the
  callback runs on models: `->get(['title', 'price'])->map(fn ($b) => $b->priceTag())`.
  Anything else that names the item (passing it on, `toArray()`, a relation, an accessor) keeps
  the selection, a list of JSON objects.
- **Eager loads** (`->with('books.author')`): laravel-rust's eager loading (`.with(Shelf::books
  .with(Book::author))`, one `where fk in (..)` query per relation, as Eloquent runs them:
  laravel-rust-database 0.1.5 `src/model/relation.rs` `related_rows`), and a read of a loaded
  relation (`$s->books`, `$b->author?->name`, in the callback of a collection of such models too) reads what it
  loaded instead of querying. Before v0.11 each read ran a query of its own (`where fk = ?`),
  which returns the same rows in another order where PostgreSQL picks another plan: the first
  pilot's home page listed a relation's rows in another order than PHP.
- **`$tenant->getTenantKey()`** on a stancl/tenancy tenant model is its `id` (stancl's
  `Tenant::getTenantKey()` is `getAttribute(getTenantKeyName())`, and `getTenantKeyName()` is
  `'id'`, vendor/stancl/tenancy/src/Database/Models/Tenant.php:37-45), unless the app's class
  overrides either.
- **A translated service's method with arguments left to their defaults, named arguments and
  arrays**: positional arguments first, then named ones by parameter name, a parameter left out
  takes its PHP default (the catalog's Rust expression); an array argument is the value as
  `json_decode(.., true)` reads it. Named arguments written out of the parameters' order are a
  gap unless each is a plain value (their order of evaluation would change).
- **`mb_strtolower()` / `mb_strtoupper()`**: Unicode's full case mapping, the Greek final sigma
  included (PHP 8.3's mbstring), as Rust's `str::to_lowercase` / `to_uppercase`. A character PHP 8.3
  to 8.6 change differently stops the request ([Run-time guards](#run-time-guards)).
- **Redirects** answer like Laravel's `Redirector`: Symfony's `RedirectResponse`, its HTML page
  (`setTargetUrl()`), `text/html; charset=utf-8` and `Location` (`crate::php::redirect_response`;
  laravel-rust's `Redirect` has no body). `redirect()->away($url)` keeps the URL as given;
  `redirect($path)` and `->to()` make it absolute (`UrlGenerator::to`).
- **`back()`, `redirect()->intended()`, and what a redirect leaves for the next page**: `with()`
  with a key and value or an array, `withErrors()` with messages by field (and a bag's name),
  `withInput()` and `onlyInput()`, as Laravel leaves them in the session: the generated app's own.
  `back()` goes to the `Referer`, then to the session's previous page, then to `/`. A computed or
  dotted key, a flashed object, headers and `exceptInput()` are gaps. After a failed `validate()`,
  Rust answers 501 where the old input would have query values or the request names an error bag
  (`_error_bag`). Measured with 25 requests in
  order against Laravel 13.46.0 and 12.78.0 (`crates/cognate-gen/tests/fixtures/redirect-flash.php`).
- **`getAttributes()` in a `created` observer after `firstOrCreate()`, `updateOrCreate()` (also
  through a relation) and `firstOrNew()` + `save()`**: the attributes the create leaves, in PHP's
  order: the find's keys, then the values' new keys (`array_merge`), or for `firstOrNew()` the
  arrays' keys and then each attribute the code set, in the order it first set it (one set in a
  branch only when that branch ran); a relation's foreign key; `performInsert`'s `updated_at`,
  `created_at` and the new key. An `array` cast holds `json_encode()`'s text (`/` and non-ASCII
  escaped, `crate::php::php_json_encode`). A value given to an `encrypted` or `hashed` column,
  which PHP holds as the cast made it (the cipher text, the hash), is a gap. A model with
  `$attributes` defaults is a gap (they come first).
- **`view($name, [..])` with a name computed at run time** (`view($style->view(), ..)`): the
  candidates are the app's views whose names the expression's literal start and end allow (an
  app method's one `return` is followed: `return 'catalog::'.$this->kind;` allows `catalog::*`),
  each converted; the generated code renders the one the name names, answers 501 for a candidate
  that didn't convert (its gaps are listed as run-time gaps), and raises PHP's
  `InvalidArgumentException` (`View [x] not found.`, or `No hint path defined for [ns].` for an
  unknown namespace) for any other name. A computed name no view matches is a gap.
- **The app's own view namespaces** (`$this->loadViewsFrom($path, 'ns')` in a provider's `boot()`
  or `register()`, `view_ns.rs`): read from the providers php-facts lists, with the path spelled
  out in the code (literal text, `__DIR__`, `.`, `base_path()`, `resource_path()`, a property's
  default, a local variable assigned once, `parent::boot()` followed, `if (is_dir($path))`
  decided by the app's files). Laravel searches the app's `resources/views/vendor/<ns>` first;
  the generated crate writes the namespace's converted views to `resources/views-ns/<ns>` and
  registers it (`views.namespace(..)`); the Go target embeds the same directory. Before v0.11 every `ns::view` was a package's view.

### More handler rules (v0.12)

- **A view name a private method's parameter carries** (`return $this->face($code,
  'cards.front');` → `view($side, ..)`): when every call of the private method is
  `$this->face(..)` in its class (a private method can't be called from anywhere else; the class
  uses no trait, has no `__call`, and nothing names the method dynamically: `$this->$m()`, a
  callable, a string with its name) and the method never changes the parameter (no assignment,
  `++`, `unset`, `foreach` variable, reference, closure `use`, by-reference argument), the
  parameter's values are the literals the calls pass (a call that leaves it out gives its literal
  default). The candidates are exactly those views (concatenations and ternaries of such values
  too, at most 64), where v0.11 took every view the name's literal start and end allowed; the
  generated code names them in a comment with the call sites as evidence. A value the app has no
  view for raises PHP's `View [x] not found.` (a package namespace answers 501). Otherwise the
  v0.11 rule stays (the literal start and end), and the comment says so.

## Database connections and transaction errors

### SQLite and PostgreSQL connection settings

The generator reads the app's default connection in `config/database.php`, or the one named `sqlite`
or `pgsql` when the default is of another driver. Other connections aren't checked. Without one in
the file, it uses Laravel's own, as PHP does. Laravel's own files need no change and add nothing to
the report. MySQL has [a list of its own](#mysql-connection-settings).

| Setting | In the generated application |
|---|---|
| `prefix` | Empty. Another one stops the generation |
| `options` | Only `PDO::ATTR_PERSISTENT` and `PDO::ATTR_TIMEOUT`, which are reported. Another one stops the generation |
| `foreign_key_constraints` (SQLite) | Kept, with its `env()`. Without the setting PHP doesn't enforce foreign keys, and neither does the generated application |
| `journal_mode` (SQLite) | Kept ([Reads after writes](#reads-after-writes)) |
| `pragmas` (SQLite) | One that only changes speed or durability is reported. Another one stops the generation |
| `search_path`, `schema` (PostgreSQL) | Kept, with its `env()`. The first schema must be the first `--pg-schema` |
| `charset` (PostgreSQL) | `utf8`. Another one, or none, stops the generation |
| `timezone` (PostgreSQL) | `UTC`. Another one stops the generation. Left out, the server's own zone must be UTC (below) |
| `isolation_level` (PostgreSQL) | Left out. Any level stops the generation |
| `sslmode` (PostgreSQL) | With `require`, `verify-ca` or `verify-full`, the application stops at startup when DATABASE_URL has a weaker mode |
| `read`, `write` | Reported: set DB_READ_HOSTS or DB_WRITE_URL. A setting in them other than a server, a login or a database stops the generation |
| `busy_timeout`, `synchronous`, `transaction_mode`, `synchronous_commit`, `application_name`, `sslcert`, `sslkey`, `sslrootcert`, `pooled`, `direct` and others | Not used, and reported when the file sets a value |

Where `prefix`, `charset`, `timezone` or `isolation_level` is an `env()`, its default is checked when
the application is generated and the variable when it starts. When the connection isn't written out as
an array, the report says that these settings weren't compared.

Laravel's own file sets no `timezone`, so PHP's PostgreSQL session is in the zone of the server, the
database or the role. The generated application's is in UTC. It asks for that zone before it uses a
connection, a tenant's too:

- UTC, under any of its names such as `Etc/UTC` or `GMT`: nothing changes.
- Another zone: the application doesn't start, and the error names the zone. Write
  `'timezone' => 'UTC'` in the PHP connection and generate again, or set the zone to UTC with
  `ALTER DATABASE` or `ALTER ROLE`. Both change what PHP reads and writes, so check the stored times
  first.
- The server can't be reached at startup: the application starts, and the first connection asks.

The question takes a statement on each new connection in Laravel Rust, and one short connection for
each address in Laravel Go. A request adds none. When the zone of a running server changes, Laravel Go
notices it after a restart.

### Reads after writes

For a split default connection, both generated applications keep reading from
replicas after a write unless you set `DB_STICKY=true`. Set `DB_STICKY=false`
to keep ordinary reads on replicas. Reads inside a transaction still use its
connection. A write in one request does not change how a later request reads.

`DB_STICKY` is a deployment setting for the generated application. The generator
does not copy the effective value from the PHP environment. If `config/database.php`
sets `sticky` or builds the list of connections dynamically, check the effective
setting of the PHP default connection. With `DB_READ_HOSTS` set, the generated
application will then require an explicit boolean at startup. A connection without
read replicas needs no extra setting. Set the corresponding option separately for
any additional connections you configure in your own code.

A generated application on SQLite keeps the journal mode of the database file, as
PHP does. If `config/database.php` names a `journal_mode` for the `sqlite`
connection, each connection sets it. If the generator can't read that setting, or
`pragmas` names the mode, set `DB_JOURNAL_MODE` to the mode PHP uses: the
application requires it at startup. The Rust target reads the mode from the file
when it starts, so don't change the file's mode while it runs. If the file's
header can't be read as SQLite's, the Rust application stops at startup. Unlike
PHP, a generated application creates a missing file.

A plain `fresh()` or `refresh()` reads the parent row on its writer. A missing
row gives `null` for `fresh()` and a model-not-found response for `refresh()`.
After `refresh()`, the application loads the same top-level relations again from
the new row's keys. These queries follow the ordinary read rules above. A query
outside the reload does not inherit the writer selection. A request for extra
relations through `fresh([...])` is still a reported gap.

### Lost database connections

When the server closes a pooled connection, as a database restart does, both generated applications
run the query once more on a new connection. PHP's `Connection` does the same, for reads and for
writes. If the database committed a write and the connection dropped before the answer arrived,
the second run applies the write again, in PHP as in the generated applications. Protect a write
that must not repeat, such as creating an order, with a unique index.

- **Inside a transaction** nothing is repeated. The query fails, the transaction rolls back and the
  request ends with a `500`, as in PHP.
- **Starting a transaction** on a lost connection succeeds as in PHP: the application connects
  again and repeats the `BEGIN`, once. Nothing of the transaction has run at that point. Laravel Go
  0.5.0 doesn't repeat it, so the generated Go code calls `php.Transaction` and
  `php.TransactionValue` (`php/transaction.go`) instead of `db`'s. They don't repeat the callback,
  a `COMMIT` or a savepoint, nor a `BEGIN` that failed for another reason. A PHP process has one
  connection and a Go application a pool: when many requests arrive right after a database
  restart, the second `BEGIN` can meet another closed connection, and that request gets a `500`.
- **Reading rows one at a time** (`cursor()`) isn't repeated once the query runs in the Rust
  application. PHP repeats the query, but not after its first row.

### PostgreSQL errors caught inside a transaction

A statement that violates a unique constraint or exceeds a column's length can
abort a PostgreSQL transaction even when the closure catches the exception and
returns normally. PostgreSQL rolls back the changes when the caller tries to commit.

In the Laravel 12 and 13 checks, `DB::transaction()` returned the closure's value,
the request returned `200` and the after-commit callback ran. The generated Rust
and Go applications reported the failed commit with `500` and skipped the callback.
None of the applications persisted the attempted changes. On a successful commit,
all four applications ran the callback once.

Catching the exception outside a nested `DB::transaction()` lets the inner transaction
roll back to its savepoint. The outer transaction can then commit on all four paths.
Catching the error outside the entire transaction also gives PHP's result.

A `catch (QueryException $e)` handling either database error takes a separate path.
The generated code returns `501` and rolls back because it cannot reproduce that
exception as PHP raises it. The checks above exercise translated catches for
`UniqueConstraintViolationException` and `Throwable`.

For PostgreSQL, the generator marks an otherwise complete handler and its routes
`partial` for two specific catches. The handler must contain a top-level
`DB::transaction()` on the default connection outside a tenant. A `try` directly
inside its closure runs just one `Model::create()` statement. A single catch for
`Throwable` or `QueryException` immediately returns a scalar literal, `null`
or no value. The report gives the reason on each affected unit and a warning
for each route. Check other catch types and control flow separately.

## Transactions, jobs and model events

**`DB::transaction(function () use (..) { .. })`** (v0.7) is translated where it stands: returned
from one of the app's functions, assigned (`$order = DB::transaction(..)`) or run for its effect,
with a closure or an arrow function. The closure's statements are translated by the same rules,
inside `laravel::db::transaction(async |_| -> laravel::Result<T> { .. })`:

- the closure sees the variables it `use`s (an arrow function, every variable); its `return`s give
  the transaction's value, typed by the closure's return type or by what it returns;
- the callback's queries on the default connection belong to the transaction
  (laravel-rust-database 0.1.5 `src/db/transaction.rs`: `run_once` runs the callback in
  `callbacks::scope(transaction.frame(), ..)`), so a `throw`, an `abort()` or a failed query rolls
  everything back and goes on up, as PHP's `ManagesTransactions::transaction` rethrows after
  `rollBack()`;
- a model the closure writes is the caller's (it borrows it), as PHP's closure shares the
  object; a `use`d variable the closure assigns is a gap, since PHP changes only the closure's
  copy;
- `$attempts` above 1, a closure that takes the connection, and returns of different types are
  gaps.

**Jobs.** `X::dispatch(..)`, `dispatch(new X(..))`, `X::dispatchSync(..)` and `dispatch_sync(..)`
of a queued job the generator generates (`app/Jobs`, `ShouldQueue` or `ShouldQueueAfterCommit`),
with `->afterCommit()`, `->beforeCommit()`, `->onConnection('..')` and `->onQueue('..')`, build the
generated job from the constructor's arguments and call `crate::queueing::dispatch`. Where the
job runs is decided at run time, by PHP's production rules (Laravel 13
`Queue::shouldDispatchAfterCommit`, `Queue::enqueueUsing`, `SyncQueue::push`) and the app's
`config/queue.php` (the connection the job names, else `queue.default`; each connection's driver
and `after_commit`, with `env()` read by PHP's rules):

| PHP | Generated |
|---|---|
| after commit: `ShouldQueueAfterCommit` (unless `$afterCommit` is `false`), the job's `afterCommit`, else the connection's `after_commit` | held until the transaction commits, dropped when it rolls back, run now outside one (`laravel::db::after_commit`). What a `sync` one throws leaves `DB::transaction()` as it was thrown (`crate::errors::Exception::committed`), not as the `AfterCommitError` laravel-rust wraps it in |
| the `sync` driver | run in place, in the caller's transaction (`laravel::queue::dispatch_sync`: the job's context keeps the caller's transaction, laravel-rust-core 0.1.5 `src/context/mod.rs:656-661`), so a rollback undoes what it wrote |
| the `deferred`, `background` and `failover` drivers | 501, before the job goes anywhere: PHP runs the job after the answer and only when the answer's status is below 400 (`deferred` in its own process, `background` in one it starts), or tries a list of connections in turn, and Laravel Rust's queue does neither (below) |
| the `database` driver, outside a transaction | pushed now to laravel-rust's connection of the same name (`laravel::queue::dispatch(..).on_connection(..)`), in [the app's own tables](#the-database-queue) |
| the `redis` driver | pushed now, also inside a transaction, where a rollback leaves the job in the queue, as in PHP: in [keys of the app's own](#the-redis-queue) |
| `sqs` and any other driver | 501, before the job goes anywhere: the generated app has only the `sync`, `database` and `redis` drivers |
| the `database` driver, inside a transaction | written now, as in PHP: in the transaction when the jobs are on its connection, so a rollback (a savepoint's too) takes the job back; on another connection at once, where a rollback leaves it. laravel-rust itself holds every dispatch until the commit (laravel-rust-queue 0.1.5 `src/queue/dispatch.rs:173`), so `src/queue_within.rs` has a queue driver that writes laravel-rust's row in the caller's transaction |

The jobs' connection is the `connection` of the queue connection `database` in `config/queue.php`: a
literal or `env()`; `null` is the current default connection, which in a tenant is the tenant's. The
row still goes to the central table, as the generated app has one worker. A computed `connection`
leaves open whether the row belongs to the transaction, and that path alone answers 501 (a [run-time
guard](#run-time-guards)): a dispatch that isn't after commit for every connection and doesn't name
`sync`, and can run inside a transaction, then makes its unit `partial` with an (a) gap (`job pushed to a queue inside a
transaction`), though its body is translated in full: inside a `DB::transaction()` closure, or in
one of the app's functions, which a caller may run inside one (the gap then reaches the callers
that do, and stays the function's own). A handler's own statements run outside a transaction, and a
job that always goes to a `redis` connection has no such gap. In the `testing` environment
laravel-rust sends every job to the default connection, so a `database` job sent inside a transaction
answers 501 there unless the test makes `cognate_within` the default.
A route whose handler has the gap doesn't count in `routes.complete`. The job's connection
must exist in Laravel Rust's queue configuration under PHP's name (`database`, `sync`, or any
`redis` connection of `config/queue.php`), or the request answers 501. `crate::queueing::in_transaction()` tells a transaction from none by registering a
no-op `after_commit` callback (it runs at once only outside one).

**What the app's files already say is in the report.** A route whose code sends a job the generated
app can't send isn't `generated`: a job on a driver other than `sync`, `database` and `redis` (an
unset `QUEUE_CONNECTION` without a default is PHP's `null` driver), on a `database` connection of
another name than `database`, on a Redis connection that isn't read, on a stancl/tenancy `central`
connection, or a job whose own code isn't translated. Such a unit is `partial`, and its gap says so;
where only an `env()` default leads there, the gap names the variable that may choose another
connection. The same holds for a job that a `sync` job sends in the request, and for one a middleware
of the route sends. What only the database or the environment's values say (a table that isn't
there, a Redis host that isn't one) is a 501 at run time.

<a id="the-database-queue"></a>
**The `database` queue.** The generated app keeps its jobs in tables of its own and never reads or
writes PHP's `jobs`, `failed_jobs` and `job_batches`. The two layouts differ (Laravel Rust stores
times as timestamps, PHP's `jobs` as integers), and so do the payloads: PHP's holds a `serialize()`d
command, Laravel Rust's the job's fields as JSON. `src/queue_tables.rs` names the tables:

| PHP | Generated for Laravel Rust | Generated for Laravel Go |
|---|---|---|
| `jobs` | `cognate_jobs` | `cognate_go_jobs` |
| `failed_jobs` | `cognate_failed_jobs` | `cognate_go_failed_jobs` |
| `job_batches` | `cognate_job_batches`, `cognate_job_batch_jobs` | `cognate_go_job_batches`, `cognate_go_job_batch_jobs` |

- **A Rust and a Go app in front of the same PHP app** each have their own tables, so they can share the
  database and the `.env`. Laravel Rust and Laravel Go can't run each other's jobs either: run a worker for each.
- `COGNATE_QUEUE_PREFIX` replaces `cognate_` (the Go app still adds `go_`); an empty value keeps it. In a table's name
  each character other than an ASCII letter, a digit or `_` becomes `_`: `acme:` gives `acme_jobs` (`acme_go_jobs`), and so
  does `acme_`. **The names of the tables must differ** between all apps on one database: two PHP apps need prefixes that
  differ after that, and so do a Rust and a Go app with prefixes of their own. With `acme.go:` a Rust app would have the
  `acme_go_jobs` of a Go app with `acme:`, so it doesn't start with a prefix that ends in `go_`, `go:` or the like. Nothing
  stops the others: `acme_go_failed_` gives a Rust app the Go app's `acme_go_failed_jobs`, and `acme_go_job_batch_` its
  `acme_go_job_batch_jobs`. Start a prefix with a letter
  or `_`: the Rust app takes no table whose name starts with a digit. Redis keys keep the prefix as it is.
  `DB_QUEUE_TABLE` and
  `DB_QUEUE_FAILED_TABLE` aren't read: a shared `.env` has PHP's names in them.
- The migration `0001_01_01_000001_cognate_queue_tables.rs` (Go: `0001_01_01_000001_cognate_go_queue_tables`) makes the four tables and touches no
  other. `<app> migrate --force` runs it, on [PHP's database](#the-base-migration) too. The Go app then says, that one
  time, how many rows are left in the tables of 0.1.0-beta.1, `cognate_jobs` and `cognate_failed_jobs`: a Rust app's own jobs are among them. An app whose routes
  send jobs on this queue doesn't start without the tables, and names that command. With `--untranslated=501` it
  starts, and those routes answer 501 with the command in the reason.
- The tables are on the default database connection (or `DB_QUEUE_CONNECTION`), also for a job sent
  while a tenant's connection is current: the job carries its tenant's key.
- **Who runs a job: the side that sent it.** A job PHP sends waits in `jobs` for
  `php artisan queue:work`; one the generated app sends waits in `cognate_jobs` for the generated
  app's own `queue:work`. While both apps answer routes, run both workers. With only PHP's, the
  jobs of the routes that moved wait forever. A job sent before a route moved stays PHP's: keep
  PHP's worker until its `jobs` table is empty. Between the two sides jobs have no order, and
  `queue:failed`, `queue:retry`, `queue:flush` and `queue:clear` see only their own side's.
- **Several workers on one SQLite file: set `'transaction_mode' => 'IMMEDIATE'`** on PHP's `sqlite` connection in
  `config/database.php` (it works from PHP 8.4). With Laravel's default, `DEFERRED`, PHP's worker can stop with "database is
  locked" while it takes, deletes or releases a job, as SQLite doesn't wait for another writer there. The job then stays
  reserved until `retry_after`, though it may have run already: it runs again, or fails with
  `MaxAttemptsExceededException`. Workers of PHP alone do this to each other too, and so does a generated app's worker beside
  PHP's. The generated apps' own transactions are `IMMEDIATE`.
- `queue:restart` and `queue:pause` leave their signal in [the app's own cache](#the-apps-own-sessions-and-cache),
  so they need a `CACHE_STORE` that the app's processes share, such as `database`. They reach the workers of their own side only.
- **The scheduler stays PHP's.** Neither target translates `routes/console.php`'s schedule, so no task runs
  twice: keep PHP's `schedule:run`, and don't add one for the generated apps.
- A handler or a command that may send a job checks first, before anything of it runs
  (`crate::queueing::ready`), and answers 501 with the reason when a table isn't there, when it is
  PHP's, when the connection's driver isn't `sync`, `database` or `redis`, or when a job
  may be sent inside a transaction and the jobs' connection is computed. The check covers every job the code may send, on any path, and those the
  sent jobs send on `sync`. A middleware checks all of these but the transaction, which stops at the
  dispatch.
- On a route whose middleware may write, `crate::route_check` makes the handler's check before that
  middleware runs. While the queue can't be used, such a route answers 501 also to a request the
  middleware would refuse. A job that a later middleware sends is checked where that middleware
  starts.
- `QUEUE_CONNECTION` on a queue in the database whose `DB_QUEUE_CONNECTION` or
  `DB_QUEUE_FAILED_CONNECTION` names a connection the app doesn't have [stops the
  start](#connections-a-setting-names).
- What fails after that fails as in PHP: an after-commit job whose push fails leaves
  `DB::transaction()` as an error, with the rows committed.

The command and `cognate/report.json` warn about an app with such a queue, and the generated app logs
one line when it starts to serve with `queue.default` on one: without its own `queue:work` the jobs
pile up without an error.

<a id="the-apps-own-sessions-and-cache"></a>
**The app's own sessions and cache.** You can give the generated app PHP's `.env` as it is. A new Laravel
application keeps its sessions, its cache and its queue in the database (`SESSION_DRIVER`, `CACHE_STORE`,
`QUEUE_CONNECTION`). Laravel Rust and Laravel Go have tables of the same names for theirs, in another format, so
the generated app never uses PHP's `sessions`, `cache` and `cache_locks` for its own data:

| PHP | Generated for Laravel Rust | Generated for Laravel Go | In an app |
|---|---|---|---|
| `sessions` | `cognate_sessions` | `cognate_go_sessions` | with `web` routes whose session isn't PHP's |
| `cache`, `cache_locks` | `cognate_cache`, `cognate_cache_locks` | `cognate_go_cache`, `cognate_go_cache_locks` | that sends jobs |

- `<app> migrate --force` makes them (`…_000002_cognate_cache_tables` and `…_000003_cognate_sessions_table`; Go:
  `cognate_go_…`). With `SESSION_DRIVER=database` an app without its sessions' table doesn't start, and with
  `CACHE_STORE=database` its `queue:work` doesn't; both name that command. They are on the default database connection:
  `SESSION_TABLE`, `SESSION_CONNECTION` and the `DB_CACHE_*` settings are PHP's. With `SESSION_DRIVER=redis` a
  `SESSION_CONNECTION` of `default` or `cache` counts, as both frameworks have these two; for any other it is `default`.
- PHP can't have a table of one of these names. The generator takes one for the app's own only when its columns are
  those `migrate` makes, by name, type and order, and stops and names it otherwise.
- With `SESSION_DRIVER=file` they are in `storage/framework/cognate_sessions` and `cognate_go_sessions`, not in PHP's
  `sessions`.
- **With [PHP's session on the `web` routes](#phps-session-and-csrf-check-on-the-web-routes)** the framework's own
  session lasts one request. It is never written to a store, whatever `SESSION_DRIVER` says.
- **One `migrations` table for PHP and both apps.** Both frameworks have its name built in, and an app of an earlier
  version has its rows there. So the last batch may be a generated app's: `php artisan migrate:rollback` then finds
  nothing of PHP's to undo. Name PHP's own batch, as in `php artisan migrate:rollback --batch=3`;
  `php artisan migrate:status` shows the numbers.
- **Two `migrate`s at once wait for each other,** of one app or of both, on PostgreSQL and MySQL: `migrate` and
  `migrate:fresh` hold a lock on the server until they end, on one connection more than the app's own. `migrate:fresh`
  looks for PHP's tables with the lock held. A `migrate` that can't take the lock doesn't run. One whose connection for
  the lock breaks stops with an error once it notices: it looks every second, and `migrate:fresh` once more before it drops
  anything. **When the network breaks there is no guarantee:** the server gives the lock to the next `migrate`, and the
  first one may go on until it notices, up to half a minute. Then look at `migrate:status` before you run one again.
- **Connections.** A Go app's `migrate` needs 3 at once: for this lock, for Laravel Go's own and for the migration. A Rust
  app's needs 2. One that waits for another `migrate` has one of its own meanwhile. Count that where the server or a pool
  such as PgBouncer limits them. A Go `migrate` asks for its 3 before it begins, and stops and says so when it doesn't get
  them within 30 seconds. That is a check beforehand: when others take the connections after it, `migrate` waits. Laravel Go
  needs `DB_MAX_CONNECTIONS` of 2 or more.
- Without a lock run:
  - PHP's `artisan migrate`: run it before theirs.
  - The first `migrate` on a server without the database, which it makes: make it yourself before you start several.
  - `db:seed`.
- **On SQLite run one `migrate` at a time where you can.** The Rust app locks a file beside the database
  (`….cognate-migrate`, which stays there), so two of its own wait for each other on one machine. On NFS and other network
  file systems, or from containers that don't share the file system's locks, that isn't certain. The Go app takes no
  lock: Laravel Go looks at `migrations` again in each migration's transaction, so none runs twice, but a
  `migrate:fresh` beside another `migrate` isn't kept apart.
- **The framework's queue commands** (`queue:clear`, `queue:flush`, `queue:work`) never reach PHP's jobs. An app
  that sends no jobs has only the `sync` and `discard` connections, and one that does has its own tables and keys
  for `database` and `redis`. PHP's `sqs` and `beanstalkd` aren't there.
- A driver the app doesn't have (`memcached`, `dynamodb`, PHP's `file` cache) doesn't stop the start: the sessions
  go to an encrypted cookie and the cache to the app's own table, and the app says so in one line. The same goes for
  `redis` without a `REDIS_URL`: neither framework reads PHP's `REDIS_HOST`.
- The same goes for the log: a new Laravel application has `LOG_CHANNEL=stack`, and neither framework has PHP's `stack`
  and `single`. The app logs to the channels of `LOG_CHANNEL` it has (`stderr`, `stdout`, `daily`), else to `stderr`.
- **`Cache::` in your PHP code** is another matter: on the Rust target it reads and writes PHP's own store, in PHP's
  format, so that both sides see the same values.
- **`cache:clear` and Redis.** Laravel Rust and Laravel Go empty a Redis store with `FLUSHDB`, which takes everything
  in that Redis database: PHP's cache and sessions, and queues. The generated app refuses `cache:clear` there. On the
  database it empties the app's own table only.
- Routes you add by hand with `cognate::callback_routes` keep their nonces in the app's default cache. An app that sends no
  jobs has no cache table, and says that each process then keeps its own.

<a id="the-redis-queue"></a>
**The `redis` queue.** The generated app uses the Redis servers of `config/database.php` and never
reads or writes PHP's keys. Both frameworks keep a queue under `queues:<name>`, in formats the other
can't read, so the generated app's queue names start with a prefix of its own:
`cognate_<prefix>_<hash>:`, from PHP's own Redis prefix (`redis.options.prefix` as config/database.php has
it). `<prefix>` shows it with every character but ASCII letters, digits and `-_.` as `_`; `<hash>`, 12
digits of its SHA-256, keeps apart the apps PHP keeps apart. With `REDIS_PREFIX=parcels_`, the queue
`default` is `queues:{cognate_parcels_5bcbe221d9c1:default}`, and in the Go app
`queues:{cognate_go_parcels_5bcbe221d9c1:default}`. Where PHP makes the prefix of `APP_NAME`, the
name itself is hashed, not its slug: every process of the app needs the same `APP_NAME`. A blank
`REDIS_PREFIX` is no prefix, as in PHP.

- `COGNATE_QUEUE_PREFIX` takes the place of all that, as it is: end it with a `:`, and give each PHP app on the
  Redis database its own. The Go app's names have `go:` after it, so the Rust and the Go app of one PHP app can have
  the same. A queue that PHP itself names `go:…` or `rust:…` has `rust:` before that name in the Rust app
  ([upgrading](#queues-named-go-or-rust)). With a character other than ASCII letters, digits and `-_.:` a job of the `redis`
  queue is a 501.

<a id="queues-named-go-or-rust"></a>
- **Upgrading a Rust app of 0.1.0-beta.2 whose queue starts with `go:` or `rust:`.** Its jobs are under the name without
  the added `rust:`, where the new version's workers don't look, and `queue:retry` puts a failed job back under the name
  it had. With the same `COGNATE_QUEUE_PREFIX` in both apps `…go:default` is also the Go app's `default`. In this order:
  1. Stop everything that sends jobs, in both apps: the apps themselves, their schedules and their workers, as a job can
     send another.
  2. If both apps have sent to one such queue and you can't tell their jobs apart, **stop here: start no worker on it,** of
     either app or version, the new ones too, and keep its data as it is. A worker would take the other app's jobs.
  3. Otherwise empty the queues with the old versions, each with a worker of the app that sent the jobs, the delayed and
     the reserved ones too: `redis-cli LLEN 'queues:{<full name>}'`, `ZCARD 'queues:{<full name>}:delayed'` and
     `ZCARD 'queues:{<full name>}:reserved'` must all say 0.
  4. Look at `queue:failed`, still with the old versions: retry each job of those queues and empty them again, or settle
     it by hand.
  5. Start the new versions, with `rust:` before the name in every `--queue` list of the Rust app.
- **Run `queue:work redis` of the generated app** beside PHP's workers and Horizon, which never see its
  jobs. Other queues than the connection's own take their full name, as in
  `queue:work redis --queue=cognate_parcels_5bcbe221d9c1:high,cognate_parcels_5bcbe221d9c1:default`; the
  app's log says what they start with when `queue.default` is a `redis` connection. The jobs are missing from
  Horizon's dashboard, metrics, tags and alerts, and PHP's `queue:failed` and `queue:retry` don't list
  them. PHP's and this app's jobs on a queue of the same name have no common order, and a limit such as
  one worker per queue no longer holds across the two. Before you go back to PHP, stop sending and let
  this app's worker empty its queues.
- The connection's `url`, `scheme`, `host`, `port`, `username`, `password` and `database` are read from
  the environment variables `config/database.php` names. A cluster, a Unix socket, a TLS context, options in the URL, a prefix of the
  connection's own, a `redis.options` entry that PHP puts over the connections' settings (`database`) and a
  computed setting answer 501 before anything of the request runs. No error names a password.
- A failed job goes to `cognate_failed_jobs` (Go: `cognate_go_failed_jobs`), so the migration is needed here too.
- The check before the request doesn't ask the server. When Redis is down the dispatch fails where PHP's
  does, with the rows written before it kept: a 500, or what a `catch (\Exception)` makes of it. A read
  of that exception's message, and a catch of `RuntimeException`, can't be PHP's (its text is the PHP
  extension's), as for an error of the database driver. A Redis connection PHP hasn't got is PHP's
  `InvalidArgumentException`, also where the job is sent.
- PHP takes a job again after `retry_after`, though it may still run. The generated app's worker holds a
  running job for as long as it runs, and a dead worker's job comes back after about a minute.

**Queue drivers that answer 501.** A job on a connection whose driver is `deferred`, `background`
or `failover` isn't sent, since any other way would run it at another time or although the answer
failed. The driver decides, not the connection's name:

- **The app's PHP names the connection** (`->onConnection('..')`, the job's `$connection`,
  `dispatchSync()`, which uses the connection `sync`, or a `queue.default` without `env()`): the
  dispatch is a gap (`job on the queue driver ..`), and the handler is a stub.
- **The environment names it** (`QUEUE_CONNECTION`): the generated code answers 501 before the
  handler's first statement (a [run-time guard](#run-time-guards)). The report has the gap only when the default in `config/queue.php` is such
  a connection, so check the value you run with. `target` also knows the connections of the three
  names that Laravel 12 and 13 add to the app's own `config/queue.php`.
- **`failover`** is refused whatever its list holds. Laravel's own goes from `database` to
  `deferred`.

A dispatch is a gap too when the generator doesn't read what decides where or when the job runs:

- a constructor of the job that calls a method on `$this` (`onQueue()`, `delay()`, `afterCommit()`,
  or one of the app's own) or sets `$connection`, `$queue`, `$delay`, `$afterCommit` or
  `$middleware`;
- one of those properties with a value, unless it is a literal `$connection`, `$queue` or
  `$afterCommit` of the job's own class (an empty `$middleware` is none);
- `#[Connection]`, `#[Queue]` or `#[Delay]`;
- an interface of `Illuminate\Contracts\Queue`, also through a parent or an interface of the app,
  other than `ShouldQueue` and the job's own `ShouldQueueAfterCommit`: `ShouldBeUnique`,
  `ShouldBeUniqueUntilProcessing` (the generated app takes no lock and would run the job twice) and
  `ShouldBeEncrypted`;
- `Queue::route()` or `Queue::forward()` (Laravel 13) anywhere in the app's code, which makes every
  dispatch a gap.

The SQLite crates carry the rules' tests in `src/queueing.rs` (the `tx-app` fixture runs them in
CI), on a pool of connections to a file of the test's own, without the test transaction
`refresh_database` wraps around a test: a job's query that didn't join the caller's transaction
would take another connection and keep its row. A `sync` job's row is there before the commit
and gone after a rollback; an after-commit job's row appears only after the commit, never after
a rollback, at once outside a transaction, and what it throws is what the transaction ends with; a
`database` job's row is there before the commit, stays after it, and is gone after a rollback and
after a savepoint's.

**Events** (v0.8). `E::dispatch(..)`, `event(new E(..))` and `Event::dispatch(new E(..))` of one of
the app's events run, where the statement stands, the listeners PHP's dispatcher holds for it, in
its order. Which ones those are is the app's run-time registration (event discovery in
`app/Listeners`, `Event::listen()` in its providers; a listener found both ways is held, and run,
twice), so php-facts reads them from the booted app (`laravel.events`, [php-facts.md](php-facts.md));
without that record the dispatch is a gap. The event is built once from its constructor's promoted
parameters, and each listener's `handle(E $event)` is translated into one of the app's functions
that takes the event's properties as its parameters (`$event->orderId` reads one). Gaps: a
`ShouldQueue` listener (PHP pushes it to the queue), a closure or wildcard listener, a listener
that returns a value (a `false` stops the ones after it), a listener that uses the event other
than by reading its properties, an event that implements `ShouldBroadcast` or
`ShouldDispatchAfterCommit`, and an event whose constructor does more than promote its parameters.

**`try`/`catch`** (v0.8). A `try` block runs in an `async` block whose error is the PHP exception it
threw; each `catch (A | B $e)` tests PHP's view of that exception (`Exception::caught`: what was
thrown, before Laravel's `prepareException`, so a missing model is still Eloquent's
`ModelNotFoundException` with its message) in order, and an exception no `catch` takes goes on up
as it came. The variables the block declares come out of it. Translated shapes: no `finally`, no
`return`, `break` or `continue` in the `try` block, and every `catch` ends by throwing or
returning. `throw $e` of the caught exception rethrows the error unchanged. An exception is a value
too: `new X(..)` of PHP's exceptions (`RuntimeException`, `InvalidArgumentException`, ...) or the
app's with any arguments the body rules translate, a function that returns one,
`$e->getMessage()`, the app class's getters and `$e instanceof X`. A translated service's
exception keeps PHP's class chain (`RuntimeException` is caught as one, `TypeError` isn't an
`Exception`), and Cognate's own `NotTranslated` extends nothing a `catch` names.

A `catch` may name PHP's exceptions, the app's, and the framework classes both targets' runtimes
raise and tell apart (`exceptions.rs` `FRAMEWORK_CATCHABLE`, with Laravel 13's and Symfony's
chains): `ModelNotFoundException` and `RecordsNotFoundException` (a model that wasn't found),
`HttpException`, `NotFoundHttpException` and `HttpExceptionInterface` (`abort()`),
`QueryException` and `PDOException` (the database errors the runtime raises as PHP's: a value a
column can't hold, text bound to an integer column), `ValidationException` and
`AuthenticationException`. Catch only: `new` of one stays a gap. A catch of another framework
class (`UniqueConstraintViolationException`, `AuthorizationException`, ...) stays a gap: no
runtime raises it. An error the generated code didn't raise as PHP's (a database error the
runtime doesn't model, which PHP raises as a `QueryException`) answers `501` at the first
`catch` that names `QueryException`, `PDOException` or `RuntimeException`, where PHP would or
might catch it, before that catch's classes are tested (the guard is `Exception::raised_as_php`
in `src/errors.rs`, `php.RaisedAsPHP` on the Go target); it never falls through to a later
`catch`. `catch (Exception)` and `catch (Throwable)` take it, as PHP's do. Tests: `src/errors.rs`
`caught_tells_the_framework_classes_apart` and `raised_as_php_is_the_generated_catchs_guard`
(a foreign error, a modelled 22P02 `QueryException`, an app exception); the foreign path is
tested there and in the emitted code (the goldens), not end to end yet.

**A model that isn't found.** `findOrFail($key)`, `firstOrFail()` and `refresh()` that find no row
raise Eloquent's `ModelNotFoundException` as PHP does (`Exception::model_not_found` in
`src/errors.rs`), not laravel-rust's `ModelNotFound`, whose text isn't PHP's. Its message is
`ModelNotFoundException::setModel`'s (Laravel 13.45 `ModelNotFoundException.php:36-51`):
`No query results for model [App\Models\Packet]`, then a space and the ids joined with `, `, or
`.` without ids. `Builder::findOrFail` (`Builder.php:658-683`) passes the key as the app gave it,
so the generated code binds it once before the query takes it in its column's form and prints it
as given (`crate::php::model_ids`: route text `09` stays `09`, `true` is `1`, `false` and `""`
leave a trailing space); `null` (`findOrFail(null)`, a null filter value on a NOT NULL column)
and `firstOrFail()` have no ids. A `catch` sees that exception and its message, and uncaught it is
Laravel's 404 with the same text, or with `Not Found` ([the release](#what-follows-the-laravel-release)
says which), the body PHP answers. A list of keys answers 501 before the
query. The Go target raises the same (`php.ModelNotFound`, `php.QueryFindOrFail` with the key as
given). Both runtimes' tests carry the messages PHP wrote
([`php/tests/fixtures/model-not-found.json`](../php/tests/fixtures/model-not-found.json), the
example app's `ModelNotFoundTest`).

#### What follows the Laravel release

Some answers changed within a major. The generated app has the ones of the release php-facts recorded
(`generator.laravel`), which is the installed one:

| | since | before |
|---|---|---|
| a model that isn't found, with `APP_DEBUG` off: the 404's JSON, and what the app's `render` callbacks and error views read. A `catch` in the app sees the model's own message in every release | 13.50: `Not Found` | `No query results for model [App\Models\Packet] 9` |
| the items of a rule key that ends in `*` (`tags.*`), in the errors and in `validated()` | 13.50, and merged for the 12.x release after 12.78: in the order they were sent | the ones that are lists with something in them come last |
| `date_equals` with a `*` in its argument (`date_equals:days.*.from`) | 13.50: the item's own field, which isn't translated (501) | a field of that name, so no date |
| `expires` in a signed URL of a served disk, read from `vendor/` where it is there | 13.50, and merged for the 12.x release after 12.78: once, and digits alone, or the URL isn't valid | [served disks](#served-disks) |

Facts that name no release give the older answers and a warning. When `composer update` changes the
PHP app's Laravel, collect the facts and generate the app again: a running generated app doesn't notice.
Until the facts are collected again the generators stop, because `composer.lock` has changed
([Sources](php-facts.md#sources)).

**Model events and observers.** A write runs the observers PHP runs, in PHP's order (Laravel 13
`Model::save`, `performInsert`, `performUpdate`, `incrementOrDecrement`): `create()` fires
`saving`, `creating`, then `created`, `saved`; `update([...])` and `save()` fire `saving`,
`updating`, then `updated` (when a value changed), `saved`; `increment()`/`decrement()` fire
`updating`, then `updated`. The observers are the ones the app's providers register with
`Model::observe(X::class)` or `Model::observe([X::class, ..])` in `boot()`, in that order, and
(v0.8) the ones a `foreach` over a literal list of class constants registers with
`$model::observe(X::class)` (unrolled in the list's order); each method is translated once into
`src/app_code.rs` and called on the model after the write.

A listener can also come from elsewhere: `X::creating(fn ..)`, `Event::listen('eloquent.*', ..)`,
a package. So a write is translated only when the listeners of its events are exactly those
observers' methods, and a model's reads only when nothing listens for `retrieved`, `booting` or
`booted`; otherwise the write, or everything that reads the model, answers 501 and the report
names the listener. Two sources decide:

- php-facts: `model:show` lists what the booted app's dispatcher holds for each model
  (`observers`, and `$dispatchesEvents` as `events`), `laravel.events` the wildcard listeners.
  Facts without one of the two don't show a listener, so the models stay in PHP until the facts
  are collected again.
- The app's source, for a listener registered after the app has booted (in a controller, a
  middleware, a job) or only under a condition in a provider. One whose model or event is computed
  counts for every model. A package that registers a listener during a request isn't seen.

An observer the queue runs (`ShouldQueue`) or that waits for the commit
(`ShouldHandleEventsAfterCommit`, `$afterCommit`) is a gap too.

- An observer method that runs before the query (`saving`, `creating`, `updating`) is a gap: it
  can change or stop the write; v0.12 runs `saving` and `creating` before a find-or-create's
  insert (below).
- (v0.10) `updated` after `update([...])` or `save()` runs when the change check finds a value
  that changed, inside the same branch as the update; `saved` runs after it either way.
- (v0.12) **`$model->getChanges()` in an `updated` observer** after `update([...])`, `save()`,
  `updateOrCreate()` (on a model, a query or a relation, when it finds the row) and the `save()`
  of a `firstOrNew()` model it found: what the update changed, as Laravel 13 keeps it
  (`Model::performUpdate`, Model.php:1469-1500: `updateTimestamps()`, the update of
  `getDirtyForUpdate()`, `syncChanges()`, then `updated`; `HasAttributes::syncChanges` :2208 keeps
  `getDirty()` :2301, the attributes `originalIsEquivalent()` :2350 calls changed, in the model's
  attribute order, each with its raw value). The generated write keeps a flag per value it compares
  (`cognate_d<i>`, the same change check as before) and one for `updated_at` (`cognate_du`: its text,
  `fromDateTime()` in whole seconds, differs from the row's, so two writes in the same second leave
  it out, as PHP does), runs the update when a flag is set, then binds `cognate_changes`, a JSON
  object with each changed attribute in the table's column order, before the `updated` observers.
  A value is there as PHP holds it after `setAttribute()`: text, integers and booleans as given, the
  text `json_encode()` made for an `array`/`json` cast (`crate::php::php_json_encode`), the hash
  for a `hashed` column, `Y-m-d H:i:s` for a date.
  - The order is the table's only for a model a query read in the body (`find()`, `findOrFail()`,
    route binding, `first()`, `firstOrFail()`, the row `updateOrCreate()` or `firstOrNew()`
    found): a model the code created holds its attributes in the create's order, so `getChanges()`
    after `update()` / `save()` of one is a gap (`getChanges() of a model the caller didn't just
    change`, with the reason).
  - A value PHP keeps in another type than the column's (text into an integer column, say) is a
    gap, as for `getAttributes()`.
  - `getChanges()` in a `saved` observer (this write's changes, or an earlier write's when nothing
    changed) and in a `created` observer (empty) stay gaps.
  - Generated code without an observer that reads `getChanges()` is unchanged.
- (v0.12) **Observers that run before a find-or-create's insert** (`saving`, then `creating`, on
  `firstOrCreate()` and `updateOrCreate()` on a model, a query or a relation, from the providers'
  `observe()` or `#[ObservedBy]`): `Model::save()` (Model.php:1355-1397) fires `saving`, then
  `performInsert()` (:1553-1597) fires `creating` before `updateTimestamps()` and the insert;
  `HasEvents::fireModelEvent()` (Concerns/HasEvents.php:205-225) fires them with the dispatcher's
  `until()` (Events/Dispatcher.php:267-270, `invokeListeners` :320-345), which stops at the first
  listener that returns anything but `null` (a `false` stops the write). The generated code finds
  the row; when there is none it builds the new model in memory (`cognate_draft`: the attributes
  `array_merge($attributes, $values)` and a relation's foreign key give, the other fields at their
  defaults, `__connection` included), calls the observer methods on it in PHP's order (event by
  event, each event's observers in registration order), then inserts. All of a create's observers,
  `created` and `saved` too, run where `createOrFirst()` runs them (`crate::php::create_or_first`,
  the Go target's `php.FirstOrCreateWith`): inside its savepoint when a transaction is open, so
  what one throws takes the insert back, and inside its `catch`, so a unique violation of an
  observer's own write reads the row, as the insert's does
  ([Laravel's answers](../crates/cognate-gen/tests/fixtures/observed-writes.json)). Translated shapes: observer methods declared
  `void` (or with no return type) that only read attributes the arrays give (`$model->email`):
  PHP's new model has nothing else yet (no key, no timestamps). Gaps, with the reason: an
  observer that returns a value (it can stop the write or the other listeners), one that sets an
  attribute or is translated as changing the model, one that reads an attribute the arrays don't
  give or uses the model otherwise (`isDirty()`, passing it on), a model whose fields a new model
  can't leave unset; and the before-write observers of every other write (`create()`, `save()`,
  `update()`, the update path of `updateOrCreate()`, `firstOrNew()`'s `save()`, `increment()`),
  and the closures an app trait's `boot<Trait>()` registers (`static::creating(fn ..)`, which
  usually set attributes), which stay the gaps v0.11 and `boot_hooks` give.
- A create inside an expression (`return Model::create(..)`, an arrow function's value) is a gap
  when observers run after it; `$x = Model::create(..)` and `Model::create(..);` call them.
- (v0.10) `firstOrCreate()` runs `created`, then `saved`, only when it creates; the find runs no
  event. `updateOrCreate()` runs them when it creates, and when it found the row `updated` (when a
  value changed), then `saved`. A `firstOrNew()` model's `save()` runs `created` and `saved` when
  it inserts, `updated` (when a value changed) and `saved` when it was found; `firstOrNew()` itself
  runs nothing. These run inside the expression (a block that gives the model), so a
  find-or-create anywhere in a body calls them where PHP fires them. With two observers each event
  runs on both before the next event (`created` on both, then `saved` on both).
- `#[ObservedBy]`, `$dispatchesEvents`, `booted()` and an `observe()` the generator can't follow (a
  loop over a computed list, a computed observer) keep every write of the model a gap.
- Code Laravel runs when a model boots or is created, outside the model's own file (v0.12):
  Laravel 13's `Model::bootTraits()` (`Illuminate/Database/Eloquent/Model.php:387-418`) calls
  every static `boot<Trait>()` (or `#[Boot]`) method of the traits `class_uses_recursive()`
  finds and runs every `initialize<Trait>()` (or `#[Initialize]`) on each new instance; an
  ancestor's `booted()` and `$dispatchesEvents` apply to the model too. The generator walks the
  model's app ancestors and app traits: a `boot<Trait>()` made only of `static::<event>(..)`
  calls keeps the writes that fire those events a gap (a `creating` closure leaves updates
  alone); anything else there keeps every write of the model a gap. Traits from vendor
  packages aren't read yet.

**Attributes and `save()`.** `$model->x = $value`, `+=` and `-=` (integers) change the model where
they stand; `$model->save()` writes them as Eloquent's `performUpdate` does: only when one
differs from its original (the value before the first change since the model was read or saved),
the changed ones and `updated_at`. Columns are compared by the change check above (v0.10 adds
`array`/`json` casts and asks a `boolean` cast of an uncast boolean column on SQLite and MySQL);
other types, `encrypted` columns, and a `save()` in another block than the changes are gaps.
`refresh()` reads the model again by its key (a missing row is PHP's `ModelNotFoundException`,
without ids; see "A model that isn't found").

**Eloquent's `Model` in a signature** (v0.8). A parameter typed
`Illuminate\Database\Eloquent\Model` (an observer registered on several models, a helper that
takes any model) takes the caller's model: the method is translated once for each model class it
is called with (`change_log_created_board`). `$model->getKey()` reads the key attribute, as
`getAttribute($this->getKeyName())` does, and `$model::class` / `get_class($model)` is the model's
PHP class.

**Models a function writes.** A model parameter that one of the app's functions writes
(`update`, `increment`, an attribute and `save()`, `refresh()`, or a call that writes it) is
passed as `&mut`: the caller's model changes as PHP's object does. A function that writes such a
parameter and then rebinds the variable is a gap.

## Views: Blade into MiniJinja

laravel-rust 0.1.4 renders views with MiniJinja (`laravel-rust-http` `src/view/jinja.rs`), from
`resources/views/<name>.html` at run time. A view a translated handler renders is converted by
rules, with the views it includes and extends:

- `{{ $x }}` → `{{ (x)|php }}`, `{!! $x !!}` → `{{ (x)|php|safe }}`. Laravel Rust's escaping is
  Blade's (`&#039;` for `'`), but MiniJinja prints `true` and `1.0` where PHP prints `1` and `1`,
  so every echo goes through the generated `php` filter (PHP's `echo`, floats with `precision=14`).
- `$a + $b`, `$a - $b` and `$a * $b` → `php_arith(..)`: numbers as PHP computes them. A value that
  isn't a number, or an integer result PHP turns into a float, answers 501.
- `@if`/`@elseif`/`@else`/`@unless`/`@isset`/`@empty` → `{% if %}` with the `php_truthy` filter
  (PHP calls `"0"` false, MiniJinja true); `@foreach` (with or without keys, `$loop` mapped) and
  `@forelse`; `@csrf`, `@method`, `@include`, `@extends`/`@section`/`@yield`, `@vite` (below).
- **`@vite([...])`** (generators v0.12) → `{{ php_vite(..) }}`: Laravel 13's `Vite::__invoke`
  for a build, reproduced in the generated `src/views.rs` (`vite_tags`, registered after
  laravel-rust's built-ins so it replaces laravel-rust's `vite()`, which prints one relative
  `<script>` and a comment when the manifest is missing: laravel-vite-rust 0.1.1
  `src/lib.rs:219-270`). It reads `public/build/manifest.json` (`Illuminate/Foundation/Vite.php`
  `:952-965`), and for each entry its chunk (`:1039-1046`) and its imports depth first with their
  CSS (`:1009-1028`); it prints the preloads first (CSS before scripts, `:458-462`), then the
  stylesheets, then the scripts, each once, with Laravel's attributes in Laravel's order
  (`:700-726`, `:777-804`, `parseAttributes` `:827-835`), `integrity` when the manifest carries
  it, and URLs from the same root as the views' `asset()`. It fails closed where Laravel throws:
  a missing manifest (`Vite manifest not found at: ..`) or entry (`Unable to locate file in Vite
  manifest: ..`) is the `ViewException` `CompilerEngine` raises, so the app's error page answers
  500 as PHP's does. While `public/hot` names a dev server, it prints that server's tags
  (`:389-396`). The Go target does the same (`php/vite.go`). Livewire's `data-navigate-track="reload"` is added only when the installed
  package proves it (`LivewireServiceProvider` boots `SupportNavigate`, which calls
  `Vite::useScriptTagAttributes` / `useStyleTagAttributes`). An app that customizes Vite
  (`useCspNonce`, `useScriptTagAttributes`, `useStyleTagAttributes`, `usePreloadTagAttributes`,
  `useIntegrityKey`, `useBuildDirectory`, `useManifestFilename`, `useHotFile`,
  `withEntryPoints`, `createAssetPathsUsing`, a prefetch strategy) keeps every view that uses
  `@vite` a gap. A custom `ASSET_URL` isn't read yet.
- The file's last newline: PHP prints it (only a directive's `?>` eats a newline, and the
  converter drops those), MiniJinja drops a template's last newline (`keep_trailing_newline` is
  off in laravel-rust's environment). An app view whose converted template ends with a newline
  ends with `{{ "\n" }}` instead (generators v0.12), so a page and an included partial end as
  PHP's do; a layout an error view extends then needs no `\n` after it (`error_pages.rs` `frame`
  reads the template's end). Blade's left-trim of every rendered view (`PhpEngine::evaluatePath`)
  is still reproduced only for error pages.

- `@json($x)` → `{{ (x)|php_json|safe }}` and `json_encode($x)` in a view → `php_json_plain`:
  `crate::php::php_json_encode_flags` with Blade's flags (`JSON_HEX_TAG | JSON_HEX_APOS |
  JSON_HEX_AMP | JSON_HEX_QUOT`, Laravel 13 `CompilesJson::$encodingOptions`) or none. Floats are
  `json_encode`'s (`crate::php::float_repr`, `serialize_precision=-1`: `1.0` → `1`, `1e25` →
  `1.0e+25`), not serde's.
- `@js($x)`, and `{{ Js::from($x) }}` / `{{ \Illuminate\Support\Js::from($x) }}` (one argument)
  → `{{ (x)|php_js|safe }}`: `crate::php::js_from`, Laravel 13 `Js::from($x)->toHtml()`
  (`Illuminate/Support/Js.php:73-97`, `:133-144`): a string as its JSON between single quotes,
  `[]` and `{}` as they are, another array as `JSON.parse('..')` of its JSON encoded again, a
  number, boolean or null as its JSON; every encoding with `REQUIRED_FLAGS` (`JSON_HEX_TAG |
  JSON_HEX_APOS | JSON_HEX_AMP | JSON_HEX_QUOT | JSON_UNESCAPED_UNICODE`, `:26-32`; Laravel 12's
  has no `JSON_UNESCAPED_UNICODE`, so the app's version in php-facts decides, and without one text
  other than ASCII answers 501). `{{ }}` doesn't
  escape it: Blade's `e()` prints an `Htmlable` as its `toHtml()`. Inside another expression
  (`'a'.Js::from($x)`) it is text and is escaped, as in PHP. A second argument (flags) is a gap.
- `@php($x = ..)` and `@php ... @endphp` whose statements are assignments to variables →
  `{% set x = .. %}` (generators v0.12). Blade stores every `@php(.*?)@endphp` before compiling
  anything else (`BladeCompiler::storePhpBlocks`, Laravel 13 `BladeCompiler.php:430-435`), so an
  `@php` with an `@endphp` after it is a block even when parentheses follow it (and `<?php(` isn't
  PHP: a gap); `@php` alone with no `@endphp` is printed as it is (`CompilesRawPhp::compilePhp`).
  Only at the template's top level (a MiniJinja `set` inside `{% if %}`, `{% for %}` or
  `{% block %}` is that block's) and in a view that doesn't `@extends` a layout (Blade runs the
  child's `@php` before the layout, which sees the variable). Other code, an assignment to a
  property or an array item, or a variable named like a MiniJinja keyword is a gap.
- **A model method called in a view** (`{{ $note->summary('x') }}`, generators v0.12): PHP calls
  it while the view renders, after the handler returned; the generated handler computes it right
  before it renders, as a `Result`, and passes it as view data `cognate::call::<n>` (a key no
  template variable can name). The template reads `cognate_call(n)`; when the call failed its key
  is missing, and `crate::views::render` raises the call's error only if the template reaches it,
  as Laravel's `CompilerEngine::handleViewException` does (`View/Engines/CompilerEngine.php:107-119`):
  an `HttpException`, `HttpResponseException`, `RecordNotFoundException` or
  `RecordsNotFoundException` as it is, anything else as a `ViewException`
  (`<message> (View: <path>)`, `:129`, once per view the error crosses; PHP's path is the Blade
  file's absolute path, the generated one the file's path in the app). laravel-rust renders a view
  synchronously (`laravel-rust-http` 0.1.5 `src/view/mod.rs:193`, `jinja.rs:211-245`), so the
  call the render reached is read right after it. That is PHP's behavior when nothing can change
  between the two moments and the call changes nothing itself, so a call is computed only when:
  the receiver is a variable of the view's data that the handler passes as it is (`'note' =>
  $note`, a model variable), not a `@foreach` variable or one a view sets (`@php`, `@include`
  data, a loop variable of a view that includes this one); the arguments are literals; the
  method is translated in full (no guard prefix, no run-time gap); it writes nothing (its
  body and every app method it calls on `$this`, `php_writes`) and draws no random value; and it
  gives null, text, a number, a bool or an array, or a date the view only calls a date method on
  (`->format('Y')`), not a model. A view that also writes the model as JSON may not call a method
  that reads a relation the handler didn't load: PHP's JSON would have it. Otherwise a gap names the
  condition. A date is a method's whose return type is `Illuminate\Support\Carbon` or
  `Carbon\Carbon`, nullable or not. On the Go target the handler passes each call as a closure
  (`php.ViewCalls`), which the render runs when it reaches the call. The same call twice in a view is
  computed once (it writes nothing). An error view (`errors::404`, ...) or a view one uses has no
  handler to compute it: a gap.
- `$post->author->name` and `$post->author['name']` → `php_held(..)` around what the read starts
  from. Where that is null (a related row that isn't there or is deleted, an empty column, a model
  that wasn't found) PHP fails and the page is a 500, while a template would print nothing. The
  same goes for `->format()` and the other date methods. `isset()`, `empty()`, `@isset`, `@empty`
  and the left side of `??` read through a null, and a null before a `?->` ends the whole chain, as
  in PHP. The variable of a `@foreach` may be null too. A `@foreach` over one model (`$tag`,
  `$tag->lantern`) is a gap: PHP goes over the public properties of the object. What a component,
  an `@include`, `@php` or another loop hands on is followed to where it comes from, and a loop over
  a value that may be an object is a gap too.
- `<`, `<=`, `>` and `>=` → `php_compare("<", a, b)`: PHP 8's comparison of null, bools, numbers
  and text (`'10' > '9'` is a comparison of numbers, `null < 1` one of truthiness), where
  MiniJinja's own operators order values by their type first.
  `php/tests/fixtures/view-comparisons.json` holds PHP's answer to every pair of its values, written
  on PHP 8.4 and 8.3 by the example app's `ViewComparisonsTest`; both runtimes are tested against it.
  An array or an object answers 501 when the page compares it. A date compared with anything but
  null or a date of the same column type and cast is a gap of the handler: PHP compares a Carbon
  object there, and the view's data has the date's text.
- PHP expressions: variables, properties and array items, literals, `.`, `??`, `?:`, comparisons,
  `isset`/`empty`, `url()`, `asset()`, `route('name')` of a route without parameters (its URL),
  `csrf_token()`, `old()`, `count()`, `config('app.name')`,
  `app()->version()` (the Laravel release php-facts records; a development branch is a gap),
  Carbon's `toIso8601String()` (in the app's time zone), `str_replace()` with text (`php_str_replace`).
- Translations and the locale: `__()`/`trans()` → `php_trans(key, {..}, locale)`,
  `trans_choice()` → `php_trans_choice(..)`, `@lang(..)` and `@choice(..)` unescaped, as Blade
  echoes them, `app()->getLocale()` and `config('app.locale')` → `php_locale()`. The handler
  passes the request's locale in the view data (`cognate::locale`, a key no template variable can
  name); see [Localization](#localization).
- An `@word` is a directive where the installed Laravel's compiler has a method for it (read from
  the app's `vendor/`) or the app or a package registered it (`laravel.blade_directives` of
  php-facts, or the app's own `Blade::directive()` and `Blade::if()` calls); any other, such as
  `@media`, is text, as in PHP. A registered directive is `not_yet`. `@fonts` prints nothing while
  the build has no font manifest, and the request answers 501 where it has one.
- Every view's output is left-trimmed (`PhpEngine::evaluatePath`): a page, an included view, a
  component and `links()`.
- Whitespace is Blade's: a directive drops the newline after it (PHP drops the newline after
  `?>`), an echo keeps it.

An anonymous component (`resources/views/components`) becomes a template of its own: its `@props`
with their defaults, the attributes a tag passes for them, the default slot and named slots. A class
component, `<x-dynamic-component>`, a component that reads `$attributes` and one of a package are
gaps of the handler that renders the view.

What isn't converted is a gap of that handler too, with the view's file and line: Livewire and
Filament directives `third_party`, the block form `@lang ... @endlang` and other directives
`not_yet`.

## Localization

laravel-rust 0.1.4 has no localization of its own (no `locale` or `trans` in any
`laravel-rust-*` `src/`, no localization page in its `docs/`). The language files are data, so the
generator writes the translator: `src/lang/`, plain Rust over the request's extensions.

**The lines.** Laravel's `FileLoader` reads its own `lang/en/*.php` first (from
`vendor/laravel/framework/src/Illuminate/Translation/lang`, when `vendor/` is there; a warning
otherwise), then the app's lang path: `resources/lang` when that directory exists, else `lang`
(Laravel 13 `Application::bindPathsInContainer`). The generator merges them the same way:
`lang/<locale>/<group>.php` with `array_replace_recursive`, `lang/<locale>.json` with
`array_merge` (which renumbers integer-like keys, as PHP does), and package overrides
`lang/vendor/<namespace>/<locale>/<group>.php` as the namespace's lines (`__('pkg::file.key')`).
Language files are parsed with the PHP parser and read as data: strings, numbers, booleans, null,
nested arrays, constant concatenation. A line PHP computes (a function call, a constant) is left
out, so it answers its key, and listed as a `not_yet` gap with file and line. `src/lang/lines.rs`
holds the result as static tables.

**The rules.** `src/lang/translator.rs` is Laravel 13's `Translator` and `MessageSelector`, rule
by rule:

- `get` (`__()`, `trans()`): the JSON line of the locale first (a `""` or `"0"` line answers the
  key, as `$line ?: $key` does), then `group.key.path` by `Arr::get` (a literal key with dots
  first), in the locale and then the fallback locale; a non-string scalar is a miss; a key nobody
  has answers itself. `__('file')` and other keys that name an array give the whole group, with
  every leaf replaced. A key computed at run time may name one: returned from a route or put in
  JSON it is the array, as in PHP. PHP converts no array to text, so in `.`, an interpolation,
  `(string)`, `{{ }}`, `{!! !!}` and `@lang` it is PHP's own exception (a 500; in a view inside
  Laravel's `ViewException`), and anywhere else the code reads text a named `501`, which comes
  before the first write where the key is known by then.
- `choice` (`trans_choice()`): the locale is the current one if it has the key, else the fallback
  (`localeForChoice`); `{n}` and `[a,b]`/`[a,*]`/`[*,b]` conditions compare like PHP 8 compares a
  number with a string; otherwise `getPluralIndex`, with Laravel's locale list (`tr` → one form,
  `en` → two, `ru`, `ar`, `pl`, ... their own); `:count` is added unless given. A key that names a
  group is PHP's `TypeError`.
- `makeReplacements`: `:key`, `:Key` (`Str::ucfirst`) and `:KEY` (`Str::upper`, `mb_strtoupper`),
  applied with `strtr` (longest key first, replaced text never searched again). Values may be
  text, integers, floats (printed with `precision=14`), booleans and null.

**The locale.** `config('app.locale')` and `config('app.fallback_locale')` come from
`config/app.php`: `env('APP_LOCALE', 'en')` becomes a `Localization` section that reads the same
variable with PHP's default (`.env` is never read by the generator); a string stays a constant.
The locale is per request:

- `crate::lang::Locale` is an extractor (`FromRequestParts`): the locale a middleware put in the
  request extensions, else the configured one. A handler that translates takes it as
  `cognate_locale: crate::lang::Locale` (before `Valid<T>`); a view it renders gets it in its data.
- A middleware that calls `App::setLocale($x)` / `app()->setLocale($x)` becomes
  `crate::lang::set_locale(&mut request, x)?` (signature
  `pub fn set_locale(request: &mut laravel::http::Request, locale: &str) -> laravel::Result<()>`),
  and `app()->getLocale()` in a middleware `crate::lang::locale(&request)`. Like Laravel's
  translator, a locale with `/` or `\` is refused (500).
- `App::setLocale($x)` in a handler body sets the handler's own `Locale` for the rest of the body.
- Jobs, commands and policies run outside a request: `Locale::default()`, the configured locale,
  as PHP's queue worker and console have it.

**Measured.** For the `translate-app` fixture's lines, Laravel 13.15's own `Translator` (PHP) and
the generated `translator.rs` (Rust) were run on every key, intermediate key and missing key ×
every locale (and an unknown and an empty one) × five replacement sets × explicit locales, every
`trans_choice` key × 27 numbers (ints, negatives, floats) × three replacement sets, and
`MessageSelector::choose` on 55 lines × 27 numbers × 30 locales: the answers match except where
the fixture's one computed line (a listed gap) is involved. On a pilot app's 652 lines in two
locales (with Laravel's own `en` lines) every one of 457,128 cases matched.

**Limits.** A package's own lines live in its directory, which only its service provider knows:
`__('pkg::key')` answers the app's override, or the key where PHP would print the package's line.
An array asked for in `choice` or echoed in a view prints `Array` where PHP throws. Keys computed
at run time are looked up at run time; a computed key that names a group gives its text form.
## Jobs, commands and policies

Each class becomes its laravel-rust 0.1.5 counterpart, with its method bodies translated by the
handler rules. A body that isn't translated in full fails closed: a job's `handle` and a
command return an error (a [run-time guard](#run-time-guards)), a policy ability denies.

- **Jobs** (`app/Jobs`, classes implementing `ShouldQueue`): a `#[derive(Queueable)]` struct with
  the constructor's parameters as fields (`int`, `string`, `bool`, `float`, `array`, models), and
  `#[job(..)]` on `handle`. `$this->field` reads the field. PHP's `$tries` is `tries = N` (`0`, no limit,
  stays a gap), and a
  `backoff()` that returns a literal list (or number), or a `$backoff` property, is
  `backoff = [10.seconds(), ..]`: laravel-rust counts `tries` as every attempt, as PHP does, and
  each `backoff` entry is the wait before the retry it stands for, the last one repeating
  (laravel-rust docs/queues.md, "Retries and timeouts"). `$this->attempts()` is the attempt the
  worker runs (`handle` takes laravel-rust's `&Attempt`, `attempt.number()`), and
  `$this->backoff()[$i] ?? $default` reads the literal list. `now()->addSeconds($n)` (also
  `subSeconds`, `addMinutes`, `subMinutes`) moves the time by an exact duration, and
  `$ok ? now() : null` is a nullable time. Since v0.10: a `backoff()` computed from numbers, the
  class's constants and `+`, `-`, `*` (`[self::PAUSE, self::PAUSE * 3 - 1]`) is folded into the
  list; one that reads the job (`$this->base * 2`) is an (a) gap, because PHP computes it for each
  dispatched job (`Queue::createObjectPayload` stores `getJobBackoff($job)` in the payload) and
  laravel-rust's job options belong to the job type (`fn options()` without `self`,
  laravel-rust-queue-macros 0.1.5 `src/job.rs:121-133`). `$timeout` (seconds, above 0) is
  `timeout = N.seconds()` and `$maxExceptions` is `max_errors = N` (both also 60 seconds and none
  by default, as PHP's worker). `failed(Throwable $e)` is laravel-rust's `failed` hook: its body is
  translated with `$e` the error that failed the job (`crate::errors::Exception::caught`), on a
  fresh instance as PHP's worker unserializes one; a hook that reads `$this->attempts()` is a gap.
  `middleware()` returning `[]` is none; one with Laravel's own job middleware
  (`WithoutOverlapping`, `RateLimited`, `ThrottlesExceptions`, ...) is an (a) gap: laravel-rust
  0.1.5 runs job middleware (`#[middleware]`, `src/queue/middleware.rs`) but has none of
  `Illuminate\Queue\Middleware`'s classes (its docs build overlap prevention from a cache lock,
  docs/queues.md:727); the app's own middleware classes aren't translated yet. `$failOnTimeout`,
  `$deleteWhenMissingModels` and `retryUntil()` are gaps. One difference stays: PHP's worker
  kills itself when an attempt runs past `$timeout` and the job comes back after the queue's
  `retry_after`; laravel-rust ends the attempt at its next `.await` and retries it after its
  `backoff`. Both count the attempt, and the job fails for good after the same attempts.
- **Jobs in a tenant** (v0.10; both targets, on `sync`, `database` and `redis`): when `config/tenancy.php` registers stancl/tenancy's
  `QueueTenancyBootstrapper` in `bootstrappers` (`body::tx::queue_tenancy`), PHP queues every
  job with the key of the tenant it was dispatched in (`Queue::createPayloadUsing`, a top-level
  `tenant_id` in the payload) and initializes that tenant when the job runs (`JobProcessing`,
  the `sync` connection included), so its queries run on the tenant's database; a job queued
  outside a tenant runs centrally. The generated job gets `pub tenant_id: Option<String>`, each
  dispatch sets it to `crate::bridge::current_tenant()` (the tenant the code runs in, `None`
  outside one), and `handle()` runs the translated body in `crate::bridge::run_in(&key, ..)`
  when there is one and centrally when there isn't; `failed()` likewise (PHP calls it before
  `JobFailed` ends the tenancy, Laravel 13 `Job::fail`). Two differences from PHP stay:
  laravel-rust 0.1.5's payload has no place for a key of its own (laravel-rust-queue
  `src/queue/payload.rs:23`, a fixed struct), so the key travels in the job's data, not at the
  payload's top level; and the payloads of the two apps aren't each other's format anyway
  (laravel-rust's `{version, id, job, data, ..}` against Laravel's
  `{uuid, displayName, job: "Illuminate\Queue\CallQueuedHandler@call", data: {command}}`), so
  a PHP worker doesn't run a job the Rust app queued, or the other way round. A job property
  named `tenant_id` under the bootstrapper is a gap, and a queue connection with stancl's `central`
  setting answers 501. Without the bootstrapper a job is
  generated exactly as before. Needed in Rust and not in PHP: laravel-rust runs a `sync` job in
  a fresh context that drops the caller's default connection (laravel-rust-core 0.1.5
  `src/context/mod.rs:652`, `Context::fresh`; laravel-rust-queue `src/queue/payload.rs:335`),
  so without the job's own `run_in` a sync job would query the central database, where PHP's
  same-process sync job is still in the tenant.
- **Commands** (`app/Console/Commands`): a `#[command("<name>")]` function whose arguments come
  from `$signature` (`{file}`, `{file?}`, `{--force}`, `{--limit=}`, `{--mode=fast}`, with their
  descriptions), which hands them to the command's translated code, `run(.., out)`, with PHP's
  output (`src/console_php.rs`). `$this->argument()` and `$this->option()` read them, also
  through `(int)` (PHP's string to integer: leading digits, an exponent, saturating) and
  `(bool)`. The function returns `laravel::Result<u8>`, the exit code (laravel-rust
  docs/console.md, "Exit status"): `SUCCESS`, `FAILURE`, `INVALID` and literal codes are
  mapped.
- **Policies** (`app/Policies`): a `#[policy]` impl, one function per ability, taking `&User`
  and the model. An ability that queries the database is an `async fn` (laravel-rust's `#[policy]`
  accepts async abilities).

A job's and a command's `handle()` see the app as a handler does (v0.9): the app's own methods
(`src/app_code.rs`), the translated services, and the services the container injects, into a
command's constructor (promoted parameters) or into `handle()` (`handle(Importer $importer)`, a
job's too). Each is resolved as a handler's injected parameter is: a class the services translator
translated in full is constructed and called over PHP's values (`php_rt`), one that uses Eloquent
or models is translated into one of the app's functions, a container singleton the providers fill
is read as they left it, and a method that isn't translated in full (`World::fully_translated`) is
a gap at the call. A function that needs the HTTP request, or that is translated only up to a
guard prefix, is a gap in a job or a command (there is no request to answer).
`Illuminate\Filesystem\Filesystem` is the `File` facade's object (below). Any other framework
class in `handle()` is a gap.

What a command prints is what PHP prints when the output isn't a terminal:

| PHP | Generated (`src/console_php.rs`) |
|---|---|
| `$this->info($text)`, `comment()`, `error()`, `warn()`, `question()`, `line($text, $style)` | Laravel writes `<style>text</style>` to stdout; Symfony 8.1's `OutputFormatter` drops the style tags it knows (`info`, `comment`, `error`, `question`, `warning` once `warn()` defined it, `fg=`/`bg=`/`options=`/`href=`, `</>`), keeps any other tag as written, and prints `\<` as `<`. `out.line(style, text)` does the same |
| `$this->newLine($n)` | `$n` line ends |
| `$this->table($headers, $rows)` | Symfony's `Table` in its `default` style (`+`, `-`, `|`): each column as wide as its widest cell (`Helper::width`: wide East Asian characters count 2, combining marks 0), a cell with line breaks on several lines, a row that isn't an array or a cell that is one PHP's exception |
| `$bar = $this->output->createProgressBar($n)`, `advance($step)`, `start()`, `finish()` | Symfony's `ProgressBar` on stderr (`ProgressBar::__construct` takes `getErrorOutput()`), with `SymfonyStyle`'s bar characters (`▓`, `░`), undecorated: a new line per redraw (before every redraw past step 0 with Symfony Console 8.1, before every redraw but the first with 7.4 and 8.2: read from the app's own `vendor/symfony/console`), drawn at the last step and otherwise at most every 1/25 s, on a new tenth of the way or after a second. How many lines it prints depends on the time, in PHP as in Rust |
| `$this->call('x', [..])`, `callSilently('x', [..])` | the other command's `run`, with the caller's output or none (PHP's `NullOutput`); its arguments by name (`'--limit' => 5`). A command that isn't translated, or arguments its signature doesn't take, make the caller a gap |

The `File` facade, `Illuminate\Filesystem\Filesystem` and the paths helpers run on the file system
as PHP does: `File::isDirectory()`/`is_dir()`, `exists()`/`file_exists()`, `isFile()`/`is_file()`,
`missing()`, `ensureDirectoryExists()` (`mkdir` recursive, `0755`), `copy()`, `glob()` (libc's
rules: `*`, `?`, `[..]`, a leading dot matched only by a dot, sorted), `directories()`, `files()`
and `allFiles()` (Symfony Finder: dot files and VCS directories skipped, symlinked directories not
followed, sorted by path; each found file's `getExtension()`, `getFilename()`, `getPathname()`,
`getRelativePathname()`, `getRelativePath()`), `basename()`, `dirname()` (`zend_dirname`),
`File::extension()` and `File::name()`. A failure is PHP's warning as Laravel raises it
(`ErrorException`, `mkdir(): File exists`), a missing directory for Finder its
`DirectoryNotFoundException`. `foreach` over such a list is a Rust `for`, with `continue` and
`break`. `base_path($path)` is under the Rust app's own base path (`APP_BASE_PATH`, made absolute
as PHP's `dirname(__DIR__)` is), and `public_path()`, `storage_path()`, `resource_path()`,
`app_path()`, `database_path()`, `config_path()` and `lang_path()` under it, joined as Laravel's
`joinPaths()` joins them.

### More command rules (v0.11)

Commands (and the app's model methods they call) gained the constructs a setup or seeding
command uses (`src/body_console.rs`, `target/console.rs`); each follows Laravel 13's source:

- **A query's `delete()` and `update([...])`** (`Model::query()->whereIn(..)->update([..])`, also on
  a relation): Eloquent's `Builder::delete()` / `update()`, one statement, no model events, no
  casts (the values are bound as they are), and `update()` sets `updated_at`
  (`addUpdatedAtColumn`, `freshTimestampString()`) unless the array does. laravel-rust's
  `delete()` and `update_values()` run no hooks either. A model PHP soft-deletes
  is updated instead ([soft deletes](#soft-deletes)). A column whose model write would cast the value (`array`,
  `json`, `hashed`, `encrypted`), an eager load or a row lock on the query is a gap.
- **A `hashed` column written from text** (`'password' => 'secret'` in `create`, `firstOrCreate`,
  `updateOrCreate`, an attribute set): `HasAttributes::castAttributeAsHashedString`. A value
  `Hash::isHashed()` recognizes is kept once `Hash::verifyConfiguration()` accepts it (bcrypt, a
  cost no higher than `BCRYPT_ROUNDS`; anything else is its `RuntimeException`); other text is
  `Hash::make()`, which is laravel-rust's `hash::make` (`$2y$`, `BCRYPT_ROUNDS`, the same
  variable both apps read). PHP's `password_get_info()` is followed byte for byte (`$2y$` and 60
  bytes; `$2b$` isn't a hash to PHP and is hashed again). The change check compares the hashes,
  so text always counts as a change (a new salt), as in PHP (`crate::php::hashed_cast`).
- **A `foreach` over rows written in the code**: an array literal, a constant of the class
  (`self::ROWS`, or `static::` on a final class) or a variable set to one in the same block and not
  changed since, with `[$a, $b]` or `['k' => $a]` destructuring. The body is translated once per
  row with the key and the values put in as the literals they are, each pass in its own scope (a
  read of a loop variable after the loop is a gap); a body that changes a loop variable, stops the
  loop (`break`, `continue`, `return`) or shadows one in a closure is a gap.
- **`each()` over a query** (`Model::query()->pluck('col')->each(fn)`, `->cursor()->each(fn)`,
  `->lazy()`): a loop over the column's values in their own type, or over the models. PHP's
  `each()` stops when the callback returns `false`: a closure's body is the loop's when it never
  returns (and only reads what it `use`s: each call gets its own copy), an arrow function's when
  it calls one of the app's methods declared `void` (or one returning a number, text or the model
  itself). The callback's parameter type must take the items as they are. `cursor()` reads the
  rows as the loop goes; the generated code reads them before it (laravel-rust's `get()`), which
  differs only when the loop's own writes change which rows the query matches.
- **`static::query()` / `self::query()`** in one of a model's own methods is the model, when no
  other model of the app extends it (late static binding would name the subclass).
- **A container singleton's array of objects** (`$shelf->all()` with `@return array<string,
  Format>`, the element one of the app's interfaces, named as the file imports it and unique
  among the app's classes): the body keeps it as PHP holds it (`Ty::Php`, a `php_rt::Value`), a
  `foreach` takes it object by object (the interface's trait object, out of the services'
  `dyn_<trait>()`), its key typed by the docblock, and the object's methods and `count()`,
  `array_keys()`, `implode()` of the array are islands. This is how a command reads the
  definitions the app's modules register at boot (`Modules\*\Providers`, `cognate_booted()`).
- **`random()`** on a collection of models: `Arr::random()`'s `(new Randomizer)->pickArrayKeys(..)`
  with PHP's default engine, the CSPRNG: one model picked uniformly (`crate::php::random_pick`),
  and "You requested 1 items, but there are only 0 items available." with none. Its value has no
  seed, so a test compares what it picked by shape, never by value.
- **`groupBy('col')`** on models (by an integer or text column: groups keyed as PHP keys them, a
  boolean as its integer, null as `""`, in the order their first model came), `$groups[$key] ??
  collect()`, and **`sortBy('col')`** on an integer column (`asort`, `SORT_REGULAR`, stable,
  keys kept).
- **`Cache::rememberForever($key, fn)`** (also `remember($key, $ttl, fn)`, `sear()`) returned by
  one of the app's functions is the closure's value, computed on every call; `Cache::forget($key)`
  has nothing to forget. This is rule (A), for a store the generator can't prove is `database`
  (v0.12 shares a `database` store: [the PHP app's cache store](#the-php-apps-cache-store-shared-v012)); recomputing is proved
  equal to PHP's cached value only when **the closure reads the code and its constants alone**:
  literals, constants (`X::C`, `X::class`), its own local variables, operators, array reads and
  writes, `isset()`, `empty()`, `match`; no call, property, `new`, `$this`, `use`d variable or
  `echo`. Its value is then the same on every call, whatever PHP's store holds. A closure that
  reads anything else (the database, as a model method's closure over its relations does) equals
  PHP's cached value only while the app forgets the key on every change to what it reads; a
  change without a forget gives PHP the old value and the Rust app the new one. The generator
  can't prove that, so it is a `not_yet` gap and a review entry (`cache:<file>:<line>`, kind
  `cache`) whose proposal is `recompute`; a human who checked the app's forgets approves it with
  `--decisions`, bound to the file's SHA-256 like every decision, and the function is translated.
  The key and the time to live are evaluated first, as PHP evaluates them.
- **A package model's write through the bridge** (`Tenant::firstOrCreate([..], [..])`,
  `create([..])`, `updateOrCreate([..], [..])` on a model whose class extends a package's model):
  the package fires its own model events around the write (stancl/tenancy's `Tenant`:
  `$dispatchesEvents`, and `TenantCreated` creates and migrates the tenant's database through
  the jobs the app's `TenancyServiceProvider` lists), which only PHP runs, so it is class (b). The
  write goes to the PHP app as an `adapter_call`: a static adapter method
  (`"on": {"class": ..}`, the arrays as `array<string, T>` parameters, `"returns": {"kind":
  "value"}` with the row's key) that `cargo cognate bridge adapters` writes, then the model is read
  back by its key. The unit lists it under `bridged`, with the evidence. It is wired in a
  command (which has no user) and in a handler none of whose routes has a session; values of
  more than one type in one array, or a computed array, keep the (b) gap.
- **`$tenant->run(fn)`** in a command runs the closure in the tenant as in a handler
  (`crate::bridge::run_in`); the command's crate registers the bridge provider like the web app's.
- **`tenancy()->central(fn)`** (stancl/tenancy 3 `Tenancy::central`), returned, assigned or run
  for its effect: the closure's statements run outside the tenant, on the app's default (central)
  connection and with no tenant context (`crate::bridge::central`, `cognate::without_context`),
  and the tenant around it is current again afterwards. A callback that takes the previous tenant
  is a gap. PHP doesn't initialize the tenant again when the callback throws (nor does
  `$tenant->run(fn)`: PHP stays in that tenant); the generated scope ends either way. So what may
  read the tenant after such an error was caught is a gap: a query on the current connection, a job,
  a bridge call or `tenant()` in the `catch`, after a method that caught it, or in a job's
  `failed()`. A route answers 501 when one of its middleware does that after `$next` and what runs
  inside it may throw from such a callback. A `catch` that doesn't depend on the tenant translates.
- **`#[ObservedBy(X::class)]`** (and a list) on a model is read as Laravel 13's
  `HasEvents::bootHasEvents` registers it: those observers first, then the providers'
  `observe()` calls. An observer method that runs before a write (`creating`, `updating`,
  `saving`) is still a gap: it can change or stop the write.

### More command rules (v0.12)

Commands and the app's functions they call gained what a seeding command uses; each rule follows
PHP 8.4 / Laravel 13.45:

- **`for` with `continue`** (`php.rs`): `for (init; cond; step)` is `init; while (cond) { body;
  step; }` with `step` copied in front of every `continue` of the loop (the copies count as
  expressions of the body). A `continue` inside a `try` stays unsupported (`step` would run
  inside the `try`, before its `finally`), so do several conditions.
- **`break` / `continue` in a body's loop**: a loop the rules render as a Rust `for` / `while`
  (models, a JSON list, `while`) takes `break;` / `continue;` of its own in its body, at any depth
  of `if`s; inside a `try`, another loop, an unrolled loop or a tenant's rest it stays a gap.
- **`switch`** (`php.rs`): an `if` chain, each group of labels `$var == A || $var == B` (PHP's
  loose comparison, in the cases' order), `default` the `else`. Exact when the subject is a
  variable (PHP reads it once), no case with statements falls through into the next (each ends
  with `break`, `return`, `throw`, `continue 2` or `break 2`), a `break` sits only at the end of
  its case and `default` has its own body; otherwise the whole `switch` stays unsupported. In a
  case, `continue 2` / `break 2` are the loop around the `switch`'s `continue` / `break`;
  `continue` acts like `break` on a `switch` in PHP and stays unsupported; a loop inside a case
  counts its own levels.
- **Numbers PHP computes** (islands, `services.rs`): a float with an operand of any other type is a
  float (`+ - * /`, PHP's result or its `TypeError`), `min()` / `max()` over floats a float, so an
  island like `($months - 2) / 3 + ($n / 8)` gives the body a float. An island binds a point in
  time's Carbon call (`$born->diffInMonths(now())`) as the body translated it.
- **Islands with their own loops**: a statement island may hold `break` / `continue` of a loop
  inside it (a `foreach` over an array with an early `break`); a `return`, or a jump of a loop
  outside the island, keeps it a gap. `mt_srand($seed);` is an island statement, and `++$i` /
  `$i++` on an integer variable is an expression the services rules translate (the variable is
  written back to the body). An island evaluates the nodes it binds from the body once, before
  it runs: a node that draws a random number, writes a model or assigns (`array_rand()`,
  `->save()`, `++`) stays inside the island, so it runs where PHP runs it (a pick in a loop runs
  once per pass). `COGNATE_DEBUG_ISLANDS=1` on `cargo cognate generate` prints why a statement
  island failed.
- **A float in a string** (`"{$months} months"`) is PHP's text for it (`precision=14`,
  `crate::php::float_text`), not Rust's shortest form (a v0.11 bug the garden e2e found).
- **`array_rand($array)`** (one key, `php_rt::array_rand`): PHP 8.4's `php_array_pick_keys()` on
  the default engine, the MT19937 `mt_rand()` / `mt_srand()` share: `php_random_range(0, n - 1)`
  (the unbiased range, even in `MT_RAND_PHP` mode) and the key at that position; an empty array
  is PHP's `ValueError`. PHP draws over the hash table's used slots: for an array that lost
  elements to `unset()` the pick is still uniform, but a seeded engine picks another key.
- **A property's literal default** (`private array $names = ['a', 'b'];`, read as
  `$this->names[..]`): the literal, when the class (and the traits it uses) never writes the
  property: no assignment to it or into it, no `++`/`--`, `unset()`, reference or `foreach` by
  reference, and no call gets it except ones that only read an array (`count()`,
  `array_rand()`, `in_array()`, `implode()`, ...). The property must be private, or the class a
  command (the container builds it, no subclass redeclares it).
- **`new Model([..])`** (`body_upsert.rs`): `firstOrNew()`'s new path alone (Laravel 13.45
  `Model::__construct` fills the attributes as `Builder::newModelInstance` does, nothing is read
  from the database): the model's `save()` inserts it with the events and observers PHP fires on
  insert, and the rest of `firstOrNew()`'s rules (a read before the save, `$attributes` defaults,
  attributes set afterwards) apply.
- (v0.12) **`throw ValidationException::withMessages(['field' => 'message' | ['message', ..]])`**:
  Laravel 13's factory adds each message to a validator's message bag in order (once per key:
  `MessageBag::add`), and the exception's message is `summarize()`'s (the first message, then
  "(and N more error(s))"). The generated code raises laravel-rust 0.1.5's `InvalidInput` with the
  same (field, message) pairs in order, as a 422 error
  (`laravel::Error::new(422, InvalidInput::new().with(..))`): its `Display` writes the same summary
  (src/validation/invalid_input.rs:136-153) and laravel-rust renders it as a failed `validate()`
  (422 JSON with `message` and `errors`, or a redirect back with the errors and the old input,
  invalid_input.rs:157-176). Keys must be literals and messages text (`__()` included); a computed
  array is a gap. In a command it ends the command with an error, as PHP's uncaught exception
  does (exit code 1 on both sides; the error text on stderr isn't compared).
- (v0.12) `tenant()->getTenantKey()` without `?->` is PHP's `Error` ("Call to a member function
  getTenantKey() on null") when no tenant is initialized, and the key's text otherwise
  (`crate::php::must_some`); `tenant()?->getTenantKey()` stays the optional key.

- **`Enum::tryFrom($v)`** in the services rules is `?Enum` (`try_from_value`), so its methods stay
  callable: **`$e?->method(..)`** on an optional object runs the method when there is one
  (arguments evaluated only then, as PHP) and gives null otherwise; on an object that can't be
  null it is the plain call; `?Enum === Enum::Case` compares the case. `$this` in an enum's
  method compares as the case it is. services-app's `Tier` case (`labelOf`, `rewards`, `isTop`) is
  checked against PHP.
- **`$m->method()` on a model that may be null** (no `?->`): PHP's `Error` ("Call to a member
  function method() on null", before the arguments are evaluated) when it is null, else the
  method (`crate::php::must_some`).
- **Text written to a `date`-cast attribute** (`'born_on' => $d->toDateString()`): Eloquent stores
  `fromDateTime()`'s `Y-m-d H:i:s` text (Laravel 13.45 `HasAttributes.php:1096`, `:1625`). On
  PostgreSQL a `date` column keeps that text's day, the `Date` the generated model writes, so the
  write is translated with a run-time check of the default connection's driver
  (`crate::php::date_cast_from_text`): any other driver answers 501 (a
  [run-time guard](#run-time-guards), a run-time gap in the report) instead of storing a value PHP
  wouldn't. Empty text and `0` are
  PHP's database error; a form `date_from_text` doesn't read answers 501. A model with its own
  `$connection` keeps the gap.

### The PHP app's cache store, shared (v0.12)

`Cache::rememberForever()` (and `sear()`), `Cache::remember()` with an integer or `null` time to
live, and `Cache::forget()` read and write **the PHP app's own cache store** when the generator
proves it is the `database` store: both apps see the same entry, stale or fresh, so the
translation is equal to PHP by construction, with no decision (generators v0.11 needed a human's
`recompute` answer for a closure that reads the database).

**The proof, at generation time** (`src/cache_store.rs`):

- `config/cache.php` (or Laravel's own copy in `vendor/laravel/framework/config/cache.php`), with
  Laravel's own `stores` merged in (`LoadConfiguration::mergeableOptions`, Laravel 13.45
  `src/Illuminate/Foundation/Bootstrap/LoadConfiguration.php:140-152`): `default` is a literal or
  `env('CACHE_STORE', '<literal>')` whose literal names a store with `driver` `database`. Each
  store's driver, its `connection` and `table` (literals or `env()` with a literal default), and
  `prefix` (a literal, `env('CACHE_PREFIX', ...)`, or Laravel's own
  `Str::slug((string) env('APP_NAME', 'laravel')).'-cache-'`, also with `'_'`) are read; the store
  itself is chosen at run time from the environment, as `CacheManager::store()` chooses it
  (CacheManager.php:65-70, :116-127, :184-218, :460-497).
- No listener of Laravel's cache events (`Illuminate\Cache\Events\*`; `Repository` fires them on
  every call): the app's own code (`app/`, `Modules/`, `routes/`, `bootstrap/`, `config/`) must not
  name them, php-facts' wildcard listeners must not match them, and no package Laravel discovers
  (`vendor/composer/installed.json`, `extra.laravel.providers`) may name them. A package listener
  makes every `Cache::` call a `(b)` gap, the app's own a `not_yet` gap.
- No stancl/tenancy (`vendor/stancl/tenancy`, `config/tenancy.php` or the audit's packages): a call
  that may run in a tenant is `not_yet` (its cache bootstrapper changes the store per tenant).
- **The value is plain** (`null`, booleans, numbers, text, arrays of those), proved from the
  closure's PHP: model columns whose cast is plain (`int`, `float`, `boolean`, `array`, `json`,
  `decimal:*`, `encrypted`, no cast), a backed enum's `->value`, relations read into arrays through
  `get()->map(fn ..)->all()`, `groupBy()`, `sortBy()`, `values()`, the model's own methods that
  return such arrays (read recursively), literals and scalar functions. A date (`created_at`, a
  `datetime` cast), an enum case, a model, a collection returned as it is, or anything the check
  can't read is a `not_yet` gap with what it found: `serialize()` writes an object with its class,
  which the Rust app can neither write nor read. An `array`/`json` cast the generated model keeps
  as text (a `text` column on PostgreSQL, models.rs) is a gap too: its translated read is the
  JSON text, not PHP's array.

Two body rules came with it (any body, not only cache closures): `$model->field->value` on a
column cast to a string-backed enum reads the case's value (the generated enum serializes to it),
and `$model->method();` as a statement calls a method the model's class declares (not static, a
scope, an accessor or a relation), its result dropped (`$line->forgetTimetable();`).

When the default store isn't `database` (`file`, `redis`, ..., or a config the generator can't
read), the v0.11 rule stays: a closure over the code and its constants is recomputed, any other
waits for a `recompute` decision (`cache:<file>:<line>`); its review entry now says why the store
isn't shared.

**Locks.** Only the calls above are translated. Code with `Cache::lock()` isn't, and neither is a dispatch of a
`ShouldBeUnique` job, so with PHP connected [PHP answers those routes](#routes-left-to-php) and keeps the lock.

**What the generated app does** (`src/php_cache.rs`, from `templates/laravel-rust/php_cache.rs`
and `php_serialize.rs`, generated only when a translated body uses it):

| Store (run time) | Generated app |
| --- | --- |
| `database` | The PHP app's table (`DB_CACHE_CONNECTION`, `DB_CACHE_TABLE` as config/cache.php reads them), through laravel-rust's query builder (a query joins an open transaction). One row by `prefix.key`; `value` is PHP's `serialize()` text, base64 when it holds a NUL byte on PostgreSQL and SQLite (`DatabaseStore::serialize()`/`unserialize()`, Laravel 13.45 `src/Illuminate/Cache/DatabaseStore.php:603-635`); `expiration` is integer seconds, `now + ttl` (:189-204), `forever()` 315360000 s (:329-332). A read ignores a row whose `expiration` isn't after now and deletes it with its `flexible()` marker (:127-167, :464-478); `forget()` deletes the key and its marker (:447-455). |
| `array` | In memory for as long as PHP's application lives: one request (a global middleware scopes it, as the built-in server and `artisan serve` boot a fresh application per request), or the process for a command (`ArrayStore`, :85-102, :112-120, :163-166, :204-213, :272-275, milliseconds as PHP computes them). |
| anything else | Fails closed: the call is a [run-time guard](#run-time-guards) (a `501`, a command's non-zero exit), never a miss. A store config/cache.php doesn't define is PHP's `InvalidArgumentException`. A store laravel-rust 0.1.5 doesn't define itself (`file`, `memcached`, `dynamodb`, ...) already stops the app at boot ("default cache store `file` isn't defined", `laravel-rust-core` 0.1.5 `src/config/cache.rs:24-25`). |

Laravel's `Repository` semantics are kept: a cached `null` is a miss (`rememberForever` computes
again), `remember()` with a time to live of zero or less forgets the key (`Repository::put`,
:368-397). A cached value of another type than the function returns is PHP's `TypeError` where PHP
throws one: an array for a scalar, anything but an array for an `array`, and, in a file that declares
`strict_types=1`, a scalar for another scalar. In any other file PHP converts some of those scalars
and refuses the rest by rules the generated code doesn't follow, so the read answers 501 (a
[run-time guard](#run-time-guards)). An integer for a `float` is widened in both, as PHP does. An
entry the codec can't read (an object, a reference, a malformed value) answers 501 too. The clock is
the generated clock (`crate::clock`), so a replayed request expires entries at the recorded time.

The codec (`php_serialize.rs`) is checked against PHP's own `serialize()` on 58 values
(`tests/php_serialize.rs`, `tests/fixtures/php-serialize-cases.json`, made by
`php-serialize-cases.php`): integers, floats (`d:` + `php::float_export`, the one float printer:
`1.0E+25`, `-0`, `INF`, `NAN`, `5.0E-324`), text with NUL and UTF-8 bytes, lists, maps, integer
keys from numeric text (`"10"` is `i:10`, `"01"` and `"-0"` stay text), nested arrays.

laravel-rust 0.1.5's own cache isn't used, and three of its behaviours are upstream candidates:
its `Repository` stores JSON (`laravel-rust-cache` 0.1.5 `src/cache/repository.rs:688-717`) and a
store's raw handle isn't public (`CacheManager::resolve`, `src/cache.rs:155`); its database store
keeps `expiration` as a rounded timestamp (`src/cache/database.rs:394-403`, written at :199); its
default prefix is `{slug}_cache_` (`laravel-rust-core` 0.1.5 `src/config/cache.rs:451-453`).
laravel-rust also refuses to start when `CACHE_STORE` names a store it doesn't define
(`src/config/cache.rs:24-25`, `from_env` :75-84): the generated app declares its own `cache`
config section (`#[laravel::config::section]`) that adds PHP's `array` as laravel-rust's `memory`
store, so a run with `CACHE_STORE=array` (phpunit's) starts.

In the differential test the PHP side runs with phpunit's `CACHE_STORE` (usually `array`): the
Rust candidate must get the same `CACHE_STORE` (the replay scripts pass it).

### Laravel's HTTP client

`Http::withHeaders([..])->withBody($body, $type)->post($url)` (and `get`, `put`, `patch`,
`delete`, `head`; `withToken()`, `acceptJson()`, `asJson()`, `post($url, $data)` with an array)
is `crate::http_client::Pending::new("POST", url).header(..).body(..).send().await?`, in handlers,
jobs, commands and the app's functions (`src/http_client.rs`). It keeps Laravel's semantics: a
request returns its response whatever the status (no `throw()`); `successful()` is a 2xx status,
`ok()`, `failed()`, `clientError()`, `serverError()`, `status()`, `body()`, `json()` and
`header($name)` read it; a connection that fails throws `Illuminate\Http\Client\ConnectionException`;
`withBody()` and `asJson()` replace a `Content-Type` that `withHeaders()` set, as
`contentType()` assigns it; a header given twice gets both values (`array_merge_recursive`);
`array_filter([..])` around the headers drops a value PHP calls false (null, `""`, `"0"`); `$data`
is sent as `json_encode` writes it; Guzzle's `User-Agent: GuzzleHttp/<major>` is sent unless the
code sets one (v0.10: the major version of the app's own Guzzle, `ClientInterface::MAJOR_VERSION`
in its `vendor/`, else its `composer.lock`, else 7). It sends with laravel-rust 0.1.5's own client (`laravel::http::client`, the
`reqwest` client the generated app already depends on through `laravel-rust`), so
laravel-rust's `client::fake()` answers it in the app's tests.

Inside a differential replay it never reaches the network: the answers the recording holds for
the replayed request (`X-Cognate-Replay-Http-Fakes`, [diff.md](diff.md)) answer its calls in order, the
next one when its method and URL are the call's, and any other call fails with
`StrayRequestException` ("Attempted request to [url] without a matching fake."), as PHP's shim
refuses it with `Http::preventStrayRequests()`. The answers are a Tokio task-local value of the
request's future (`crate::http_client::replayed`, which the replay shim wraps around the request,
behind the same checks as `X-Cognate-Replay-Now`), and a process that is a replay copy refuses a call made
outside them (a spawned task).

Since v0.10 (Laravel 13.45 `PendingRequest::send`, Guzzle 8 `Client::applyOptions`):

- `asForm()` sends `$data` as `http_build_query($data, '', '&')` writes it (`+` for a space,
  nested arrays as `key%5Bsub%5D`, `null` left out, `true`/`false` as `1`/`0`, a float as PHP
  prints it) with `Content-Type: application/x-www-form-urlencoded`.
- `get($url, $query)` and `head($url, $query)` replace the URL's query with
  `http_build_query($query, '', '&', PHP_QUERY_RFC3986)` (`%20` for a space; text as it is,
  `null` keeps the URL), as Guzzle's `query` option does.
- `timeout($seconds)` limits each attempt (Laravel's default, 30 seconds, is laravel-rust's).
  The message of the `ConnectionException` a timeout throws is laravel-rust's, not cURL's (which
  carries the milliseconds it waited, and differs from run to run in PHP too).
- `retry($times, $sleepMilliseconds, $when, $throw)` (also by name, `throw: false`, and a list of
  waits, `retry([100, 200])`, which gives one attempt more than waits) runs `send()`'s loop over
  Laravel's `retry()` helper: a successful response is returned; a failed one (4xx, 5xx) throws
  a `RequestException` when an attempt is left and `$when` (called with that exception) agrees,
  and on the last attempt of a retried request when `$throw` is on; any other response is
  returned. A thrown exception (a failed connection included) is retried while attempts are left
  and `$when` agrees, after the wait (the list's entry for the attempt, else the fixed one). The
  `RequestException`'s message is `RequestException::prepareMessage`'s: the status, then Guzzle's
  `Message::bodySummary` of at most 120 bytes (` (truncated...)` after a longer body, a split
  UTF-8 character dropped, none for an empty body or one with a control or format character). `$when`
  is a closure whose body is one `return` of a boolean over the exception (`fn (Throwable $e) =>
  $e instanceof ConnectionException`); a wait computed by a closure and a `$when` that reads
  other variables are gaps. In a replay each attempt takes the next recorded answer, as each
  attempt was a call when the test ran.
- `Http::pool(fn (Pool $pool) => [$pool->get(..), $pool->as('name')->post(..), ..])` sends the
  requests together (`crate::http_client::pool`, every one at once in the same task, as
  `PendingRequest::pool` does with its default concurrency), keyed as `Pool` keys them: the next
  integer, or the `as()` name. A failed connection is a value among the results, not thrown, as
  PHP keeps the `ConnectionException` there. `$responses[$key]->status()` (and the response's
  other methods) reads one; an exception in its place is PHP's `Error` ("Call to undefined
  method"), a key the pool doesn't hold PHP's warning. Iterating the results is a gap: PHP's
  array holds them in the order they arrived. In a replay the requests take the recorded answers
  in the pool's order.

One difference has no laravel-rust 0.1.5 counterpart (a): its client is reqwest 0.13.5's, which
adds `Accept: */*` to a request that sets no `Accept` (`ClientBuilder::new`,
`src/async_impl/client.rs:285`, merged into each request at :2631-2635), and the transport hook
laravel-rust gives (`configure_transport`) can only add default headers (`default_headers`,
:1172-1177), never remove one; Guzzle sends no `Accept` there. `*/*` is what a missing `Accept`
means (RFC 9110, 12.5.1), so only a server that reads the raw header can tell.

Measured (v0.10, `sync-app`'s differential test): the same commands on PHP (Laravel 13.45,
Guzzle 8) and on the crate generated from that copy print the same bytes, and leave the same
rows (beds, seedlings, 29 journal lines in the same order: `created`, `saved`, the second
observer's `saved`, then on a rerun only the `saved` lines, on a new height `updated` then
`saved`; the station `firstOrNew()` inserts, then finds, then updates). Its recording server
received the same 14 requests (method, URL with the query, the form body with nested arrays, a
float and UTF-8, `Content-Type`, `Authorization`, `User-Agent: GuzzleHttp/8`, three attempts of a
retried call), apart from reqwest's `Accept: */*`; the messages of the `RequestException`s
(`bodySummary` cut at 120 bytes) are the same. On PostgreSQL both apps skip the row another
session holds `for update` (PHP sends `FOR UPDATE SKIP LOCKED` as written, laravel-rust
`for update skip locked`). The queued job fails for good after its second run on both
(`$maxExceptions = 2` of `$tries = 4`), and `failed()` writes the same line.

Attachments are gaps.

## Application services

The app's own classes that no other generator owns (under `app/**` and `Modules/**`, outside
`Http`, `Models`, `Jobs`, `Console`, `Policies`, `Providers`, `Filament`, `Livewire` and the like)
are translated into plain Rust modules, `src/services/<namespace>.rs`, over PHP's value semantics
(`src/php_rt.rs`, copied from `crates/cognate-gen/templates/laravel-rust/php_rt.rs`). The
translation uses no Laravel Rust API, so it doesn't depend on the release.

The translation is a tree (`php_ir`, see [Layers](#layers-facts-ir-target)) the target prints:
`src/services/<namespace>.rs`, the equivalence driver's arms in `src/services/mod.rs` (derived
from the methods' signatures) and the islands inside handlers, commands and jobs come from the
same nodes.

- A class becomes a struct (promoted constructor parameters and properties as fields, in PHP's
  declaration order) with an `impl`: `new` for the constructor, associated functions for static
  methods, `const` for scalar class constants and a function for array constants. A readonly
  value object derives `Clone, Debug, PartialEq`. An interface becomes a trait, a backed enum a
  Rust enum with `value()`, `from_value()`, `try_from_value()` and `cases()`.
- Types come from the PHP hints: `int` is `i64`, `float` `f64`, `string` `php_rt::Str` (bytes),
  `bool` `bool`, an app class its struct, `?T` `Option<T>`. `array`, `mixed` and untyped values
  are `php_rt::Value`, a PHP array with PHP's semantics (ordered int and string keys, copy on
  write); the docblock shapes (`list<int>`, `array{a: int}`, `@phpstan-type`) are recorded in the
  catalog. A value that leaves an array for a typed slot goes through PHP's `strict_types` check
  (`TypeError`), or the coercive one when the file doesn't declare `strict_types`.
- Every method returns `php_rt::Result<T>`: any PHP call can throw. `throw new X($message)` is an
  error with PHP's class and message.
- Objects of a class with a mutating method (`$this->x = ...`, `$this->n++`) are passed as
  `&mut`, others as `&`; an interface parameter is `&dyn Trait` or `&mut dyn Trait`. Local
  variables are typed from their assignments (they become `Value` when the types differ).
- Statements: assignments (also compound, `[$a, $b] = [...]` and array element writes), `if`,
  `foreach`, `while`, `for` (as `while`, when its body has no `continue`), `match`, `return`,
  `throw`, `unset`, `break`, `continue` (of the innermost loop: `break 2` and `continue 2` are
  gaps everywhere, never a jump to the wrong loop). Built-in functions: strings (`substr`, `str_pad`,
  `sprintf`, `number_format`, `implode`/`explode`, `strtr`, `trim`, ...), arrays (`count`,
  `array_map`/`array_filter` with arrow functions, `array_sum`, `array_values`, `in_array`,
  `array_fill`, `array_merge`, ...), numbers (`round`, `intdiv`, `min`/`max`, `abs`, ...),
  `hash`/`hash_hmac` (SHA-256), `hash_equals`, `base64_*`, `bin2hex`, `hexdec`, `json_encode`,
  `json_decode(.., true)`, `mt_srand`/`mt_rand`, `random_int`/`random_bytes`, `config()`,
  `time()` and `Carbon::now()->getTimestamp()`. `json_encode()` follows `JSON_HEX_*`,
  `JSON_FORCE_OBJECT`, `JSON_PRETTY_PRINT`, `JSON_PRESERVE_ZERO_FRACTION`, `JSON_UNESCAPED_*` and
  `JSON_THROW_ON_ERROR`; a constant of another flag is a gap, and a number that sets one answers 501.
- A parameter the body assigns is a `mut` binding; `$a ?? $b` evaluates `$b` only when `$a` is
  null (a `match`, so `$b` may throw).
- A method is translated in full or not at all. One that isn't returns `Cognate\NotTranslated`
  and the report has a gap with file and line: an Eloquent query, a framework type in a
  signature, traits, inheritance from a class that isn't one of the app's services and nullsafe
  access are `not_yet`; a class outside the app is (b); variable variables, dynamic calls and
  magic methods are (c).
- **Inheritance** (v0.10). A class that extends another of the app's service classes gets what
  its ancestors declare and it doesn't, as PHP resolves it, nearest ancestor first: their
  properties (an ancestor constructor's promoted parameters too) before its own, then constants,
  methods and interfaces. An inherited method keeps its declaring class (`self::` names it, its
  gaps point at its file) and `$this->m()` in it reaches the subclass's `m`, PHP's late binding: a
  template method in an abstract class calls each subclass's hook. An abstract class has no
  objects; its abstract methods are stubs no code calls, and dispatches leave it out.
  `parent::m()` in an instance method (v0.11) calls the nearest ancestor's `m` without late
  binding: that method is copied into the class as `cognateParent_<Class>_<m>` (its declaring
  class and file kept, its own `parent::` calls resolved from there) and called there; `$this->x()`
  inside it still reaches the subclass's `x`. A constructor's `parent::__construct()` is composed
  as above; a static `parent::m()` isn't followed yet.
- **Interface-typed values** (v0.10). A return, property or local typed with one of the app's
  interfaces is a boxed trait object (`Box<dyn Trait>`): an object of a class that implements it
  is boxed into the slot, an untyped value is converted by the interface's `dyn_<trait>()` (PHP's
  `TypeError` when it holds something else). The translator checks whether copying the object
  with `box_<trait>()` would leave two names that can observe a change.
- **`app($class)` in a service** (v0.10). `return app($class);` into an interface slot, with a
  class string computed at run time (a `config()` value, typically): the container builds the
  class the string names among the interface's concrete implementors (no constructor
  arguments, no binding that builds something else); another app class is PHP's `TypeError` on
  the return, any other string the container's "Target class [..] does not exist.".
- **Null checks narrow** (v0.10). After `if ($x === null) { throw ..; }`, inside
  `if ($x !== null) { .. }`, after `$x = <not null>` (and `is_null()`, `!`, `&&`, `||` of those),
  a nullable variable is its value: the branches that fall through join, a loop or a `try` that
  assigns it widens it again, and an object whose methods mutate it isn't narrowed (its copy
  would take the change).

### Object handles in services and handlers

PHP assignment gives a second variable a handle to the same object. After
`$b = $a; $b->bump();`, reading `$a->count` sees the change. An independent copy would give the
wrong answer. Both generators check the operations that can expose a copy, including the
arguments a constructor keeps, calls inside closures and writes through a nested property.

- A new object can have a single owner. For example, a local `new Crate(new Counter)` can
  change its inner counter in place. A constructor that keeps the same mutable argument in two
  properties cannot rely on that rule. When a call would make two incompatible borrows, the
  report identifies the unsupported operation.
- PHP can replace an object parameter inside a method and leave the caller's variable alone.
  Cognate stops at a reassignment that a borrowed parameter cannot represent. A local variable
  can receive a fresh object. An enum parameter can receive another case.
- A strict null test can use a public getter that only reads an initialized nullable field
  in the same module. Returning a mutable object to the caller requires a separate check.
  The native JSON writer rejects a service object or a raw enum case it cannot represent.
  A backed enum's explicit `->value` is a scalar.
- A typed `instanceof` can use the declared parent and interface chain. A test whose result
  needs an unknown concrete implementation stays untranslated. A catch block must see the same
  class relationships as it does in PHP.
- Two distinct instances can have equal properties. Comparing their contents cannot implement
  PHP's strict object identity. The check also covers a body that stores an object in an
  untyped value and then compares untyped values. This can include unrelated values in that
  body. Strict null checks and comparisons between enum cases have separate rules.

The [object examples](../crates/cognate-gen/tests/fixtures/handles-app/cases.json) give the
expected translation status for each case. The fixture includes responses from Laravel 12 and 13.
A gap names the unsupported operation in the report and the generated app stops with HTTP 501
when it reaches that operation.

### Classes only PHP runs

A service only forwarded routes reach (the rule of [`http_forward`](#the-bridge-http_forward),
"Classes only forwarded routes reach", `forwarded.rs`) is never called by the Rust app: its
methods run in PHP, behind those routes. Since v0.8 that covers its untranslated methods too,
not only its package constructs: a method the services rules couldn't translate isn't a gap of
the Rust app. Its `not_yet` gaps are dropped, the unit lists the class as bridged
(`http_forward`, with the files that name it) and keeps their count in
`details.forwarded_only`, and `coverage.methods_forwarded` counts those methods, apart from the
translated ones. A method only forwarded routes call, on a class other code reaches too, is
moved the same way (`details.forwarded_methods`). `dynamic` gaps stay, and a unit with no gap
left is `generated`.

### PHP's semantics (`php_rt`)

The runtime's rules are PHP 8.4's, and each one is checked against PHP (`tests/php_rt.rs` runs
thousands of generated values through both). Where PHP 8.3 to 8.6 differ, the app's PHP range
decides ([below](#what-php-changed-from-83-to-86)):

- Integers are `i64`. A typed `+ - *` that overflows is a [run-time guard](#run-time-guards) (PHP
  goes on with a float; the typed slot can't hold one). Untyped values
  overflow into a float as PHP does. `/` of two integers is an integer when exact, a float
  otherwise; `intdiv` and `%` by zero throw `DivisionByZeroError`; `%` has the dividend's sign;
  `<<` and `>>` by a negative count throw `ArithmeticError`, by 64 or more give 0 (or -1), and
  `>>` is arithmetic. `(int)` of a float truncates. One no int holds wraps modulo 2^64 up to
  PHP 8.4, where NAN and the infinities give 0; 8.5 warns, an `ErrorException` under Laravel.
- Floats print with `precision=14` (`echo`, `(string)`, interpolation: `1.0E+25`, `-0`) and with
  `serialize_precision=-1` in `json_encode` (the shortest round-trip digits, `1.0e+17`) and in
  `serialize()` / `var_export` (`1.0E+17`). These rules are one source: the generator copies
  this section of `php_rt.rs` into every generated `src/php.rs` too (v0.12), so handlers,
  views and the cache codec print floats exactly as the services do, with or without services.
  `round` is PHP's `_php_math_round` step by step, 8.3's or 8.4's by the app's PHP range
  ([Run-time guards](#run-time-guards)); `sprintf('%.Nf')` rounds
  the exact binary value half to even, as PHP does (`sprintf('%.1f', 0.25)` is `0.2`).
  `number_format` takes PHP's integer path for ints and, from 8.4, for floats of 2^52 and more (exact),
  rounds to tens or hundreds with negative decimals, and prints `inf`/`nan` as PHP does.
- `zend_dtoa`'s quirks are kept: the shortest form rounds an exact tie to the even digit
  (`842892308120621.25` prints `842892308120621.2`), and with `precision=14` a 15-digit integer
  that ties keeps its trailing zero (`748745923184705.0` prints `7.4874592318470E+14`).
- `(int)` of a string is PHP's (`zval_get_long`): its leading number (`"12abc"` is 12, `"12."`
  is 12); a number that doesn't fit an int saturates to the nearest end, written as an integer or
  as a float (`"-1e30"` is `PHP_INT_MIN`), and an infinite one is 0, unlike `(int)` of a float.
  An `int` parameter without `strict_types` refuses (`TypeError`) a float, or
  a numeric string, whose number doesn't fit. The handlers' `(int)` and `$request->integer()` run
  the same code: `src/php.rs` carries php_rt.rs's "Numeric strings" section, as it carries its
  float formatting.
- Comparisons are PHP 8's: numbers and numeric strings as numbers, other strings byte by byte,
  null and bools as bools, arrays by size and then key by key; `===` compares type and value.
- `mt_srand`/`mt_rand` are PHP's MT19937 (the corrected `MT_RAND_MT19937`, and `MT_RAND_PHP`),
  per thread like PHP's per request: `mt_rand()` is the 32-bit output shifted right by one,
  `mt_rand($min, $max)` uses PHP's rejection sampling (two outputs, low word first, past 32 bits).
- `random_int`, `random_bytes` read the operating system's CSPRNG and fail closed
  (`Random\RandomException`) without one. Their output has no seed, so the equivalence test
  compares it by shape (`redact`), never byte for byte; `php_rt::set_random_source` replaces the
  source in tests.
- Reading a missing array key throws `ErrorException`, as PHP's warning does under Laravel; `??`,
  `isset` and `empty` don't.
- `config()` reads what the application installed with `php_rt::set_config`; before that it is a
  [run-time guard](#run-time-guards), so a key never reads as empty because nobody installed it. The clock is
  `php_rt::set_now` (tests) or the system clock.

#### What PHP changed from 8.3 to 8.6

`src/php_version.rs` (Go: `php/versions.go`) holds the versions the app's `require.php` admits and
the rules that depend on them. Where all of them answer alike, that is the answer; where they
don't, the request stops with a [run-time guard](#run-time-guards) that names the rule and the
range. A range that can't be read, is missing, or admits a version that isn't measured here (8.2,
or a later one) counts as all four. Measured on PHP 8.3.37, 8.4.28, 8.5.14 and 8.6.1
(`php/tests/fixtures/php-versions.json`, which both targets' tests read):

| | 8.3 | 8.4 | 8.5 | 8.6 |
|---|---|---|---|---|
| `(int)`, `%` or an array key from a float no int holds (NAN and INF too) | wraps, or 0 | as 8.3 | `ErrorException` | as 8.5 |
| NAN to a string, a bool or an array | `NAN`, `true`, `[NAN]` | as 8.3 | `ErrorException` | as 8.5 |
| `trim()`, `ltrim()`, `rtrim()` without a list, on a form feed | keeps it | keeps it | keeps it | strips it |
| `sprintf('%.f')`, a precision without digits | 6 digits | 6 digits | 0 digits | 0 digits |
| `sprintf('%f', -INF)` | `INF` | `-INF` | `-INF` | `-INF` |
| `hexdec()` past `PHP_INT_MAX` | a float | a float | a float | `ErrorException` |
| A `$2y$` text of 60 bytes whose cost isn't `04` to `31` and `$`, for a `hashed` cast | a hash | not a hash | as 8.4 | as 8.4 |
| `match` without an arm, on an enum case | `of type Suit` | `Suit::Hearts` | as 8.4 | as 8.4 |
| A `never` method that returns | `never-returning function` | `never-returning method` | as 8.4 | as 8.4 |
| An empty argument of `explode()`, `str_pad()`, `array_rand()` | 8.3's words | 8.4's words | as 8.4 | `explode()`'s names `str_split()` |

`max()` and `min()` of NAN stop on every range: the answer depends on the version and on whether
the call has two arguments, three or an array.

`UnhandledMatchError` quotes the value as PHP's built-in settings do
(`zend.exception_ignore_args=Off`, `zend.exception_string_param_max_len=15`). A php.ini made from
`php.ini-production` turns the first on, and PHP then names only the value's type.

Still open: Carbon's month and day arithmetic and its differences are measured only on PHP 8.4.28
with nesbot/carbon 3.13.2; whether timelib answers the same on 8.3, 8.5 and 8.6 isn't.

### Container singletons the service providers fill

A registry the app's service providers fill at boot (`$this->app->singleton(Registry::class)` in
one provider, `$this->app->make(Registry::class)->register(new Entry(..))` in the `boot()` of
others) is state PHP builds before any request. The generator replays it: `Registry::cognate_booted()`
is a new object, then every call the providers make on it, in PHP's order: the `register()` of
every provider the app loaded, then every `boot()`, in the order the app registered them
(php-facts' `laravel.providers`, [php-facts.md](php-facts.md)). `parent::boot()` is followed into
the app's provider base classes, and `$this->definition()` in an argument is the provider's own
method returning one expression. A provider that uses the class in any other way, or php-facts
without the provider list, leaves a gap on the class and no `cognate_booted()`. A body gets a copy
of the booted state each time it reads the singleton, as a PHP-FPM request gets its own; a body
that calls a method that changes it is a gap.

### Value objects that hold models

A class of the app's whose constructor only promotes its parameters, one of them a model or a
`Collection<K, Model>` (its docblock names the model), can't be a services struct: those hold PHP
values. Since v0.10 the handler rules translate it as a struct of `src/app_code.rs` (`RecordDef`,
`body_app.rs`): `new X(..)` fills it (a keyed collection keeps PHP's keys), `$x->prop` reads a
field, and a method whose body is one `return` is that expression with `$this` and the
arguments put in (plain arguments only: a variable, a literal, a variable's property, so none is
evaluated twice or out of order). A method with statements is a gap.

### The catalog

`services::analyze` returns, with the modules and the report units, a catalog of every PHP class:
its class (`php_ir::ClassRef`: kind, module, identifier), whether it is mutable (passed as
`&mut`) and whether it is a container singleton the service providers fill (built as they leave
it), its constructor, the container bindings
from `app/Providers/*ServiceProvider.php` (`singleton`, `bind`, `scoped`), its public
properties and constants, and for each method the Rust name, the receiver (`static`, `ref`,
`mut`), the parameter types (`php_ir::Ty`) and their PHP defaults (literals), the return type and
whether the body was translated. The handler translator uses it to construct a service and
call it.

The catalog's types and defaults are the tree's, not Rust text; a parameter's and a result's
type is also kept as the report shows it in a gap's evidence ("argument `$x` of type ..."), which
is report text only.

### Equivalence: Rust and PHP print the same bytes

Generated next to the services: `src/bin/cognate_services.rs`, a driver that reads cases
(`cognate.service-cases/1`) on stdin and prints one JSON line per case, and
`cognate/service-driver.php`, which runs the same cases on the PHP app (its Composer autoloader,
no boot, no `.env`; `config` and `now` come from the case). A case is a list of steps: `new`,
`static` or `call` on an object a previous step named with `let`; arguments may be
`{"$ref": name}`, `{"$new": class, "args": [..]}` or `{"$static": "Class::method", "args": [..]}`.
Objects print as their class and public properties, exceptions as their class and message.

```sh
php cognate/service-driver.php /path/to/php-app < cases.json > php.jsonl
cargo run --bin cognate_services < cases.json > rust.jsonl
cmp php.jsonl rust.jsonl
```

## The report: `cognate.generate/2`

Check `schema` before reading the target. In `cognate.generate/1`, both targets stored
the framework release in `target.laravel_rust`. In `cognate.generate/2`, read
`target.version` and match the stable `target.id` separately.

| Earlier `target.id` values in schema 1 | `target.id` in schema 2 | Example `target.version` in schema 2 |
| --- | --- | --- |
| `laravel-rust-0.1`, `laravel-rust-0.4` | `laravel-rust` | `0.5.0` |
| `laravel-go-0.2`, `laravel-go-0.4` | `laravel-go` | `go.laravel.com v0.5.0` |

When importing a schema 1 report, map the ID and preserve its original release string.
For example, a Go report with `go.laravel.com v0.2.0` keeps that value after conversion.

If a program reads the report: `construct` and the keys of `routes.stub_categories` are wording,
not identifiers, and can change without a new `schema`. For example, `no Laravel Rust 0.1.4
counterpart: X` is now `no counterpart in the target: X`. Match `id`, `kind`, `status` and
`class` instead.

```text
schema            "cognate.generate/2"
generator         { name, version }
target            { id: "laravel-rust", version: "0.5.0" }
inputs            { app, php_facts { schema, generated_at }, audit?, database { driver, schemas, tables, views } }
summary           { units, by_status { status: n }, by_kind { kind: { status: n } } }
routes            { total, registered, complete, body_only, stub_categories { category: n },
                    route_gaps[] { route, gap, class },
                    php? { routes, translated[] { route, why[] }, listed_too[], looked_at[],
                    may_answer_501[] { route, why[] } } }   the routes left to PHP
coverage          { methods_total, methods_translated, expressions_total, expressions_translated,
                    methods_forwarded?, expressions_forwarded? }
lang?             { locales[], groups, lines, json_lines, locale, fallback_locale, uses }
units[]           { kind, id, status, reasons[]?, gaps[]? { class, construct, location?, evidence, bridge? },
                    bridged[]? { strategy, construct, location?, how }, file?, source?, details }
needs_decision[]  { unit, question, options[], emitted, hint?, binds?, stale? }
derived[]         { unit, answer, middleware[], evidence[] { class, file, sha256, guards[], records[] } }
                                                         inputs proved from the app's middleware
review[]          { unit, kind, question, found[], why, proposed, owner_fix[] }   cognate/review.json
decided[]         { unit, decision, answer, middleware[]?, by, at }   inputs a human decided
gaps[]            { class, construct, count, first, bridge? }   every gap, counted
bridge            { by_strategy { strategy: n }, by_package { strategy: { construct: n } },
                    wired { strategy: n }, unwired { strategy: n } }
deferred[]        { kind, count, note }                  what isn't generated at all yet
warnings[]
known_differences[] { what, path, diff, why }   differences from PHP by design: `diff` is
                    `ignored` (an [[ignore]] in cognate/cognate-diff.toml), `normalised: <rules>` or
                    `compared` (the test doesn't hide it)
diff_coverage?    { recorded, replayed, only[]?, complete { routes, verified_by_tests,
                    verified_by_smoke_only, verified_error_path_only, fail, not_judged,
                    no_recorded_request }, not_complete { ... }, requests { replayed, smoke,
                    success, error_path, reject_only, both_5xx, fail, not_judged, unmatched },
                    unmatched_routes[]?, csrf_not_judged? } with --diff (above)
```

- `kind` is `model`, `migration`, `config`, `route`, `middleware`, `handler`, `input`, `job`,
  `command`, `policy`, `service`, `function` (`function:<Class>::<method>`, one of the app's own
  methods a handler calls, in `src/app_code.rs`), `exceptions` (`exceptions:bootstrap/app.php`, the
  `withExceptions` render callbacks), `error_pages` (one unit, `error_pages`: Laravel's HTML
  error pages, `details.views`, `details.converted`) or `lang` (one unit per language table,
  `lang:<locale>/<group>`, `lang:<namespace>::<locale>/<group>`, `lang:<locale>.json`, and
  `lang:settings`).
- A unit omits `reasons`, `gaps` and `bridged` when the corresponding lists are empty.
- A guard-prefix handler is `partial` with `details.cut` and `details.cut_reason`, and is counted
  in `routes.stub_categories` as `guard prefix`. So is one of the app's functions translated up to
  a guard prefix (v0.8; before, such a function was reported `generated` and counted in
  `coverage.methods_translated`).
- `lang` (when the app has language files or translates): the locales, the number of group
  tables, lines and JSON lines, the locale settings as generated, and how many translated bodies
  translate or read the locale.
- `routes.complete` counts routes registered with every middleware mapped and the body
  translated in full: the routes the differential test can judge. Run `cargo cognate diff` with
  the generated app as the candidate and `--only` on those routes. It is the number of route
  units whose status is `generated`, recounted when the report is finished, so a target that
  answers 501 for a route the analysis translated (its status `partial`) doesn't count it.
- The coverage counts translated code the generated app runs. `coverage.expressions_translated`
  counts the PHP expressions inside statements that were translated in full, in bodies the
  generated app runs; `methods_translated` counts whole bodies translated in full (handlers,
  middleware, the app's functions, jobs, commands, policy abilities, service methods and
  constructors). A unit the generated app answers 501 for as a whole (a stub body: a handler or
  function that isn't written, a route answered 501 before its handler, `details.body` `stub`)
  counts no translated method and no translated expression; so do a job's or a command's
  `handle()` that isn't written (it fails), a policy ability that isn't translated in full (it
  denies) and a service method a target writes as a stub. The four totals are the sums of the
  units' own counts, recounted when the report is finished, so each target's report counts its
  own code. Every unit that counts carries them in `details`: `methods`, `methods_translated`,
  `expressions`, `expressions_translated`. A handler, middleware or function unit counts 1 method
  (`methods_translated` 0 or 1); a job or command unit its `handle()`; a policy unit its
  abilities; a service unit its methods and its constructor. `methods_forwarded` counts the
  untranslated methods of classes (or the methods) only forwarded routes reach
  ([Classes only PHP runs](#classes-only-php-runs)): they run in PHP, and are neither translated
  nor a gap of the Rust app.
- `routes.stub_categories` counts the stubs each target writes (a handler, or a route answered 501
  before its handler runs), by category: the analysis's (`guard prefix`, `route order`, a
  package, a construct not translated yet) and the target's own (a kind of handler it doesn't
  render yet).
- The report has no timestamp of its own, so the same inputs give the same bytes.

- **Expressions are counted once.** A statement of a body is credited once even when two rules
  translate it (one that gave up halfway, then the one that succeeded): `credit_stmt` remembers
  the body's own statements by address (`T::originals`, `body::stmt_addresses`; a rule's copies
  aren't deduplicated, since a dropped copy's address is reused). An `each()` callback and an
  unrolled loop's copies (`foreach (['name', ..] as $attr)` over `getAttribute($attr)`) aren't
  counted again. Before v0.12 the first pilot reported 11 units above their totals (by up to
  60 expressions each); the test
  `no_unit_counts_more_expressions_than_it_has` checks every unit of every fixture.
  `COGNATE_DEBUG_COUNTS=1` on `cargo cognate generate` prints a statement credited above its size.

## Not generated yet

Feature tests (`#[laravel::test]`), event listeners, notifications and mail are
counted in `deferred` (from the audit) and planned as units of their own. A listener that a translated
`dispatch()` runs at once is translated with it ([events](#transactions-jobs-and-model-events)). Translating a feature test needs
what the differential test already replays (the request, the acting user, the database state),
plus Pest's and PHPUnit's assertion APIs mapped to Laravel Rust's test client; until then the
differential test covers behaviour, on the same requests.

## Limitations

- The translator covers the constructs listed above; everything else is a `not_yet` gap with
  file and line, never a guess.
- **A MySQL row whose BIGINT UNSIGNED is above 9223372036854775807** stops the code that reads it. PHP answers
  the request when it had changed nothing yet, `501` otherwise. `routes.php` in the report doesn't list these
  routes, because it can't know what the rows hold.
- **`$e->getMessage()` in a `render()` callback of `bootstrap/app.php`** isn't PHP's text for an error of the
  database, Redis or HTTP client. The Rust app gives its driver's text, which can hold details of the server, and
  the Go app gives `Server Error`. Answer such errors with a text of your own.
- A date text only `strtotime()` reads (a route that writes a date from the request's text): no
  rule-based proof of the format exists. The value is the client's request input; the app's `date` rule
  accepts anything `strtotime()` parses and `checkdate()` accepts (Laravel 13
  `ValidatesAttributes::validateDate`, `Validation/Concerns/ValidatesAttributes.php:593-610`), and
  Eloquent's `asDateTime` passes what isn't `Y-m-d` or the connection's date format to
  `Date::parse` (`Database/Eloquent/Concerns/HasAttributes.php:1562-1606`); nothing in the app
  narrows the format. Both targets use the same calendar formats for validation and
  writing. The route keeps a runtime gap for input outside those formats, including
  relative expressions. No recorded request sends the field.
- The shared cache store covers `return Cache::rememberForever()` / `sear()` / `remember()` (an
  integer or `null` time to live) as a statement of one of the app's functions, and
  `Cache::forget()` as a statement anywhere, on the `database` and `array` stores; the value
  assigned to a variable (`$x = Cache::remember(..)`), `Cache::get()`/`put()`/`has()`/
  `flexible()`/`tags()`/`lock()`, a `DateInterval` or date time to live, `Cache::store('name')`
  and the `redis` and `file` stores are not translated yet. The codec follows Laravel 13's
  `DatabaseStore` (the same lines in 13.15.0, 13.30.1 and 13.45.0). `APP_NAME` (the prefix's slug)
  must be printable ASCII: other text answers 501 (`Str::ascii()`'s transliteration isn't
  followed). The proof's stancl/tenancy check is coarse: any app with stancl/tenancy installed
  gets `not_yet` for every shared-store call, even one no tenant can reach.
- Islands need the services rules: an app with no service class under `app/` gets none (the
  services catalog isn't built), so a number only an island computes stays a gap there.
- `array_rand()` over an array with `unset()` holes and a seeded engine picks another key than
  PHP (uniform either way).
- The app's own methods are translated when every construct in them is (above). Not yet: queued,
  closure and wildcard listeners, observer methods that run before a write (but `saving`/`creating`
  before a find-or-create's insert, v0.12),
  model accessors, collection methods beyond those listed above (`groupBy`, `sum`, `sortBy`, a
  `filter()` callback with statements), a constrained eager load, `$model->getChanges()` and
  `getAttributes()` anywhere but in a `created` observer right after a create (`create()`, the
  find-or-create family, `firstOrNew()` + `save()`), an app object that holds
  models (a value class whose property is a collection), objects whose methods change them (only the
  app's value objects are kept as values), `$request->integer()` and `boolean()` with a default
  other than `false` (the input helper can't tell a missing key from an empty one yet), a
  `$tenant->run()` callback that takes the tenant. `adapter_call` is wired for a package method called on a model in a handler
  on routes without a session ([above](#the-bridge-adapter_call)); other package calls are
  classified, not wired.
- A middleware that answers with a response of its own (`return response(...)`), reads the
  request after `$next`, reads the locale, or changes the response other than by setting and
  removing headers isn't translated yet; nor is a middleware parameter that isn't text. Of the auth guards, only another
  session guard's `check()`, `guest()` and `id()` are translated (through the bridge,
  [above](#a-second-session-guard-authguardname)).
- `$request->hasSession()` is translated only in a global middleware, where it is `false` in PHP
  (the session starts later, in the `web` group).
- Error responses ([HTML error pages](#html-error-pages)): a status with no `errors::` view
  (`405`, `422`, `501`, ... when the app has no `4xx`/`5xx` view) gets Symfony's
  `HtmlErrorRenderer` page only with a symfony/error-handler whose page the generator has (7.2 to
  8.1) and `APP_DEBUG` off, else Laravel Rust's page; so does an error view PHP fails to render,
  which gets Symfony's in PHP. The JSON of a validation error and of an unauthenticated request is
  Laravel Rust's own (serde's, with `/` and characters past ASCII as they are, where PHP's
  `response()->json()` escapes them). A path whose routes sit on several Laravel Rust patterns
  gets a `405` whose `Allow` has the methods of the pattern Laravel Rust's router picked, where
  PHP's has every matching route's ([The router's own answers](#the-routers-own-answers)). With `APP_DEBUG` on, a non-HTTP
  error shows each framework's own debug page. Without language files, a `403` message that names
  one of Laravel's own lines (`auth.failed`) prints its key.
- Routes that share a Laravel Rust pattern but have different middleware: the dispatcher runs
  the first route's middleware (a gap on the others).
- A dispatcher passes a candidate its route parameters and the locale only: a handler that reads
  the request (its body, a validated input) answers 501 there. A route PHP orders differently
  from matchit is a candidate only on the paths it shares with the other route, and a method only
  it takes there stays registered on it.
- Without the bridge, sessions aren't shared with PHP. In the differential test the replay shim logs the act-as
  user in (above), so a route behind `auth` gives its real answer; in production, a user logged
  in to PHP is a guest to the Rust app's own `auth` routes until they use `PhpUser`.
- The generated clock follows `X-Cognate-Replay-Now`; laravel-rust's own clock doesn't
  ([The clock](#the-clock)).
- Commands print PHP's form for an output that isn't a terminal on a terminal too (no colours, a
  progress bar redrawn on a new line); prompts (`ask()`, `confirm()`, `choice()`), `alert()`,
  `$this->components`, a verbosity argument and a computed table style are gaps. A job's
  `$failOnTimeout`, `$deleteWhenMissingModels`, `retryUntil()` and its own middleware classes are
  gaps (not mapped yet); a `backoff()` that reads the job and Laravel's job middleware have no
  laravel-rust 0.1.5 counterpart (a).
- Expression and partial indexes, accessors and filtered relations are listed, not generated.
  An `encrypted` cast is encrypted when a translated write sets it and decrypted when a
  translated body reads it. Every rule reads a column's cast as model:show reports it (a cast
  the model takes from a trait or a parent class included; for a column model:show didn't list,
  the one the provable cast set gives it). The model's own `casts()` or `$casts` only guards it:
  a source that declares another cast, or one where model:show reported none, is a gap naming
  both. A view that reads an encrypted or a `$hidden` column of a model is a gap: its data has
  neither.
- Tenant schemas (stancl/tenancy) aren't created by the base migration; tenant models are typed
  from the schema given after the default one.
- Served disks: PHP asks libmagic for a file's type; the generated handler knows the signatures of
  common formats (PNG, JPEG, GIF, WebP, PDF, gzip, XML, SVG, HTML, PHP, JSON) and otherwise uses
  League's extension map, so a file whose content libmagic names differently can get another
  `Content-Type`. `Str::ascii()` is followed for Latin letters only (other non-ASCII characters
  are dropped from the fallback file name). The handler reads the file into memory where PHP
  streams it, and assumes Laravel's default global middleware (`TrimStrings`,
  `ConvertEmptyStringsToNull`); `post_max_size` isn't applied to uploads. Files a web server
  serves before PHP (the `public/storage` link of `storage:link`) aren't routes: serve `public/`
  in front of the Rust app the way it was served in front of PHP.
- **A `GET` or `HEAD` with a body.** A request that goes to PHP gets `400`, whatever the size of its body
  ([the check before PHP](bridge.md#the-check-before-php)). On a route the generated app answers itself, a body
  of up to 1 MiB is accepted. Over that, a route that looks at its input before its code runs answers `400`, on
  Rust and on Go. PHP by itself answers all of these requests.
- **Request body timeouts.** Laravel Rust 0.5.0 returns `408 Request Timeout` when the
  server's body reader exceeds `SERVER_BODY_TIMEOUT` (seconds, default `60`, disabled
  with `0`). A short pause followed by a complete body can still succeed. A broken stream
  can produce `400`. A transport failure alone does not establish a timeout.
- **Request body limits.** A confirmed size violation returns `413`. The default
  `LimitBody` is 2 MiB for JSON, URL-encoded forms and raw bodies. The multipart upload
  limit defaults to 16 MiB, with the body limit also applying to the combined text
  fields. PHP's `ValidatePostSize` compares `Content-Length` with the deployment's
  `post_max_size` before routing. A request can therefore reach different limits or
  get a different answer on a missing route. Forwarded requests also have their own
  [bridge limits](bridge.md#http_forward-routes-a-package-owns).
- **Unsupported input.** Without PHP, a route that needs input the generator cannot interpret
  consistently with PHP, such as malformed JSON, reports the reason and returns `501`. With PHP
  connected, [PHP gets the request](#routes-left-to-php), and malformed JSON answers `400`.
  A failed CSRF token check is handled separately as `419`.

## Tests

The [Rust application tests](../crates/cognate-gen/tests/app-tests) and
[Go application tests](../crates/cognate-go-gen/tests/app-tests) send HTTP requests
to the generated `routes-app`, and `bridge_form.rs` and the
[Go bridge tests](../crates/cognate-go-gen/tests/bridge-tests) to `bridge-app`. They check unmatched API paths and `in` and `not_in`
rules against the [API responses](../crates/cognate-gen/tests/fixtures/api-not-found.json)
and [validation responses](../crates/cognate-gen/tests/fixtures/in-rule.json) from
Laravel 12 and 13. A request for a missing row with an input the rules refuse gets the row's `404`,
as in [Laravel](../crates/cognate-gen/tests/fixtures/validate-order.json): a route's models are
bound before its action validates. They also check what happens when the request body stalls.

The driver tests read and write the [same set of values](../crates/cognate-gen/tests/fixtures/driver-values.json)
through models on both targets. SQLite runs by default. CI also runs each suite with its own PostgreSQL server.
For a local PostgreSQL run, set `COGNATE_TEST_PG_URL` to a dedicated test database such as
`postgresql://localhost/cognate_test`. Use one host and a database name made of letters, digits,
underscores or hyphens. For a Unix socket, use a URL such as
`postgresql:///cognate_test?host=/tmp&user=postgres&port=5432`. Put an optional `sslmode` last.
Without a URL the PostgreSQL tests fail. `COGNATE_SKIP_PG_TESTS=1` leaves them out on a machine
that has no PostgreSQL; CI never sets it.
The suites ignore inherited reader and writer settings.

The test needs permission to create, write and drop its own `driver_values` table. The Go suite
does the same with `lost_connections`, whose server connections it closes: the role must be
allowed to end its own sessions. If a name is already taken, the test stops before writing. An interrupted run can leave a table behind.
Review it before retrying or use a fresh test database. Reserve the database for one suite until
it finishes. The tests use the table name throughout the run, so another session must never
rename, drop or replace the table during the test.
The expected results live in `driver-values.rust.json` and `driver-values.go.json`.
Use `COGNATE_BLESS=1` only when deliberately updating those results.

`cargo test -p cognate-gen` runs the unit tests and the golden tests. The generator runs on the
fixtures, with committed php-facts and schemas, and its output must match
`crates/cognate-gen/tests/golden/<fixture>/` byte for byte, twice in a row:

- `diff-app`: the differential-test fixture (`php/tests/fixtures/diff-app`). Its generated app
  runs as a `cargo cognate diff` candidate against the fixture's recording. A synthetic
  `cognate.diff/1` (`tests/fixtures/diff-app/diff.json`) gives the report its `diff_coverage`
  with every class: a route verified by tests, one by smoke requests only, a FAIL, a refusal of a
  recorded success, an unstable request, a request on no route and a route whose only request is
  a setup gap. Since v0.9 its six redirect routes (plain, `307`, permanent with a parameter, an
  absolute destination, a destination without `/`, one in the `api` group) get the
  `route_redirects` handlers; `tests/redirect.rs` checks the rules on 35 cases against
  Laravel 13.45's answers (`tests/fixtures/redirect-cases.json`, `redirect-cases.php`).
- `translate-app`: a few routes (one a redirect whose status is a constant, which PHP answers), a
  controller, a job, a command and a policy that exercise the
  body translator, and language files (`en`, `tr`, JSON, a package override), a translating view
  and translating handlers for localization; every body must be translated in full, except one
  command that holds dynamic PHP on purpose (`require $path`, `call_user_func()` after the
  translator's first gap; the report must name both with `file:line`). Two Livewire routes in
  its php-facts are forwarded, so its golden crate carries `src/bridge.rs` and depends on this
  repository's `cognate` crate by path. Two served disks (`local`, private, and `exports`,
  public) give it `src/http/handlers/storage.rs`. A service only a Livewire component uses runs
  in PHP (its untranslated method is counted as forwarded) next to one a controller names, and
  a redirect to a named route with a parameter that needs encoding.
- `tenant-app`: an API-key middleware that starts a stancl/tenancy tenant on PostgreSQL
  (`tenant_context`), and a handler whose query runs in the tenant's schema; a second middleware
  that reads a token from the bearer header or the input, asks one of the app's services for its
  claims and starts the tenant they name; a `withExceptions` render callback (destructured
  `match (true)`, an arrow function, an app exception class's getters, a spread); and a handler
  translated as a guard prefix (a 404 guard, then its first write). Since v0.10 its
  `config/tenancy.php` registers stancl's `QueueTenancyBootstrapper`, and a job is dispatched
  from a route in the tenant and from a central one: the job carries `tenant_id` and runs in
  `run_in` or centrally. Since v0.11 a handler starts the tenant its path names and redirects
  away to a URL built from `getTenantKey()`, behind a middleware that reads the tenant after
  `$next` (`keep_tenant`/`resume_tenant`) and names its rows in a header (`flatMap`, `map` with
  a `string` item, `unique`, `implode`). Its golden crate compiles with `cognate`'s `postgres`
  feature.
- `services-app`: service classes (an interface, value objects, a backed enum, MT19937 and HMAC
  number streams, a signed ticket, a weighted ladder, a small board, text cleaning, and since
  v0.11 a subclass whose methods call `parent::m()` while the parent's method calls back into
  the subclass with `$this->`). `tests/services.rs`
  compiles the translation with `rustc`, runs `cases.json` through it and compares the output
  byte for byte with `expected.jsonl`, which is PHP's output for the same cases; when `php` is
  installed it runs the PHP side too (`COGNATE_BLESS=1` rewrites `expected.jsonl` from PHP).
- `errors-app`: Laravel's HTML error pages, the synthetic app of the measurement above (its
  php-facts from Laravel 13.45, without `vendor/`, so Laravel's views come from the bundled
  copy): `abort()` with and without a message, a missing model, a CSRF mismatch, the app's own
  `errors/404` and `errors/4xx`, `tr` lines and a middleware that sets the locale, and the
  skeleton's `shouldRenderJsonWhen` callback.
- `bridge-app` (v0.7): a handler that calls a package's method on a model (`adapter_call`: its
  crate carries `cognate/bridge-adapters.json` and `crate::bridge::call`), a middleware with a
  required and an optional text parameter on two routes with different text, a middleware that
  sets and removes response headers after `$next`, and a handler that asks a second session
  guard through the bridge (`Auth::guard('staff')`). Since v0.8 a handler that writes the PHP
  app's session went to the review list with its options and no proposal; since v0.11 its
  `forget` of a literal key behind the second guard is translated (`session_write`).
- `flow-app` (v0.6): a controller whose helper on an abstract parent reads a request attribute
  its middleware set, a `validate()` after it, a service that uses Eloquent (a query, `throw` of
  the app's exception factories, `firstOrCreate`, `update`, `increment`, `create` with an
  `encrypted` cast, a random seed and its hash), relation reads with `?->`, a global middleware
  (`$middleware->append`) that reads the query string, `hasSession()` and the browser's
  preferred language, and a decisions file (`decisions.json`) that leaves the input's
  authorization to the client middleware. The workflow also runs its crate's own unit tests:
  the clock (two concurrent requests with their own frozen time, a spawned task on the system
  clock), the replay shim's checks (a request that fails one is never frozen, `X-Cognate-Replay-Now` is
  ignored outside a replay copy; `X-Cognate-Replay-Config` with a secret or malformed key or an absolute
  path refuses the request, a path token takes the app's own path, and two concurrent requests
  keep their own config), `crate::php::php_config()` with
  and without a request's config, and `src/php.rs`. Two more tests run it without its decisions
  file: the client middleware is proved to authenticate, so the input is `derived`; and with the
  middleware changed so that it no longer records the client, the input refuses, the review list
  says what was found and proposes the answer, and that proposal, given to `--decisions`, decides
  it.
- `tx-app` (v0.7, SQLite): `DB::transaction()` returned, assigned and run for its effect (a
  closure and an arrow function), jobs dispatched inside and outside it (the connection's rule,
  `ShouldQueueAfterCommit`, `->afterCommit()`, `->onQueue()`), an event (a gap), an observer
  registered in a provider and called after a relation's `create()`, attributes set and saved,
  `refresh()`, `wasRecentlyCreated` after `firstOrCreate()`, and a model a function writes
  (`&mut`). The workflow runs its crate's own tests: PHP's dispatch rules on laravel-rust
  ([above](#transactions-jobs-and-model-events)).
- `run-app` (v0.8, PostgreSQL): a stancl/tenancy tenant's `run()` callback in a handler (its
  query in the tenant's schema, its value back in the handler), an observer a provider registers in
  a `foreach` over model classes whose method takes Eloquent's `Model` (`getKey()`, `::class`),
  and two container resolutions of a class computed at run time: one proved from every
  implementation of an interface, one from `config()` that goes to the review list.
- `coll-app` (v0.9): collections of models (`filter`, `map`, `keyBy`, `take`, `values`, `get`,
  `first`, `isEmpty`, `count`), a to-many relation read as a property, a grouped `where` with
  `orWhereNull`, a nested eager load, a date text written to a timestamp column, a `for` loop that
  creates models, nested array writes, a ternary that narrows a model that may be null, and an
  observer whose service reads a second session guard's user through the bridge
  (`src/request_context.rs`) and attributes by name in an unrolled loop. Since v0.11: the nested
  eager load is laravel-rust's (the relation reads read what it loaded); a `map()` callback with
  statements whose item looks a value object up through `app()` and gives `null` for some,
  `flatMap`, `unique` and `map` over values, `implode()` and `mb_strtolower()`; `get($columns)`
  whose `map()` reads only those columns through a model method, behind a relation read used as
  a condition; `firstOrNew()` + `save()` (an `array` cast, an attribute set in a branch) and
  `firstOrCreate()` through a relation, both observed by `getAttributes()`, then a redirect
  away; and a view name computed by a value object over the app's own view namespace
  (`loadViewsFrom()` in the provider, `__DIR__`, a property's default, `is_dir()`). Its crate's
  unit tests (with `flow-app`'s) run `src/php.rs`'s: nested array writes, collection keys, date
  texts, `collapse`, `unique`, `implode` and PHP's `json_encode()`.
- `events-app` (v0.8): a `try`/`catch` around a service that throws PHP's and the app's
  exceptions, an exception a helper builds from computed values, an app event whose listener
  php-facts recorded twice (event discovery and `Event::listen()`), and a loop over a value
  object's array.
- `fleet-app` (v0.10, SQLite): an abstract class whose template method calls its subclasses'
  hook, interface-typed returns out of a container singleton the service provider fills, a class
  picked by a config key and built by the container, a class the code names through an
  interface method (a dispatch), a null check that narrows, an app exception whose constructor
  passes literals to its parent's, a value object that holds a keyed collection of models, a
  decrement of a model that may be missing and of a nullable column with an `updated` observer
  that reads `getChanges()`, `$request->integer()` and `mb_substr()`, a flag set again in a
  branch, and jobs: a nullable field checked in an `if`, `??` on a nullable JSON column,
  `fresh()->loadMissing()` as an argument and `->get()->filter()->each()` that dispatches.
  Without stancl's bootstrapper its jobs keep their shape.
- `worker-app` (v0.9, SQLite): console commands with services injected into the constructor (a
  plain one, over `php_rt`) and into `handle()` (one that uses Eloquent, in `src/app_code.rs`),
  their arguments and options, lines in each style, a table, a progress bar and `newLine()`; a
  command that archives files with the `File` facade (`isDirectory`, `directories`, `allFiles`,
  `glob`, `copy`, `ensureDirectoryExists`, `continue` in the loop) and runs the first one with
  `callSilently()`; and a queued job that signs a JSON document with `hash_hmac()`, posts it with
  `Http::withHeaders(array_filter([..]))->withBody(..)->post(..)`, reads `successful()` and
  `status()`, then creates a row through a relation whose values are ternaries on the answer
  (the time it was taken, or the next try: `now()->addSeconds(..)` of `backoff()` indexed by
  `attempts()`, with a `??` default), and has `$tries`. The workflow runs
  its crate's own tests: the console's PHP output rules, `hash_hmac`, and the HTTP client in a
  replay (a recorded answer, a failed connection, a stray request refused) and outside one
  (laravel-rust's client, faked).
- `sync-app` (v0.10, SQLite): a greenhouse that brings its beds, seedlings and weather stations
  in line with a plan: `updateOrCreate()` on a model, a query and a relation, `firstOrCreate()`
  (bound with `wasRecentlyCreated`, and run for its effect through a relation), `firstOrNew()`
  with attributes set in two blocks, `exists` and `save()`, two observers on one model (`created`,
  `updated`, `saved`; the second only `saved`) and one on another, an `array` cast compared by the
  change check, `Model::count()`, a model method called with `?->`, a claim that takes the first
  idle row `lock('FOR UPDATE SKIP LOCKED')` inside a transaction, `sharedLock()` in a handler; a
  command that talks to a weather service with `asForm()`, `get($url, $query)`, `retry()` (a
  number, a list of waits, `throw: false`, a `when` closure), `timeout()` and `Http::pool()`;
  and a queued job with `$tries`, `$maxExceptions`, `$timeout`, a `backoff()` computed from a
  constant, an empty `middleware()` and `failed(Throwable $e)`. Its crate's unit tests run the
  HTTP client's new rules (`http_build_query`, `bodySummary`, the retry loop, the pool) and
  `src/php.rs`'s `json_identical`. A differential test runs the same commands and job on PHP
  (the diff fixture's Laravel 13.45 app with these classes) and on the crate generated from that
  copy, and compares stdout, the tables, the requests a recording server received and the queue's
  end state; a second crate, generated with the schema as PostgreSQL reports it, takes part in a
  row-lock test while another session holds a row.
- `catalog-app` (v0.11, SQLite): a lending library's console commands. One brings the catalog's
  formats in line with the ones three modules (`Modules\*\Providers`, extending an abstract
  provider of the app) put on a container singleton at boot, taken object by object from its
  `@return array<string, Interface>` (`Ty::Php`), with `firstOrNew()` and an attribute set only
  for a new row, then `cursor()->each()` into a model's static method whose
  `pluck()->each(closure)` uses `static::query()->firstOrCreate()`. One sets up a reading room: a
  `hashed` password through `updateOrCreate()`, `callSilently()` of the first, a `foreach` over a
  class constant's rows with `[$a, $b, $c]` destructuring, `+` on a JSON column, and a query's
  `whereNotIn()->update()` / `whereIn()->update()`. One fills a register: a query's `delete()`,
  `random()` on a collection, `random_int()` and a model method whose
  `Cache::rememberForever()` closure groups related models (`groupBy`, `?? collect()`),
  sorts them (`sortBy`) and maps them to another model method, its relations ordered by their
  definition (`->orderBy('position')`). That closure reads the database, so its recomputation
  is a human's answer: the fixture's `decisions.json` answers `recompute`, and a test generates
  it without the file (a `not_yet` gap, a review entry `cache:<file>:<line>` that proposes
  `recompute`) and then with the review's proposal as the decisions file (decided). A
  differential test runs the three commands on PHP (the diff fixture's Laravel 13.45 app with
  these classes and modules) and on the crate generated from that copy with the same decisions:
  the same stdout, and the same tables after each run; compared by shape, and said so: the
  hashed password (each side's hash verifies the password, `$2y$` with the configured rounds)
  and what `random()` and `random_int()` picked (every pick in range). A unit test checks which
  closures read the code and its constants alone.
- `marina-app` (v0.12): commands whose writes run a logbook observer that records `getChanges()`
  after every update (`update([..])`, `save()`, `updateOrCreate()` on a query and through a
  relation, a found `firstOrNew()` model's `save()`) and `getAttributes()` after every create,
  and a `creating` observer (`#[ObservedBy]`) that runs before a find-or-create's insert.
- `cache-app` (v0.12): a ferry line whose timetable (`rememberForever()`, `groupBy()`, `sortBy()`,
  an `array` cast with `?? []`, a model method's array with a string-backed enum's `->value`), fare
  count (`remember()` with 600 s) and `forget()` (in a `void` model method called as a statement)
  use the PHP app's `database` store, and a cached date that stays a gap;
  `catalog-app` gets a `file` default store, so rule (A) and its `recompute` decision stay covered.
  `tests/php_serialize.rs`: the codec against PHP's `serialize()`.
- `garden-app` (v0.12): two commands. `garden:plan` lays beds out back from today (Carbon's
  `subMonths`/`addMonths`/`subDays`/`addDays`/`copy`/`lt`/`toDateString`/`diffInMonths`/
  `diffInDays`, a `for` with `continue`, a `while` with `break`, a `continue` in a loop over
  models, floats from islands printed in a string); `garden:sow` seeds the MT engine and sows
  beds from a property's literal list (`switch` with `continue 2`, `++$i` in a condition,
  `break`/`continue` in an island's loop, `array_rand()`, `mt_rand()`, `new Model([..])` and
  `save()`). Its e2e (the diff fixture's Laravel 13.45 app with the fixture's classes, PHP 8.4.28)
  runs six steps in UTC, Europe/Istanbul and America/New_York:
  the same stdout on all 18 and the same tables. `src/clock.rs`'s
  `carbon_arithmetic_matches_php` holds 48 PHP-printed cases.
- `coll-app` (v0.12 views): a shelf's card, front and back, through a private method whose view
  parameter only takes the literals its two callers pass (`face($code, 'cards.front')`), with
  `@php` inline and block, `Js::from()` and `@js`, a model method the view calls twice with two
  literal arguments, and a third view calling a method that writes through `$this->mark()` (a
  gap). The test `the_v0_12_view_rules` checks the generated code, the converted views and the
  units' status. `php.rs`'s `js_from_and_json_encode_flags_print_what_php_prints` compares
  `js_from` and `php_json_encode_flags` with PHP 8.4's own output (Laravel 13 `Js`) for eleven
  values (text with every escaped character, U+2028 and DEL, lists with floats, objects, empty
  arrays, scalars) under five flag sets; it runs in the coll-app crate's unit tests.
- The views e2e (run by hand, not in CI): the diff fixture's Laravel 13.45 app with coll-app's
  classes, routes and views copied in, against the crate generated from that copy, on the same
  SQLite rows: the card pages for a shelf with labels, one without, one whose label isn't text
  (the method's `TypeError` raised through the view: both 500, the same error page) and one that
  doesn't exist (both 404) answer byte for byte the same; the page whose view calls a writing
  method answers 501 (not translated) where PHP answers 200.
- `campus-app` (v0.11, PostgreSQL): a command that opens a stancl/tenancy campus: the tenant
  model's `firstOrCreate()` through the bridge (a static `adapter_call` that returns the row's
  key; its manifest is checked by `cargo cognate bridge adapters`), `$campus->run(fn)` with a
  query's `update()` inside, and a static model method that walks a column's values with
  `pluck()->each()`.
- `desk-app` (v0.11): a help desk whose handlers write the PHP app's session through the bridge
  (`session_write`): `put`, `forget` and `regenerate()` on keys the code proves (a literal, a
  class constant, `sha1(self::class)` folded to its text), listed in the generated
  `cognate-bridge.php`'s `session.keys` with `file:line`; a key computed at run time (a review
  entry with no proposal, and a gap); and `tenancy()->end()` outside a tenant
  (`crate::bridge::end_tenant`). The bridge's own side (the signed endpoint, the allowlist, the
  refused key, a bad signature, a stale timestamp, the regenerated cookie) is tested in the
  medialibrary example's PHPUnit suite (`BridgeSessionWriteTest`) and the `cognate` crate's unit
  tests.

`COGNATE_BLESS=1` rewrites the golden files. The `generate` workflow runs `cargo check` on the
golden crates against laravel-rust 0.5.0, with warnings denied.
