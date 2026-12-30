# php-facts: the auditor's PHP side

`cargo cognate audit` reads Rust-side facts from the app's source tree. The facts that only
PHP can produce come from `vendor/bin/cognate-facts`, a command in the Composer package
`brf-tech/cognate-laravel`:

- **types** from PHPStan + Larastan: every function, method and property, its resolved type,
  whether the type is native or from PHPDoc, and whether it is `mixed` (written or implied);
  Eloquent attribute and relation reads with Larastan's types;
- **routes** from `php artisan route:list --json`, with what `route:list` doesn't print: each
  route's `where()` constraints, the order the router tries it in, its scheme restriction
  (`scheme`: `http` or `https` from the route's action, or null), whether it takes the session's lock
  (`session_lock`, there only when true: `->block()`, or `session.block` in the configuration), its `defaults()` in the order
  the route set them (`defaults`: `[key, value]` pairs, a value that isn't a scalar or null
  written as `{"type": ..}`; the router passes them to the action after the path's parameters)
  and its middleware with every group and alias resolved as the router runs it
  (`middleware_expanded`, from `Router::gatherRouteMiddleware`: a throttle inside a group, such
  as the one `throttleApi()` puts in the `api` group, shows only there), all read from the
  booted app's router by `php/src/Audit/Facts/route-wheres.php`. The router knows the groups
  once the HTTP kernel is built, so the script builds it, before the providers boot as a web
  request does (its constructor only: no request, no middleware); a route whose list still names an unresolved group or alias gets no
  `middleware_expanded`, and when the kernel can't be built no route gets it and the facts carry
  a warning. Each route also carries its handler's route model bindings (`bindings`: per
  parameter the router binds implicitly, the model class, the column the binding queries and
  where that comes from, the route's `{post:slug}` or the model's `getRouteKeyName()` with its
  file and line; the model's own `resolveRouteBinding()` or sibling overrides; whether the
  binding is scoped to its parent; whether it includes soft-deleted models) and the parameters a
  `Route::bind()` or `Route::model()` binder resolves (`explicit_bindings`). The router's `uri()`
  drops a bound field (`{post:slug}` is `{post}`) while newer `route:list` prints it, so a route
  is matched to the router's by the URI `route:list` prints, then by the bare one. Facts from
  before these fields load as before (the connector's table compiler then
  treats a route that names a group or an alias as possibly throttled,
  [connector.md](connector.md); the generator answers 501 on a request that leaves an optional
  route parameter out, [generate.md](generate.md)); the app's own service providers the
  booted app loaded, in the order it registered them (`php/src/Audit/Facts/providers.php`), and
  the listeners the booted app's event dispatcher holds for each of the app's own event classes,
  in the order it calls them (`php/src/Audit/Facts/events.php`), and whether the booted app lifts
  mass assignment's guards or makes a dropped key throw (`php/src/Audit/Facts/mass-assignment.php`),
  the Blade directives the app and its packages registered (`php/src/Audit/Facts/blade-directives.php`),
  the macros they registered where one takes a method's place (`php/src/Audit/Facts/macros.php`),
  and the middleware a route runs without `route:list` naming it: the HTTP kernel's global list,
  every group's members and what each alias stands for (`http_middleware`,
  `php/src/Audit/Facts/http-middleware.php`), whoever set them: `bootstrap/app.php`,
  `app/Http/Kernel.php`, a service provider or a package. The app is booted as for a web request,
  the HTTP kernel first and then the providers, with `APP_ENV=production`, so what a package adds
  for local development only isn't there. With them comes how the app configures Laravel's own
  middleware (`settings`, `php/src/Audit/Facts/MiddlewareSettings.php`). No request is handled: a middleware that a provider
  or another middleware adds only for some requests (`if (request()->is('admin*'))`) isn't
  there either, and neither the facts nor the generator can see it. Routes and middleware that
  depend on `config()` or `env()` are collected as this configuration has them, as `route:cache`
  does: run php-facts with production's;
- **models** from `php artisan model:show --json`, one call per model;
- **lazy loading** (optional) recorded while the app's test suite runs.

It writes one JSON file, schema `cognate.php-facts/1`, which the auditor takes with
`cargo cognate audit <dir> --php-facts php-facts.json`.

## Quick start

Install the package in the app as a development dependency. Name the version, because Composer doesn't
pick a beta by itself:

```sh
composer require --dev brf-tech/cognate-laravel:0.1.0-beta.3
php vendor/bin/cognate-facts . --out php-facts.json
```

Or run the command from a checkout of this repository. Then nothing is installed into the app:

```sh
php /path/to/cognate/php/bin/cognate-facts /path/to/app --out php-facts.json
php /path/to/cognate/php/bin/cognate-facts /path/to/app --out php-facts.json --run-tests   # also record lazy loading
```

The app directory is **only read**. The command copies the app to a work directory and does
everything there (see [What it runs](#what-it-runs)). PHP 8.3 or newer and Composer are needed;
the app must be on Laravel 11.44.2+, 12.4.1+ or 13 (the versions Larastan 3 supports) for the
type facts. The artisan stages work on any Laravel version that has `route:list --json` and
`model:show --json` (Laravel 9.21+).

Run it with the same PHP version the app's `composer.lock` was installed for. The command uses
the PHP binary that runs it for every child process; `--php` picks another.

## What it runs

| Stage | What | On failure |
|---|---|---|
| `setup` | copy the app, write a throwaway `.env`, `composer install --no-scripts`, `composer require --dev` brf-tech/cognate-laravel and Larastan into the copy, `php artisan package:discover` | nothing else can run if the copy or the install fails; if only Larastan can't be added (status `partial`) the artisan stages still run |
| `phpstan` | PHPStan with Larastan and the Cognate collectors over the app's own autoloaded code | `types` stays empty |
| `migrate` | `php artisan migrate --force` on the copy's empty SQLite database, so `model:show` sees columns; then the tenant migrations, one file at a time, on a second one (see [Tenant migrations](#tenant-migrations)) | warning; `model:show` sees the tables that did get created. A failed tenant migration is a warning naming the file, and the files after it still run |
| `route:list` | `php artisan route:list --json`, then `route-wheres.php`, `providers.php`, `events.php`, `mass-assignment.php`, `blade-directives.php`, `macros.php` and `http-middleware.php` in the booted app | `laravel.routes` stays empty; a failure of one of the scripts is a warning (`laravel.providers`, `laravel.events`, `laravel.mass_assignment`, `laravel.blade_directives` or `laravel.macros` is left out), but one of `http-middleware.php` an error: `laravel.http_middleware` is left out, the stage is `partial`, and the generators answer 501 on every route |
| `model:show` | `php artisan model:show <class> --json` for every non-abstract model, in parallel (`--jobs`); a second time against the tenant database when tenant migrations ran | a database error is retried once on the copy's SQLite connection (see below); otherwise the model is left out of `laravel.models` and the failure names it in `errors[].subject` |
| `sources` | `source-files.php` in the booted app, twice: as a console command and as a web request start it; then the hashes of the files it lists, taken from the app itself | an error: `sources` is left out, and the generators warn that they can't tell whether the app has changed |
| `lazy_loading` | only with `--run-tests` or `--lazy-loading-log` | `lazy_loading.recorded` stays `false` |

Every stage runs even when an earlier one failed, and every failure is written to `errors[]`.
The file is written in all cases (atomically: a temporary file, then a rename). When the facts
are unusable, it is marked incomplete and cognate-facts exits 4 (see [Incomplete facts](#incomplete-facts)).

The model list comes from PHPStan (every class that extends `Illuminate\Database\Eloquent\Model`
in the analysed code). When the `phpstan` stage didn't run, a token scan of `app/Models`,
`Modules/*/app/Models`, `Modules/*/Models` and `Modules/*/Entities` stands in;
`stages.model:show.model_source` says which (`phpstan` or `scan`). The scan takes every class
there that extends something, so it can pick up a non-model (a custom relation class, say);
`model:show` then fails for it with "not instantiable" or similar.

A model on a connection of its own (a second PostgreSQL database, a tenant connection) can't
reach its database from the work copy. When `model:show` fails with a database error, it runs
once more with `--database=sqlite`, the work copy's connection. The relations come from the
model class and are complete; the columns are there only if that table was migrated into the
copy's database. Such entries carry `"database_override": "sqlite"` and a warning names the
model. Not done with `--in-place`.

### Tenant migrations

Tenancy packages (stancl/tenancy and the like) keep the tenant tables' migrations in a directory
of their own and run them into each tenant's database; `php artisan migrate` never runs them. A
model on such a table would get no columns, and so no confirmed casts. cognate-facts therefore
migrates them too, into a second empty SQLite database in the work directory
(`cognate-facts-tenant.sqlite`):

- **Where.** The tenancy config's `migration_parameters.--path` (relative to the app root unless
  `--realpath` is set), when one of its paths exists. Otherwise the conventional directories:
  `database/tenant`, `database/migrations/tenant`, `Modules/*/database/migrations/tenant` and
  `Modules/*/Database/Migrations/Tenant`. `stages.migrate.tenant.from` says which
  (`tenancy_config` or `directories`); an app with neither has no tenant pass.
- **How.** One file at a time, in the order Laravel's migrator runs them (by migration name,
  across directories): `php artisan migrate --path=<file> --realpath --force`, with the default
  connection on the tenant database. A file that fails there (PostgreSQL-only SQL, say) is a
  warning: its message names the file, the command's own output is in the entry's `detail`, and
  the files after it still run.
- **Which result.** When at least one tenant migration ran, `model:show` shows every model a
  second time against the tenant database (the same `--database=sqlite` retry applies). Each
  model keeps one of the two results, written to `laravel.models[].schema` (`central` or
  `tenant`) and `schema_by`:
  1. the model's known side, when that pass showed it: `connection` (its connection is the
     tenancy config's central connection, through an explicit `$connection` or a trait like
     stancl's `CentralConnection`, or the `tenant` connection) or `tenancy_config` (the config
     names it as its tenant or domain model, which are central);
  2. otherwise `columns`: the result whose table has more columns, a tie going to central;
  3. `shown`: only one pass showed the model.
- **Conflicts.** A table both databases have with different columns is a warning on the model,
  listing the columns only one side has and which side was kept.
  `stages.model:show.tenant` counts the models the tenant pass showed (`shown`), those that kept
  its result (`kept`), the `conflicts` and each `schema_by`.

The tenancy config and each model's connection name come from `tenancy.php`, run in the booted
app (no database is touched). When it fails, a warning says so; the conventional directories
and the columns then decide.

Known limit: a model naming the central connection by a different name than the config's
`central_connection` (in the work copy's config) has no known side, so the wider table wins.

PHPStan analyses the app's own code: the PSR-4 directories and `files` of the app's Composer
autoload map (`vendor/composer/autoload_psr4.php`, `autoload_files.php`), inside the app and
outside `vendor/`, test directories left out. `*.blade.php` is excluded.

Larastan types Eloquent attributes from the app's migrations, and by default reads only
`database/migrations`. When the app keeps migrations elsewhere (`Modules/*/database/migrations`,
or a directory beside `database/migrations` whose files extend `Migration`, as tenancy packages
do with `database/tenant` and `database/central`), the generated config lists them all in
Larastan's `databaseMigrationsPath` (`stages.phpstan.migration_paths`). On a modular app with
about 160 models this took the model attribute reads Larastan couldn't type from 538 of 1303
to 18.

### The work copy

By default the work directory is `<system temp dir>/cognate-facts/<app name>-<hash of the path>`;
`--work-dir` sets it. The app ends up in `<work dir>/app`. Rules:

- **Never copied:** `.git`, `node_modules`, every `.env*` file at any depth (`.env.example` is
  read, not copied), `auth.json`, the root `storage/`, `vendor/` directories (nested ones
  included; the root one only with `--vendor copy`), `bootstrap/cache/*.php`, `*.sqlite*` and
  `*.db` files, `public/hot` (the Vite dev server's marker; production has none),
  `public/storage`, `.idea`, `.vscode`, `.claude`, `.phpunit.cache`, and every `--exclude`
  pattern. The built assets (`public/build`, Vite's manifest included) are copied when the app
  has them, as production serves them (`cognate-diff` uses the same copy step).
- **Symlinks** are kept only when they are relative and point inside the tree being copied;
  others are skipped and listed in `stages.setup.skipped_symlinks`.
- **`.env`** is generated from `.env.example`. The app's real `.env` files are never opened.
  Values of keys that look secret (`KEY`, `SECRET`, `TOKEN`, `PASSWORD`, `DSN`, `AUTH`, ...) are
  dropped even from the example; a fresh random `APP_KEY` is written, and the database, cache,
  session, queue, mail and broadcast settings point at local, harmless drivers (SQLite file in
  the copy, `array`, `sync`, `log`). The `.env` keys are removed from the child processes'
  environment, so a value exported in the calling shell can't override them.
- **Re-runs** reuse the work directory and copy only files whose size or modification time
  changed. Nothing is ever deleted: a file removed from the app stays in the copy until the work
  directory is removed by hand.
- **Guards:** the work directory must be outside the app, must not be `/`, and if it is not
  empty it must carry the marker file `.cognate-facts-workdir` that the command writes. Anything
  else is refused before a single file is written.

`--in-place` skips all of this and analyses the app directory itself. The app must then already
require `larastan/larastan` (^3) and `brf-tech/cognate-laravel`; nothing is installed and migrations only
run with `--migrate`. The work directory still holds the generated PHPStan config, PHPStan's
cache and the lazy-loading log.

### Run it again after every change

`generate` and `connector-table` stop when a route, its middleware, a model or a package changed after the file was
collected, and name the files ([Sources](#sources)); `audit` warns. Run `cognate-facts` again, then generate and deploy.

### Run it with production's configuration

A package's middleware is recorded when the package adds it with the configuration php-facts
runs with, and the generated app answers `501` on every route that runs one the generator doesn't
know. The work copy already has `APP_DEBUG=false`, and the middleware is read with
`APP_ENV=production`, but the other values come from `.env.example`, and `--in-place` uses the
app's own `.env`. Two development packages to look for there:

- **Clockwork** adds a global middleware while it collects data: with `CLOCKWORK_ENABLE=true`,
  with "collect data always" on, or, when `CLOCKWORK_ENABLE` isn't set, with `APP_DEBUG=true` on a
  local host. It adds headers and a cookie to answers. Run php-facts with `CLOCKWORK_ENABLE=false`
  and `APP_DEBUG=false`, unless production collects too.
- **Boost** adds `InjectBoost` to the `web` group when `APP_ENV` is `local` or `APP_DEBUG` is
  `true`: it adds a script to HTML pages. `APP_DEBUG=false` or `BOOST_ENABLED=false` leaves it
  out.

### Vendor

`--vendor auto` (default) runs `composer install --no-scripts` in the copy and, if that fails and
the app has a complete `vendor/` of its own, copies that instead (a warning in `errors[]`).
`--vendor install` never falls back; `--vendor copy` never downloads the app's dependencies.
`--vendor-from <dir>` copies a vendor directory from somewhere else: another checkout of the
same app installed from the same `composer.lock`.

A private Composer repository that needs credentials makes `composer install` fail; the command
doesn't look for credentials. Use `--vendor copy` or `--vendor-from` with a vendor directory
that was installed where the credentials are. With a copied vendor directory, adding
brf-tech/cognate-laravel and Larastan still makes Composer read every repository's metadata; when a
repository answers "authentication required", it is left out of the **copy's**
`composer.json` (listed in `stages.setup.dropped_repositories`, with a warning) and the require
is retried. Every locked package from it is already in the copied `vendor/`, and a partial
update takes it from the lock.

Which audit packages the copy still needs is read from `vendor/composer/installed.json`, not
from the files: a re-run copies `vendor/` over the previous one, and a package directory left
from then is not installed as far as the autoloader knows.

## Larastan in the app's dependency resolution

Larastan boots the app to answer questions like "what does `$post->author` return", so it has to
run against the app's own Laravel, with the app's own packages. Three ways were tried on the
fixture app (Laravel 13.45, Larastan 3.15.0, PHPStan 2.3.7):

| | How | Result on the fixture |
|---|---|---|
| **(a)** chosen | Copy the app, `composer require --dev larastan/larastan:^3.0 brf-tech/cognate-laravel` in the copy; brf-tech/cognate-laravel comes from a Composer path repository pointing at this package | identical facts (it produces the golden file) |
| (b) | A separate tool directory with its own `vendor/` (Larastan pulled in `illuminate/*` 12.75), PHPStan run with `--autoload-file <app>/vendor/autoload.php` | identical facts; the app's Illuminate classes come first because Composer prepends the autoloader registered last |
| (c) | A tool directory that `replace`s `illuminate/*`, so only Larastan, PHPStan and brf-tech/cognate-laravel are installed, plus `--autoload-file` | identical facts |

All three give the same answer on a small app, so the choice rests on what happens on real ones:

- **Version check.** In (a) Composer checks Larastan against the app's own locked Laravel and
  says so when they don't fit: on a Laravel 10 app the `setup` stage reports
  "composer require larastan/larastan:^3.0 failed (the app is on Laravel 10.48.9)" and the
  artisan stages still run. (b) checks Larastan against a Laravel the tool picked, not the
  app's; (c) checks nothing. Tried on the same Laravel 10 app, (c) started, PHPStan exited 0
  and the facts were empty: Larastan 3 expects Laravel 11+ (`Method casts() was not found in
  reflection of class App\Models\...`, `Class Illuminate\Database\Eloquent\HasCollection was
  not found`), and those errors only show up as PHPStan's general errors.
- **One copy of every class.** In (b) two `vendor/` trees hold `illuminate/*`, `symfony/*`,
  `nesbot/carbon` and more. Which copy loads depends on autoloader order and on what PHPStan
  loaded before the app's autoloader; it worked on the fixture, and nothing guarantees it on an
  app whose packages need a different minor of a shared dependency.
- **The lazy-loading recorder has to be inside the app.** It is a service provider found by
  Laravel's package discovery, so brf-tech/cognate-laravel must be in the app's own
  `vendor/composer/installed.json`. (b) and (c) can't provide that without changing the app's
  dependencies anyway.
- **Cost.** (a) needs Composer and network (or a warm Composer cache) and resolves once per app;
  that is the price of the version check. When the existing lock can't take Larastan as is, the
  command retries with `--with-all-dependencies` and says so (`stages.setup.with_all_dependencies`
  lists the packages that needed it). Only the copy's `composer.json` and `composer.lock` change.

brf-tech/cognate-laravel is required at `Cognate::VERSION` from a path repository
(`options.versions` pins the version, `symlink: true`), so Packagist isn't
involved, and the copy uses the very code that runs the command.

## PHPStan level

No level. The generated config sets `customRulesetUsed: true`, so PHPStan loads none of its own
rules; only the Cognate collectors and the one rule that gathers their data run. Type inference
(including Larastan's) doesn't depend on the level, only the set of rules does. The tests check
this: the fixture analysed with `--level max` gives identical `types`. Without rules the
analysis is faster and the app's own PHPStan errors can't fail the run.

`--level <n>` adds PHPStan's rules at that level and counts the app's errors in
`stages.phpstan.app_errors` and `app_errors_by_identifier`, plus an `info` entry in `errors[]`.
They are never part of the facts and never fail the stage.

The facts come out through a custom error formatter (`--error-format=cognateFacts`) that writes
the facts file and nothing else, and always exits 0. When PHPStan hits internal errors it skips
rules on collected data; the formatter then aggregates the collected data itself
(`stages.phpstan.facts_from` is `collected-data` instead of `rule`, and the stage is `partial`).
Internal errors, and PHPStan's general errors (errors tied to no file, which is where a
crash inside the analysis of one file can end up), are listed in `errors[]`. A run that
yields no symbols at all is `failed`, never an empty success.

## Lazy loading

`Cognate\Audit\LazyLoadingRecorder` uses Laravel's own hooks: `Model::preventLazyLoading()` and
`Model::handleLazyLoadingViolationUsing()`. The handler appends one JSON line per violation
(`model`, `relation`, `file`, `line`; the call site is the first stack frame outside `vendor/`)
and returns, so the relation still loads and the app behaves as before.

It is off unless the environment variable `COGNATE_LAZY_LOADING_LOG` names a file. Then
`Cognate\Audit\LazyLoadingServiceProvider` (auto-discovered through `extra.laravel.providers`)
registers it once the app has booted, after the app's own providers, so an app that sets its own
lazy-loading policy in `AppServiceProvider` doesn't replace it. The fixture app does exactly that.

Each process writes one `{"event":"recording","pid":...}` line when the recorder starts. A log
with markers and no violations means "recorded, none found"; a log without markers means the
recorder never ran, and the stage fails instead of reporting zero.

Laravel reports a violation only for a model that was loaded together with others (the N+1
case); a lazy load on a model fetched on its own is not a violation.

Two ways to use it:

- `--run-tests[=<command>]`: runs the app's test suite in the work copy with the variable set.
  Default command: `vendor/bin/pest`, `vendor/bin/phpunit` or `php artisan test`, whichever
  exists. A failing suite is an `info` entry; the violations of the tests that ran are kept.
- Record elsewhere (staging, a manual session) with `COGNATE_LAZY_LOADING_LOG=/path/log.jsonl`,
  then fold the log in with `--lazy-loading-log /path/log.jsonl`.

## Output

Paths are relative to the app root and use `/`. A section that wasn't collected is empty
(`[]`, zero counts, `recorded: false`), never guessed; `errors[]` says why. Unknown fields must be
ignored by readers: fields may be added within `cognate.php-facts/1`, none are renamed or removed.

### The contract

```text
schema          "cognate.php-facts/1"
generated_at    UTC, ISO 8601
generator       {package, version, php, phpstan, larastan, laravel}   versions from the copy's vendor;
                                                                     laravel: which major's CSRF rules the generated check takes
app_root        the app directory as given (absolute)
sources         {roots: [directory], read: {path: hash}, other: {path: hash}} (Sources, below); absent when
                the stage failed, and in facts from before the field
types
  summary       {functions, params, params_mixed, returns, returns_mixed, properties, properties_mixed}
  files[]       {path, params, params_mixed, returns, returns_mixed, properties, properties_mixed}
  symbols[]     {kind: method|function|property, class, name, file, line, params[{name, type, native}], return}
laravel
  routes        route:list --json, plus per route: wheres {param: regex} and order (the
                position PHP tries it at; fallback routes last);
                a part of the uri computed from APP_KEY is a placeholder (generate.md,
                "Paths computed from APP_KEY")
  models[]      {class, raw}   raw = model:show --json, as it is
  providers[]   the app's own service providers (not `vendor/`'s) the booted app loaded, in
                registration order: their register() ran in this order, then their boot();
                absent when providers.php didn't run
  events        {events: {<event class>: [listener]}, wildcards: [pattern]}: the listeners the
                dispatcher holds for each of the app's own event classes (not `vendor/`'s), in
                the order it calls them; a listener is {class, method, queued} (queued: the
                class implements ShouldQueue), {closure: "file:line"} or {unknown}. Event
                discovery and Event::listen() both end up here, so a listener registered both
                ways is listed twice, as PHP runs it twice. Absent when events.php didn't run
  mass_assignment {unguarded, prevents_silent_discards, snake_attributes}: Eloquent's switches for
                every model once the app has booted (`Model::unguard()`,
                `Model::preventSilentlyDiscardingAttributes()`, `Model::$snakeAttributes`); absent
                when mass-assignment.php didn't run
  blade_directives [name]: what `Blade::directive()` and `Blade::if()` registered, by the app or a
                package, sorted; absent when blade-directives.php didn't run
  macros        {<class>: [name]}: the macros the app and its packages registered on Eloquent's
                builder and relations, the database manager, the HTTP client and the request, where
                Laravel runs a macro in place of a method; the framework's own aren't listed.
                Absent when macros.php didn't run
  http_middleware {global: [class], groups: {name: [class, alias or group]}, aliases: {name:
                class}}: what the HTTP kernel and the router of the booted app hold, `global` in
                the order PHP runs it, parameters kept (`throttle:api`), a closure as `Closure`.
                `settings` is how the app configures Laravel's own: {cors: {config, skip}, proxies:
                {at, headers, config}, trim: {except, skip}, empty_to_null: {skip}, cookies:
                {clear, serialize}, signature: {except}, down: {except}, guests,
                users}. `config` is the booted
                configuration (`cors`, `trustedproxy.proxies`), `skip` the number of callbacks
                that decide for each request (Livewire's for its own requests, known by its code,
                isn't one of them), `clear` which of the session cookie and
                `XSRF-TOKEN` isn't encrypted, `guests` and `users` `default` or `app` (the app's
                own `redirectGuestsTo()`, `redirectUsersTo()`). A setting this Laravel doesn't
                have yet reads as unused; one that can't be read is left out, and the routes answer
                501. The value is that of one start: `generate` looks in the app's code for calls
                that run under a condition.
                Absent when http-middleware.php didn't run, and in facts from before the field:
                `cargo cognate generate` then answers 501 on every route
lazy_loading    {recorded, violations[{model, relation, count}]}
errors[]        {stage: phpstan|route:list|model:show|lazy_loading, message}
```

### Sources

`sources` says which state of the app the facts are of. A hash is the SHA-256 of a file, with CRLF line ends taken
as LF, and a path is relative to the app: the same source has the same hashes on another machine, in another
directory and in a Docker image.

- `read` are the files the facts were taken from: `composer.json` and `composer.lock`, all PHP files of `bootstrap/`,
  `config/` and `routes/`, the migrations, every file PHP loads to start the app, and those of the routes' actions and
  form requests, the middleware, the event listeners and the models, with their parents and traits, wherever they are in
  the app. When one of them changed, is gone, or has a new PHP file beside it, `generate` and `connector-table` stop.
  So does a new file in any `Providers`, `Listeners`, `config` or `routes` directory.
- `other` is the rest of the app's own PHP code (`roots`, from Composer's autoload map). The generators read it from
  the source, so a change there is only a warning.

`.env` files aren't read or listed, nor are `vendor/`, `storage/`, `bootstrap/cache/`, tests and Blade templates.
`config/cognate-bridge.php` isn't either: the generators write it after the facts. A changed environment variable, or a
file edited under `vendor/`, therefore goes unnoticed.

`connector-table` has no app directory. It looks where the facts were taken (`app_root`), or in `--app <DIR>`. If
neither is on the machine it only compares the facts with the generated apps' reports, and stops when an app was
generated from facts of another state.

Counting rules:

- `functions` counts methods and free functions (not closures or arrow functions).
- `params` counts every parameter; `returns` every function except constructors and destructors.
- `properties` counts declared properties, promoted constructor properties included. Eloquent
  attributes aren't declared properties; they are in `types.model_properties`.
- **mixed** means the type PHPStan resolved is `mixed`: written as `mixed` (explicit) or
  implied by a missing type and PHPDoc (implicit). A template type bounded by `mixed` is not
  counted. A type that only contains `mixed` (`array<mixed>`) is not `mixed`.
- A trait member is counted once, under the trait, in the file that declares it, as PHPStan
  sees it from the first class (by name) that uses it. **A trait no analysed class uses isn't
  analysed at all.**
- Types are PHPStan's precise descriptions (`list<string>`, `App\Models\User|null`,
  `array{title: string}`).

### Additions

All of these are within `cognate.php-facts/1`:

- `types.summary`: `methods`, `free_functions`, `files`, `models`, `model_properties`,
  `model_properties_mixed`, `model_properties_unknown`.
- `types.files[]`: `functions`.
- `types.symbols[]`, every kind: `in_trait`, and `context_class` (the using class) when
  `in_trait` is true. Methods: `visibility`, `static`, `abstract`. Properties: `visibility`,
  `static`, `readonly`, `promoted`; a property's type is in `type`, with `params: []` and
  `return: null`.
- Type details, for each parameter (`params[]`), for properties, and for returns with a
  `return_` prefix (`return_native`, `return_phpdoc`, ...):
  - `native`: a native type is written (for a parameter, in the signature);
  - `phpdoc`: a PHPDoc type applies (own or inherited);
  - `mixed`, `mixed_kind` (`explicit`, `implicit` or null);
  - `native_type`: the native type as written, or null.
  Parameters also have `optional`, `variadic`, `by_ref`. `return` is null for constructors and
  destructors.
- `types.model_properties[]`: Eloquent attribute and relation reads (`$model->x` on a model
  class, `?->` included, native properties left out), grouped by class and name: `class`,
  `name`, `type` (Larastan's), `known` (Larastan knows the property), `mixed`, `mixed_kind`,
  `accesses`, `first{file, line}`, and `types` when the reads resolved to different types.
- `types.models[]`: the model classes PHPStan found: `class`, `file`, `line`, `abstract`.
- `laravel.models[].database_override`: `"sqlite"` when `model:show` only worked on the work
  copy's connection (see [What it runs](#what-it-runs)); absent otherwise.
- `laravel.models[].schema` (`central` or `tenant`) and `schema_by` (`connection`,
  `tenancy_config`, `columns` or `shown`): which `model:show` result the entry holds, when the
  tenant pass ran (see [Tenant migrations](#tenant-migrations)); absent otherwise.
- `status` and `status_reason`: only in an incomplete file (see [Incomplete facts](#incomplete-facts)).
- `lazy_loading.violations[].sites[]`: `{file, line, count}` per call site.
- `errors[]`: `severity` (`error`, `warning` or `info`); for one model, `subject` (the
  class), for one tenant migration, `subject` (its file); `detail`, the failing command's own
  output where the message leaves it out (a failed tenant migration). Three more stages:
  `setup`, `migrate` and `facts` (the facts are incomplete). Only `error` entries mean a stage failed; an
  `info` entry is a count or a note (the app's PHPStan errors with `--level`, a failing test
  suite).
- `stages`: one object per stage with `status` (`ok`, `partial`, `failed`, `skipped`), `seconds`
  and details: `setup` (`mode`, `work_dir`, `vendor` (`installed`, `copied` or
  `copied:<dir>`), `composer_require`, `with_all_dependencies`, `dropped_repositories`,
  `env_from_example`, `env_keys`, `env_values_blanked`, copy counts, `skipped_symlinks`),
  `phpstan` (`level`, `paths`, `migration_paths`, `facts_from`, `symbols`, `app_errors`,
  `app_errors_by_identifier`, `internal_errors`, `general_errors`, `exit`), `route:list`
  (`routes`, `router`: routes matched with their constraints, `providers`: how many), `migrate`
  (`exit` when it failed; `tenant`: `status`, `from`, `paths`, `migrations`, `migrated`,
  `failed`), `model:show` (`model_source`, `models`, `ok` (including `database_override`),
  `database_override`, `failed`; `tenant`: `shown`, `kept`, `conflicts`, `schema_by`), `lazy_loading` (`source`, `command`, `test_exit`, `records`,
  `invalid_records`).

## Options and exit codes

`cognate-facts --help` lists every option. Exit codes: `0` the file was written (stage failures
are in `errors[]`), `1` bad arguments or nothing could be written, `3` with `--strict` when a stage
failed (an `error` entry), `4` the facts are incomplete (below; with or without `--strict`).

### Incomplete facts

Facts without the app's models would read as an app without columns or casts. cognate-facts
fails closed when:

- `setup` failed, so no stage ran;
- the app has models and `model:show` showed none of them (the app doesn't boot, say);
- every artisan stage that ran (`migrate`, `route:list`, `model:show`) failed.

It still writes the file, so its `errors[]` can be read, with `"status": "incomplete"` and the
reason in `status_reason` after `schema`, adds a `facts` error and exits 4. The generators
(`cargo cognate`, `cognate-gen`) refuse such a file with an error that names the reason;
`cargo cognate audit` still reads it and warns that it is incomplete. An app without models,
and a run that skipped those stages, are complete.

## Limitations

- Laravel 10 and older: Larastan 3 doesn't support them, so no type facts (the artisan stages
  still run). Larastan 2 runs on PHPStan 1, which the Cognate collectors don't target.
- An app whose migrations use database-specific SQL (PostgreSQL `ALTER TABLE ... ALTER COLUMN`,
  MySQL-only syntax) migrates only partly on SQLite; `model:show` then lacks the columns of the
  tables that weren't created. The `migrate` warning says where it stopped.
- `model:show` boots the app per model, so a provider that needs a real external service at boot
  fails there too; the error names the model.
- Unused traits and code outside the Composer autoload map aren't analysed.
- Lazy loading is only seen where the tests (or the recorded session) go.

## Tests

`php php/tests/run.php`:

1. unit checks of the `.env` builder, the lazy-loading log summary and the work-copy rules;
2. `cognate-facts --run-tests --strict` on `php/tests/fixtures/app` (a small hand-written
   Laravel 13 app: models with relations, casts and accessors, a trait, typed and untyped code,
   PHPDoc-only types, explicit `mixed`, controllers, routes, migrations, tenant migrations in
   `database/tenant` (named by its tenancy config, one with PostgreSQL-only SQL, and tables
   both sides create with other columns), its own lazy-loading policy and a test that
   lazy-loads), compared with
   `php/tests/golden/fixture-app.json` after removing what changes
   between runs (time, paths, durations, the PHP version, `errors[].detail`);
3. the same analysis at `--level max` must give identical `types`;
4. an app that doesn't boot: exit 4 and the file marked incomplete.

`COGNATE_UPDATE_GOLDEN=1 php php/tests/run.php` rewrites the golden file. The fixture's
`composer.lock` is resolved for PHP 8.3 (`config.platform.php`), so the same lock and the same
golden file hold on PHP 8.3 and 8.4. CI: `.github/workflows/php-facts.yml`.
