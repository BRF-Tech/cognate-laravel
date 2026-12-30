# `cargo cognate diff`: differential testing (beta)

`cargo cognate diff` checks that two implementations of a Laravel app behave the same. It
records the HTTP requests an app's own feature tests make, replays them on two or more
targets from the same database state, and compares what each target answers and what it
writes to the database.

The targets:

- **primary**: the PHP app. This is the reference.
- **secondary**: the same PHP app, started a second time. Whatever already differs between
  primary and secondary is noise: random tokens, UUIDs, file names, the wall clock. This is
  Diffy's pattern. Those fields are filtered from the candidate's differences.
- **candidate**: anything with an HTTP base URL. That is a generated Laravel Rust or
  Laravel Go app, or another PHP copy (to prove the harness catches a change).

```text
 feature tests ──record──▶ recording/ ──replay──▶ primary   ─┐
 (PHP, in a copy)          requests.jsonl          secondary ─┼─▶ compare ─▶ diff.json + summary
                           snapshots/              candidate ─┘
```

The harness lives in two places. The recorder is PHP (`php/src/Diff`, `php/bin/cognate-diff`),
because only the app's own process sees each request exactly as the test built it. The
replay and comparison are Rust (`crates/cognate-diff`, `cargo cognate diff`).

## Quick start

```sh
# 1. Record. The app is only read: cognate-diff copies it to a work directory, installs
#    brf-tech/cognate-laravel into the copy and runs the copy's test suite with recording on.
php vendor/bin/cognate-diff record path/to/app --work-dir /tmp/diff-work

# 2. Optional: a candidate copy to change on purpose.
php vendor/bin/cognate-diff copy /tmp/diff-work candidate
$EDITOR /tmp/diff-work/copies/candidate/app/app/Http/Controllers/...

# 3. Replay and compare. Exit code 0: no differences. 1: differences.
cargo cognate diff /tmp/diff-work/recording --candidate-app /tmp/diff-work/copies/candidate/app
```

Without a candidate, `cargo cognate diff <recording>` measures only the noise baseline
(primary against secondary).

## 1. Recording

`cognate-diff record <app>`:

1. Copies the app into `<work-dir>/app`, the same way `cognate-facts` does
   ([php-facts.md](php-facts.md)). It skips `.git`, `node_modules`, `storage`, `public/hot` (the
   Vite dev server's marker: production has none) and the real `.env`, and writes a fake `.env`
   with a random `APP_KEY` and a SQLite database. The built assets (`public/build`, with Vite's
   manifest) are copied when the app has them, as production serves them.
2. Installs `vendor/` in the copy and adds `brf-tech/cognate-laravel` from this checkout as a path
   repository. If the app already locks an older `brf-tech/cognate-laravel` (one installed for
   `cognate-facts`), the copy requires it again. Laravel's package discovery reads the
   provider list from `vendor/composer/installed.json`, and that list comes from the lock.
3. Adds `Cognate\Diff\PhpUnit\RecordingExtension` to the copy's `phpunit.xml`. It names each
   request after its test and records each test's outcome.
4. Writes the replay marker `.cognate-diff-replay` into the copy (see section 2).
5. Runs the copy's test suite with `COGNATE_DIFF_RECORD=<out>`. Pass `--run-tests=<command>`
   to choose the command, and `--test-env KEY=VALUE` to set, for example, a database. A key the
   copy's `phpunit.xml` forces (`<env ... force="true">`) keeps phpunit.xml's value whatever
   `--test-env` says, so a forced `DB_DATABASE` names the database the tests use, and it must
   exist on the server; `record` lists such keys in a warning (`errors` in the manifest).

With `COGNATE_DIFF_RECORD` set, `Cognate\Diff\DiffServiceProvider` prepends the
`Cognate\Diff\RecordRequests` middleware to the global middleware stack. The test client never
puts a request on the wire. For every request the middleware records:

| Field | What it holds |
|---|---|
| `method`, `uri`, `host` | As the test sent them. `host` is replayed as the `Host` header, so URL generation and domain-based tenancy see the same host. |
| `headers` | Every header except `host`, `content-length`, `cookie`, `php-auth-*`, the connection headers and `x-cognate-*`. |
| `cookies` | As the app received them, which means encrypted. The replay copies share the recording copy's `APP_KEY`. |
| `body` | JSON and raw bodies as bytes. Form fields the test passed as PHP values, encoded as `application/x-www-form-urlencoded`. Uploaded files as a `multipart/form-data` body stored under `blobs/<sha256>`, with each file's name, MIME type, size and sha256. |
| `auth` | The guard and id of every already-resolved guard's user (the default guard first), the user class, and whether the model exists in the database. |
| `test`, `test_seq`, `seq` | The test's PHPUnit id, the request's order within the test, and its global order. |
| `now` | The app clock (`Carbon::now()`, microseconds included) when the request started. |
| `config` | The config keys the test changed before the request, compared with the config the app booted with (every provider registered and booted, plus what its deferred providers add, see below): `set` (dot key => the value the request saw, in order; a list is one value, a leaf the test removed carries its parent array whole, and a path in the app's storage or base path starts with `{storage_path}` or `{base_path}` instead), `secret` (keys whose value is a secret, by name only, see below), `dropped` (`database.*`: the harness sets every target's database itself), `unreplayable` (values that aren't plain data) and `paths` (keys whose value holds an absolute path outside the app, a path of the recording machine, by name only). Absent when nothing changed. |
| `snapshot` | The sha256 of a database snapshot taken right before the request (`snapshots/<sha256>.json`). |
| `response` | Status, headers, body, the matched route (`uri`, `name`, `action`) and the exception the app's handler rendered into the response, if any (`exception`: class, message, file relative to the app, line, and up to five exceptions it wraps under `previous`; recordings made before held the class only). |
| `http_client` | The calls the request made with Laravel's HTTP client, in order, and what answered them, faked by the test (`Http::fake()`) or real: method, URL, the request's headers and body, and the response's status, headers and body, or `connection_failed` with the exception's message. Recorded from the client's `ResponseReceived` and `ConnectionFailed` events; absent when the request made no call. |

Each finished test gets a `{"type": "test"}` line with its outcome and, for a failed or errored
test, `failure`: PHPUnit's throwable class and message (up to 4000 bytes).

Layout of a recording (`cognate.diff-recording/1`):

```text
recording/
  manifest.json      what was recorded, the copy's path, the test command and exit code, counts
  context.json       Laravel and PHP versions, app env, session cookie name, guards, morph map
  requests.jsonl     one {"type": "request"} line per request, one {"type": "test"} line per test
  snapshots/<sha>.json
  blobs/<sha>        multipart bodies
  ddl/<sha>.sql      PostgreSQL schema dumps (experimental)
```

The snapshot is taken through the connection's own PDO handle. It therefore sees what the
test sees, including rows inside an open `RefreshDatabase` transaction, and fires no query
events, so tests that count queries are not disturbed. Snapshots are content-addressed:
consecutive requests on the same data share one file.

**What counts as the test's config change.** The baseline is the config of the test's own
application once it booted, so whatever its providers write at boot is no change. A *deferred*
provider registers later: a test's application is bootstrapped through the console kernel
(`CreatesApplication`), whose `bootstrap()` boots the providers and then loads every deferred
provider, and an app that isn't bootstrapped that way loads one when a service it provides is
first resolved. The config such a provider merges (`laravel/tinker`'s, for one) would look like
the test's change on every request. So once per test process the recorder boots a fresh
application of the copy in a separate PHP process (`php/src/Diff/boot-config.php`: the console
kernel's bootstrap, then each deferred service still not loaded), reads its config when the
providers have booted and again at the end, and adds the keys that appeared in between to the
baseline, where the test's application doesn't have them already; a test that never loaded such a
provider hasn't removed its keys. Not in the app under test: loading its deferred providers there,
or booting a second application in its process (which re-points the container instance, the
facades and Eloquent's connection resolver), would change what is recorded. When that process
fails, every request line says so (`recorder_error`, "config baseline: ...").

**Paths in config values.** A value the test set to a path in the copy (`storage_path('app/x')`,
or what a tenancy bootstrapper sets when the test initialised a tenant in process) is recorded
relative to it: `{storage_path}/app/x`, or `{base_path}/...` for a path elsewhere in the app's
directory, recursively inside arrays. Each target puts back its own storage and base path, so
the targets keep their own storage directories (each has its own `LARAVEL_STORAGE_PATH`) instead
of all writing into the recording copy. An absolute path outside both (a drive-letter path, or a
string that starts with `/` and whose first segment is a directory at the file system's root:
`/tmp/x`, not `/`, `/api/v1` or `//cdn.test/x`) is a path of the recording machine: the key is
listed under `paths`, its value isn't recorded, and the request is skipped with that reason.

> **The recording stays on your machine.** It holds the requests exactly as the tests sent
> them, including passwords, API tokens and `_token` fields: a replay needs them to reach
> the same code paths. Nothing is masked. Don't commit a recording, attach it to an issue or
> upload it anywhere. Treat it like a database dump of the test data.

### Smoke requests: routes no test reaches

An app's feature tests rarely reach every route: Livewire and Filament tests
(`Livewire::test`) and service tests never go through the HTTP kernel, so the routes they
exercise have no recorded request, and nothing can be judged on them.
`cognate-diff smoke <work-dir>` (or `record --smoke`, after the tests) adds **smoke requests** to a recording:

```sh
php vendor/bin/cognate-diff smoke /tmp/diff-work --out /tmp/diff-work/recording \
  --test-env DB_HOST=127.0.0.1 --test-env DB_DATABASE=cognate_smoke \
  --prepare "app:fixtures --rows=20"
```

Give `--test-env` only a throwaway database: step 2 drops every table in it.

1. The environment is the tests' (`phpunit.xml`'s `<env>` and `<server>`, then `--test-env`),
   with every outgoing channel forced to a local driver whatever the tests set: mail `array`,
   broadcasting `null`, queues `sync`, cache and session `array`. The work copy's `.env` is the
   throwaway one `record` wrote (no real credential), and outgoing HTTP is refused
   (`Http::preventStrayRequests()`). An in-memory SQLite database becomes the copy's own file,
   since the seeders and the requests run in separate processes.
2. `php artisan migrate:fresh --seed` runs in the copy (`--no-seed` skips it). A seeder that
   needs an outside service or a secret fails here, and the manifest says so
   (`smoke.seed.ok: false` with the error): the requests then run on the migrated database
   without seed data. Seeders are never fed secrets.
3. `--prepare <command>` (repeatable) runs an artisan command of the app after the seeders, in
   the order given: the app's own demo or fixture setup, when the seeders don't make the rows the
   routes need (a seeder that fails on a tenant table, a demo command that creates the tenant).
   Each one's exit is in `smoke.prepare`. It runs once, before the requests, so the requests see
   its rows; nothing it writes is rolled back.
4. One request goes to every route that no recorded request reached (a route counts as reached
   when a recorded request used any of its methods; `HEAD` counts as `GET`): `GET` when the route
   takes it, otherwise its first of `POST`, `PUT`, `PATCH` and `DELETE`. It is sent as a guest,
   and as each guard's first user (the user with the smallest key, from the guard's Eloquent
   provider), through the app's HTTP kernel with a fresh application per request, booted as
   Laravel's tests boot it (the console kernel's bootstrappers, then the HTTP kernel). A route in
   the `api` middleware group is asked for JSON, the others for HTML.

   **Parameters.** A route with parameters (`{record}/edit`) gets a request when every parameter
   has a value from the seeded copy:
   - a parameter the action binds to an Eloquent model (implicit binding: the action type-hints
     the model) takes the route key, or the route's binding field (`{post:slug}`), of the model's
     first row by key;
   - a backed enum parameter takes its first case;
   - a parameter a resource page binds itself takes the route key of its resource's model's first
     row (below);
   - a plain parameter (`{id}`, `{code}`) that the action looks up itself takes that column of the
     model's first row: `Order::find($id)`, `findOrFail()`, `findOr()`, `whereKey()` (the key),
     `Order::where('code', $code)`, `->where('code', '=', $code)` and `firstWhere()` after
     `query()`, `with()` or any other chained call. The lookup is read from the action's source
     (`Cognate\Diff\SmokeSource`), and followed into a method of the action's class that the action
     hands the parameter to (`$this->render($request, $code)`, by position, two levels deep).
     Laravel passes route parameters to the action by position after the container's
     dependencies, so the action's n-th parameter that isn't a service takes the n-th route
     parameter;
   - a served disk's `{path}` (a `local` disk with Laravel's `serve` option): the upload route
     (`storage.<disk>.upload`) puts a fixed text file at `cognate-smoke/smoke.txt` through a signed
     upload URL, then the serve route (`storage.<disk>`) reads it through a signed URL. Both URLs
     expire in 2100, so the same copy signs the same URLs; the upload goes first, and the replay
     keeps that order, so the read finds the file in each target's own storage. The file is
     removed from the copy afterwards (unless it was there before).

   An optional parameter without a value is left out at the end of the URI. A value must pass the
   parameter's `where()`. Otherwise (a model with no row or no table, a parameter nothing looks up,
   a domain parameter) the route gets no smoke request, and `smoke.errors` says why, per
   parameter: the model's error or its missing row when the smoke run looked for one, with the
   `file:line` of the lookup it read (`Cognate\Diff\SmokePath`, smoke.php). With stancl/tenancy, a
   model whose table the central database doesn't have is looked up inside a tenant: the one
   another parameter of the route names (`Tenant::find($tenantId)` in the action), else the first
   tenant by key.

   **Resource pages.** A Filament resource page (`/users/{record}/edit`) type-hints no model: its
   `mount(int|string $record)` resolves the record through the page's resource
   (`getResource()::resolveRecordRouteBinding()`). The smoke run recognises that shape, whatever
   the class: the route's action has a public static `getResource()` naming a class whose public
   static `getModel()` returns an Eloquent model, and a `mount()` parameter of the route
   parameter's name. The value is the first row by key of the resource's route-binding query
   (`getRecordRouteBindingEloquentQuery()`, or the model's own query when that one needs what
   only a request has or, scoped to the logged-in user, finds no row outside a request), by the
   resource's record route key (`getRecordRouteKeyName()`, else the model's route key).

   **Input.** A request is sent without input first. When the validator rejects it (a form
   request's `rules()` or the action's own `$request->validate([...])`, read from the
   `ValidationException` the response carries), it is sent again with input built from the rules
   that validator applied (`Cognate\Diff\SmokeInput`): a JSON body for an `api` route, a form
   otherwise, the query string for `GET`. Both requests are recorded: the first measures the
   rejection, the second the route's success path. One deterministic value per field:

   | Rules | Value |
   |---|---|
   | `in`, `Rule::in`, `Enum` (its `only`/`except`) | the first allowed value (a number for an int-backed enum in JSON) |
   | `exists:table,column` (or a model class, or `connection.table`) | the column's first value in the seeded database |
   | `unique` | the value below, moved on (`smoke-2`, `smoke2@example.com`, `n+1`) until no row holds it |
   | `boolean`, `accepted` / `declined` | `true` / `false` (`1` / `0` in a form) |
   | `integer`, `numeric`, `decimal`, `digits*`, `multiple_of` | `1`, moved into `min`/`max`/`between`/`size`/`gt`/`gte`/`lt`/`lte`; `decimal:n` with `n` places |
   | `date`, `date_format`, `after`, `before` (and `_or_equal`) | 2000-01-03, moved past a date bound; a bound relative to now (`after:today`) reads the clock, which the replay freezes at the recorded time |
   | `email`, `url`, `uuid`, `ulid`, `ip`, `ipv4`, `ipv6`, `mac_address`, `json`, `timezone`, `hex_color`, `Password` | a fixed valid value of that kind |
   | `array`, `list`, a field with elements (`items.*.name`) | one element (`min` elements), `array:a,b` an object with those keys |
   | anything else | the text `smoke`, cut or padded to its length rules, with `starts_with`/`ends_with`, upper case for `uppercase` |
   | `confirmed`, `same`, `different` | the confirmation field too; the other field's value; another value |

   A field that only `prohibited`, `missing` or an `exclude*` rule names is left out. A field the
   rules need (`required`, `present`, `filled`, `accepted`) that can't have a value (a file
   upload, `current_password`, `active_url` or `email:dns`, which need the network, a `regex` the
   text doesn't match, an `exists` table with no row) means no second request, and
   `smoke.errors` names the field and the rule; an optional one is left out. A custom rule object
   or closure isn't read: the value its other rules give is sent, and the request's `notes` say
   so.

   **Writes are rolled back.** Every request runs inside a transaction on each database
   connection its application opens (`Cognate\Diff\SmokeTransactions`), rolled back after the
   response, as Laravel's `RefreshDatabase` does it: the transaction starts with the connection's
   events off, and the application's transaction manager ignores it, so the app's own
   `DB::transaction()` still runs its after-commit callbacks and jobs when it commits. A
   connection the request opens later (a tenant's) is wrapped as it is established. So every
   smoke request runs on the seeded database, which is also what the recorder snapshots before
   it; a write never reaches the next request. PostgreSQL sequences don't roll back: a later
   request's snapshot holds them as the earlier request left them, and the replay restores them
   with it. Files a request writes (other than the served disk's smoke file) aren't rolled back.
5. Each request is recorded like a test's (its snapshot, its response), with
   `"source": "smoke"` and the test name `smoke: <METHOD> <path> as <guest|guard:id>` (with
   ` (input from the validation rules)` for the second request of a validated route). The
   manifest's `smoke` section lists the isolation, the seed outcome, the `--prepare` commands'
   exits, the identities and every request with its method and the status PHP answered (and
   `input: true` for a request with built input); a guard with no user, or whose provider fails,
   is listed under `errors` and gets no requests. The same copy gives the same requests, in the
   same order.

`cargo cognate diff` replays smoke requests like the others and copies `source` into the
report's requests. A smoke request measures that a route answers like PHP on a seeded database;
it is not a test of the app's behaviour, so coverage counts it apart
([generate.md](generate.md#diff-coverage-what-the-differential-test-judged)).

## 2. Identity replay: the ActAs shim

A test that calls `actingAs($user)` never sends credentials. A replay over HTTP has to say
which user the request runs as, so the copy gets a small shim:

- `X-Cognate-Replay-Act-As: <guard>:<id>`. `Cognate\Diff\ActAs` loads the user through the guard's user
  provider (`retrieveById`), then calls `setUser` and `shouldUse`. For Sanctum guards it
  attaches a `TransientToken`, the same as `Sanctum::actingAs`. An unknown guard or user is
  refused, never silently treated as a guest.
- `X-Cognate-Replay-Now: <timestamp>` sets `Carbon::setTestNow` (and `CarbonImmutable`) for the
  request, so the app runs at the time the test ran it (see `clock` below).
- `X-Cognate-Replay-Config: <JSON object>` applies the config keys the test changed before the request
  (the recorded `config.set`, `config([...])` for that request only), before the act-as user is
  loaded, with the target's own `storage_path()` and `base_path()` in place of a value's leading
  `{storage_path}` and `{base_path}` tokens. `cargo cognate diff` sends it to every target when the
  recorded request has any. A key that is malformed or secret, or a value that holds an absolute
  path (the recording carries the app's own paths only as tokens), refuses the whole request (403,
  `X-Cognate-Replay-Diff-Error`).
- `X-Cognate-Replay-Http-Fakes: <base64 of a JSON list>` carries the recorded answers of the request's
  HTTP client calls (`http_client`, without what was sent). The shim installs them with
  `Http::fake()`: each call gets the next answer when its method and URL are the recorded
  call's (a failed connection is `Http::failedConnection()` with the recorded message), and any
  other call is a stray request. A replayed request without the header gets no answers.
- `X-Cognate-Replay-Token: <token>` must accompany any of them.

**Secret config keys** are never recorded with their value and never accepted in
`X-Cognate-Replay-Config`: `app.key`, `app.previous_keys` and everything under them, and any key whose last
segment that isn't a list index is, or ends with, `password`, `passwords`, `secret`, `secrets`,
`key`, `keys`, `token`, `tokens`, `credentials`, `passphrase`, `dsn` or `salt`, in any letter case
(`db_password`, `api_key`, `private_key`, `webhook_secret`, `access_token`, `sentry_dsn`, ...);
an array value with such a key inside it counts too. The list lives in
`Cognate\Diff\ReplayGuard::SECRET_CONFIG_NAMES` and, unchanged, in the generated Rust shim. A
request whose test changed a secret key is reported as `skipped` with that reason: its value
was never recorded, so the replay can't reproduce it.

**CSRF.** In a replay copy the shim calls `VerifyCsrfToken::except(['*'])`, which turns
CSRF verification off. The test client skips CSRF too (`runningUnitTests()`), so the replay
matches what the tests exercised. Regenerating a token would need a session round trip per
request and would put the CSRF check, which the tests never ran, on the replay's path. The
shim also calls `Http::preventStrayRequests()`, so a replayed request can't reach a real
outside service: it gets the answers the recording holds for it, and nothing else.

### What keeps the shim out of a real installation

The shim lets a request pick its user, so it must never run anywhere but a replay copy.
`Cognate\Diff\ReplayGuard` enforces this, and every check below must hold.

At boot. If any check fails, the shim isn't registered and the headers are ignored like
any other unknown header:

1. The environment variable `COGNATE_DIFF_REPLAY` is exactly `1`.
2. The app environment is not `production`, and is not empty.
3. The app's base path holds `.cognate-diff-replay`, a regular file and not a symlink,
   containing:
   - a 64-hex-digit token;
   - the realpath of that same base path;
   - a work directory that contains the base path and holds `.cognate-diff-workdir`.

   The copy step never copies either marker out of a source tree, so an ordinary checkout
   or deployment of the app never has a valid one.

On every request that carries a replay or bridge header (`X-Cognate-Replay-*`,
`X-Cognate-Bridge-*`; the exact lists are in the shared vectors' `headers`, and the connector's own
headers such as `X-Cognate-Route` never count). If any check fails, the request is
answered with 403 and an `X-Cognate-Replay-Diff-Error` header, and nothing reaches the app:

4. The TCP peer is a loopback address. This is `REMOTE_ADDR`, never `$request->ip()`: an app
   with `trustProxies(at: '*')` lets any client choose its own `ip()`.
5. No forwarding header (`Forwarded`, `X-Forwarded-*`, `X-Real-IP`, `CF-Connecting-IP`,
   `Via`, ...) is present. A reverse proxy on the same host makes every peer loopback.
6. `X-Cognate-Replay-Token` equals the marker's token, compared in constant time.

The checks are tested at two levels:

- `php/tests/diff/run.php` exercises every branch without Laravel.
- `php/tests/diff/security.php` runs a real copy of the fixture app behind PHP's built-in
  server. It checks that the header is ignored without the env var, in production and
  without the marker, and that the request is refused with a wrong or missing token, a
  forwarding header, an unknown user or a non-loopback peer. CI runs both.

## 3. Replay and comparison

`cargo cognate diff <recording>` starts each PHP target with PHP's built-in server
(`php -S 127.0.0.1:<free port>` plus Laravel's `server.php`, which is what `artisan serve`
runs). Primary and secondary share the recorded copy's code. Every target gets:

- its own `LARAVEL_STORAGE_PATH`;
- its own bootstrap caches (`APP_SERVICES_CACHE`, `APP_PACKAGES_CACHE`, `APP_CONFIG_CACHE`,
  `APP_ROUTES_CACHE`, `APP_EVENTS_CACHE`);
- its own database.

The environment is built from scratch, in this order:

1. `PATH`, `HOME` and the locale;
2. the `<env>` and `<server>` entries of the copy's `phpunit.xml`, so the targets use the
   tests' cache, session, queue and mail drivers;
3. the config file's `[env]`;
4. `--env KEY=VALUE`;
5. what the harness controls: `COGNATE_DIFF_REPLAY=1`, `DB_CONNECTION`, `DB_DATABASE` and
   `DB_URL=`.

The harness stops every server it started before it exits.

**Database.** In the default `--reset request` mode, every request starts from the snapshot
the recorder took right before it ran:

- **SQLite.** Each distinct snapshot is built once into `replay/snap/<sha>.sqlite`: the
  `sqlite_master` statements, then the rows (`sqlite_sequence` included, so auto-increment
  ids continue where the test's did), then indexes and triggers, so restoring fires no
  trigger. SQLite restores it through its backup API. Before restoring, the harness
  checks both file headers and obtains exclusive access to both databases. SQLite
  updates the change counter so an idle pooled connection sees each restored snapshot.
  The header check reads one database image into memory at a time.
- **PostgreSQL** (experimental): see section 6.

`--reset test` restores only at a test's first request; later requests of the test see
what the earlier ones wrote on the same target.

After a target answers, the harness dumps its database and diffs it against the state it
started from, per table:

- inserted rows, in insertion order;
- deleted rows and updated columns, keyed by primary key (or by an `id` column);
- for a table with no key, rows compared as a multiset.

**Facts.** Each target's answer becomes a set of paths and normalized values, and two
targets are compared path by path:

```text
status                               201
header/content-type                  "application/json"
header/location                      "http://localhost/api/notes/3"
cookie/XSRF-TOKEN                    "<csrf>; path=/; samesite=lax"
body/json/data/title                 "Hello"           (JSON: structural, key order ignored)
body/text/L12                        (HTML and text: normalized lines, line diff)
body/bytes, body/fnv64               (binary bodies)
db/notes/inserted/+0/title           "Hello"
db/notes/updated/id=3/title          "Renamed"
db/notes/deleted/id=4                true
```

By default the compared headers are `content-type`, `location`, `content-disposition` and
`www-authenticate`. `set-cookie` is always compared, by name, with the value masked where
it is random. Its attributes go through three named rules and nothing else, on every target
alike. Every run's summary prints how many headers each rule changed
(`normalised: cookie-attr-case, 26 headers`), and the report holds the counts in
`summary.normalised`:

| Rule | What it does | Why |
|---|---|---|
| `cookie-attr-case` | Attribute names, and SameSite's value, are compared without case. | Browsers match both that way (RFC 6265bis 5.6, 5.6.7). PHP writes `path=/; samesite=lax`, a laravel-rust app `Path=/; SameSite=Lax`. |
| `cookie-attr-order` | The attributes are sorted. | Their order means nothing to a browser. laravel-rust's `EncryptCookies` writes every `Set-Cookie` again through the `cookie` crate, in that crate's order. |
| `cookie-clock` | `expires` is dropped, and a positive `max-age` becomes `<lifetime>`. | With the clock frozen at the recorded time, both count down in real seconds. `max-age=0` is kept for a cookie being deleted (no value, or `deleted`). With `clock = "recorded"`, a live cookie's `max-age=0` is `<lifetime>` too, because PHP computed its expiry from the frozen clock. So a replay doesn't judge the expiry itself; a served check with the real clock does (two requests a known interval apart, as php-session-csrf's cookie-expiry runs do). |

Everything else is compared as written: the name, the masked value, the values of `path`,
`domain` and `max-age` (`/a` and `/A` differ), and the flags `secure`, `httponly` and
`partitioned`. Lax and Strict differ.

A candidate that keeps its own sessions under another cookie name names it in
`candidate_session_cookie`, as the generated `cognate/cognate-diff.toml` of an app without the bridge does. An app `cargo cognate generate` writes with the bridge and `web`
routes sends PHP's own session cookie and `XSRF-TOKEN` on every `web` response (php-session-csrf,
[generate.md](generate.md#phps-session-and-csrf-check-on-the-web-routes)): its
`cognate/cognate-diff.toml` leaves its framework's own session cookie (`app_rust_session`) out with
an `[[ignore]]` instead, so PHP's session cookie is compared as itself; don't add
`candidate_session_cookie` for it, or the candidate's own cookie stands in for PHP's again.

### Normalizers

Every normalizer runs on every target before anything is compared.

| Normalizer | What it rewrites |
|---|---|
| timestamps | ISO-8601 and SQL datetimes become `YYYY-MM-DDTHH:MM:SSZ` in UTC. Fractional seconds are dropped, and a time without an offset is taken as UTC. What this hides of the format is [counted on its own](#time-formats). `timestamps = "mask"` writes `<timestamp>` instead; `"off"` leaves them alone. |
| CSRF and session | `<meta name="csrf-token">`, `_token` inputs and JSON keys (`_token`, `csrf_token`, `csrfToken`, `csrf`) become `<csrf>`. The `XSRF-TOKEN` cookie value becomes `<csrf>`; the session cookie value (its name comes from `context.json`) becomes `<session>`. |
| encrypted payloads | Laravel `Crypt` output (`eyJpdiI6...`, a new random IV every time) becomes `<encrypted>`. |
| JSON key order | JSON objects are compared as maps, never as text. |
| morph aliases | A string equal to a morph-mapped class name (`App\Models\Note`) becomes its alias (`note`), from the recorded `Relation::morphMap()`. |
| auto-increment ids | Inserted rows with an integer primary key are paired in insertion order. A candidate's ids are mapped onto the primary's: in the inserted rows, in foreign key columns that reference the table, in JSON `id` / `*_id` / `*Id` values and in `Location` paths. The mapping is reported per request (`id_map`). |
| target paths | Each target's app path, storage path and `127.0.0.1:<port>` become `<app>`, `<storage>` and `<host>`. |
| health page | Laravel's own `/up` page prints its render time, "Response rendered in 12ms." (`Illuminate/Foundation/resources/health-up.blade.php:38`, `round((microtime(true) - LARAVEL_START) * 1000)`), different on every run. In an HTML body that also carries that page's heading ("Application up" or "Application experiencing problems") and its "HTTP request received." line, the sentence becomes "Response rendered in `<ms>`ms.". The noise baseline can't be trusted with it: the route usually has one request, and primary and secondary often render in the same millisecond. The same sentence anywhere else is compared. |
| user rules | `[[replace]]` regexes from the config file. |

### Time formats

`2026-03-01T10:00:00.000000Z` and `2026-03-01T10:00:00Z` are one moment, but not one answer: a
client that parses the text sees the difference. So each answer is compared a second time with its
times as they are written, only the digits of a fraction as zeros. A field that differs there and
nowhere else is in the request's `time_forms`, and a request with no other difference has the
outcome `time_form`: neither a pass nor a fail in the counts. The summary says how many there are and
shows up to three:

```text
time format only: 2 answers hold the primary's moments, written in another format
  #4 GET /api/comments/1 body/json/created_at: "2026-03-01T10:00:00.000000Z" -> "2026-03-01T10:00:00Z"
```

One such answer makes the run fail. A format the secondary writes differently too is noise, and
`[[ignore]]` applies. `timestamps = "off"` compares every time as written, so these are ordinary
differences there, and `"mask"` looks at no time at all.

### What a pass doesn't prove

Everything the comparison rewrites, masks or leaves out, and what a real difference could hide
behind it:

| What is equated | What it can hide |
|---|---|
| The fraction of a second | Two times inside one second. The number of digits is reported (above), their value isn't. |
| A time without an offset, read as UTC | An app that writes local time where PHP writes UTC with its offset: reported as a time format, not as another moment. |
| A masked CSRF token, session cookie or encrypted value | A wrong token, session id or plaintext. Only that one is there is compared. |
| `candidate_session_cookie` | The session cookie's name. |
| Cookie attributes: their case and order, the `expires` date, and any positive `max-age` | How long a cookie lives: two hours and a year are the same here, and an `expires` that contradicts `max-age`, or is there on one side only, isn't seen: a target that sent `max-age` without it passed against PHP, which sends both. Whether it is deleted is compared. |
| Two cookies of one name | Only the last is compared. |
| The headers | Only `content-type`, `location`, `content-disposition`, `www-authenticate` and `set-cookie` are compared. `cache-control`, `vary`, `allow`, `retry-after`, `x-ratelimit-*`, `etag` and the security headers aren't, unless `headers` lists them. |
| JSON compared as parsed values | Key order, white space, and how a character is escaped (`\/`, `\u00e9`). `1` and `1.0` differ, and so do `{}` and `[]`. |
| HTML and text compared line by line | White space at the ends of a line and in runs, and empty lines, which show in `<pre>`, `<textarea>` and plain text. In HTML also a space between two tags, which shows between inline elements. |
| Class names equal to their morph alias | An app that writes the class where PHP writes the alias, or the other way round. |
| Paired auto-increment ids | Ids that differ: rows inserted in another order, or an id a rolled back insert used up. |
| Target paths and hosts | A path or port of one target in the other's answer is reported; one under the target's own path isn't. |
| Noise (`noise = "route"`) | A real difference in a field that changed between two PHP runs on any request of the route, in any row. `"request"` is narrower. |
| `unstable` requests | Their differences are listed, but don't make the run fail. |
| `ignore_tables`, `[[ignore]]`, `[[replace]]` | What they name. The report counts dropped fields (`ignored`); it doesn't count tables or replacements. |
| What was never recorded | A pass covers the kinds of answer the requests got, no others. `response()->json(null, 204)` drops its `Content-Type` in PHP; a target that kept it passed as long as every recorded 204 came from `noContent()`. |
| Not looked at | Files, mail, queued jobs, the cache, logs, the response's timing, and `sessions`. |

Read `noise_filtered`, `ignored` and `unstable` next to a pass: with all three at zero, the rest of
this table is what is left.

### Noise baseline

The secondary is the same code on the same snapshot, so a field on which primary and
secondary differ isn't deterministic. On one request, every such field is noise. With
`noise = "route"` (the default), a noisy field pattern is noise on every request of the
route: array indices, inserted-row positions and row keys become `*`, so
`body/json/data/3/token` makes `body/json/data/*/token` noise for `GET api/notes`. HTML
noise is tracked by the primary's line numbers, per request.

`status` is never noise. If primary and secondary answer with different statuses, the
request is reported as `unstable`: it isn't deterministic, and the candidate can't be
judged on it.

`[[ignore]]` rules drop fields entirely; they are counted as `ignored`, not as noise.
`ignore_tables` (default `sessions`, `cache`, `cache_locks`, `sqlite_sequence`,
`telescope_*`, `pulse_*`) leaves tables out of the database comparison. They are still
restored.

### Configuration

All keys are optional:

```toml
# cognate-diff.toml
[compare]
headers = ["content-type", "location"]
timestamps = "canonical"      # canonical | mask | off
clock = "recorded"            # recorded (X-Cognate-Replay-Now) | real
noise = "route"               # route | request | off
ignore_tables = ["sessions", "cache", "cache_locks", "sqlite_sequence"]
timeout = 60                  # seconds per replayed request
candidate_session_cookie = "app_rust_session"   # the candidate's own session cookie, compared
                                                # as the session cookie (default: none)

[[ignore]]
route = "GET api/*"           # glob over "METHOD route-uri"; default "*"
paths = ["body/json/meta/**", "db/audits/**"]
reason = "audit rows carry the request id"

[[replace]]
pattern = "req_[0-9a-f]{16}"
with = "<request-id>"

[env]                         # extra environment for the PHP targets
MAIL_MAILER = "array"
```

Path globs: `*` matches within one segment, and `**` matches any number of segments.

## 4. The report: `cognate.diff/1`

`--out` writes the report as JSON (default `<work>/diff.json`) and prints a summary on the
terminal.

```jsonc
{
  "schema": "cognate.diff/1",
  "generated_at": "2026-12-02T10:00:00Z",
  "generator": {"name": "cognate-diff", "version": "0.1.0-beta.2"},
  "recording": {"dir": "...", "app": "notes", "requests": 13, "tests": 12, "invalid_lines": 0, "db_driver": "sqlite"},
  "targets": [{"name": "primary", "kind": "php", "base_url": "http://127.0.0.1:41231", "app": "...", "database": "...", "log": ".../server.log"}],
  "settings": {"reset": "request", "clock": "recorded", "timestamps": "canonical", "noise": "route",
               "headers": ["..."], "ignore_tables": ["..."], "ignore_rules": 0, "replace_rules": 0,
               "config": null, "normalizers": ["timestamps", "csrf-and-session", "..."]},
  "summary": {
    "outcome": "pass",            // pass | fail | baseline (no candidate)
    "requests": 13, "replayed": 13, "skipped": 0, "errors": 0,
    "passed": 13, "failed": 0, "unstable": 0,
    "setup_gaps": 0,              // failed in the recording for a setup reason: not judged
    "time_forms": 0,              // differ only in how a time is written
    "differences": 0,             // candidate fields that differ and aren't noise
    "noise_filtered": 7,          // candidate fields filtered by the noise baseline
    "ignored": 0,                 // candidate fields dropped by [[ignore]]
    "noise_fields": 5             // distinct noisy field patterns over all routes
  },
  "fidelity": {"compared": 13, "status_matches": 13, "mismatches": []},
  "routes": [{"route": "POST api/notes", "requests": 3, "passed": 3, "failed": 0, "unstable": 0,
              "skipped": 0, "errors": 0, "differences": 0, "noise": ["body/json/request_id"]}],
  "tests": [{"test": "Tests\\Feature\\NotesTest::test_creates_a_note", "recorded": "passed",
             "requests": 1, "passed": 1, "failed": 0, "unstable": 0, "skipped": 0, "errors": 0}],
  "requests": [{
    "seq": 4, "test": "...", "route": "POST api/notes", "method": "POST", "uri": "/api/notes",
    "outcome": "fail",            // pass | fail | unstable | skipped | error | setup_gap | time_form
    "reason": null,               // why skipped, error or setup_gap
    "setup_gap": null,            // for setup_gap: {"kind": "vite_manifest", "evidence": "response.exception",
                                  //   "exception": "...", "message": "...", "missing": ".../public/build/manifest.json"}
    "recorded_status": 201,
    "targets": {"primary": {"status": 201, "ms": 31}, "candidate": {"status": 201, "ms": 29}},
    "differences": [{"path": "body/json/data/title", "kind": "changed", "primary": "Hello", "other": "HELLO"}],
    "noise_filtered": ["body/json/request_id"],
    "baseline": [{"path": "body/json/request_id", "kind": "changed", "primary": "…", "other": "…"}],
    "id_map": {"candidate": {"notes": {"7": 3}}}
  }]
}
```

- `kind` is `changed` (both targets have the field), `missing` (only the primary has it) or
  `extra` (only the other target has it).
- A request's `source` is `smoke` for a smoke request (above); a test's request has none.
  `settings.only` lists the `--only` globs of a filtered run.
- `fidelity` compares the primary's replayed status with the status the test saw. A
  mismatch means the replay doesn't reproduce the test, for example because the test relied
  on session state or on a fake (see Limits).
- `routes[]` and `tests[]` count `setup_gaps` too, when there are any.

### Setup gaps: what the recording copy couldn't reproduce

A request can fail in the recording itself for a reason in the work copy, not in the app: a page
that uses `@vite` throws `Illuminate\Foundation\ViteManifestNotFoundException` when the copy has
no `public/build/manifest.json` (an app whose assets were never built has none to copy). Every
target then fails the same way, so the request measures the copy, not the code. The harness
reports such a request as `outcome: "setup_gap"`, counted in `summary.setup_gaps` and never as a
PASS, a FAIL or "both 5xx", when the recorded status is `5xx`, the primary's replay is `5xx` too
(a copy that gained the assets since is judged as usual), and the recording shows the reason. The
known reasons are an explicit list (`crates/cognate-diff/src/setup.rs`, today only
`vite_manifest`), each matched on evidence, in this order:

1. `response.exception`: the exception, or one it wraps, is of the rule's class, or its message
   starts with `Vite manifest not found at: `;
2. `test.failure`: the test's own failure message names it;
3. `response.body`: the recorded body names the class or the message (a debug error page);
4. `manifest.errors`, for recordings made before 1 and 2 existed: the test run's output in the
   manifest names the message and `at <test file>:<line>`, the request's test failed, and its
   `test_file` is that file, or its class is the file's (Pest generates its test classes, so a
   Pest test's `test_file` is `eval()`'d code and its class, `P\Tests\Feature\PageTest`, is
   what names the file). The manifest holds only the tail of the output, so this finds the
   last failure it shows.

`setup_gap` holds the rule (`kind`), the evidence's source (`evidence`), the exception class when
the recording names it, the message's first line, and what the copy lacks (`missing`, the path
the message names). The fix is in the copy, never in PHP: build the assets
(`npm ci && npm run build` in the app) and record again. A manifest is never faked.

Exit codes of `cargo cognate diff`:

| Code | Meaning |
|---|---|
| 0 | No differences, or no candidate. |
| 1 | Differences, or requests the primary couldn't answer. |
| 2 | Bad arguments or configuration. |
| 3 | The harness failed: a target didn't start, or the recording can't be read. |

## 5. The contract a candidate meets

A candidate is a base URL: `--candidate-url http://127.0.0.1:8080`. To be compared on equal
terms with the PHP primary, a Laravel Rust app (or any other implementation) provides the
following.

1. **HTTP.** It serves the app's routes under the base URL. It honours the `Host` header for
   URL generation (redirects, `Location`, absolute links). It follows the same status,
   header and body conventions as Laravel: JSON errors for `Accept: application/json`, 302
   redirects, 422 validation bodies.
2. **The ActAs equivalent.** When the replay mode is switched on (the Rust side's own
   equivalent of `COGNATE_DIFF_REPLAY=1` plus a marker, and never in production), it
   accepts these headers:
   - `X-Cognate-Replay-Token`: a shared secret. Pass it with `--candidate-token`.
   - `X-Cognate-Replay-Act-As: <guard>:<id>`: authenticate the request as the user with that
     primary key on that guard. An unknown guard or user answers 403. A guard only the PHP app
     logs users in to, which a generated Rust app asks about through the bridge, isn't unknown:
     the act-as goes on to PHP in the bridge's signed body, where PHP's shim answers for it
     ([bridge.md](bridge.md#the-logged-in-php-user-phpuser)).
   - `X-Cognate-Replay-Now: <ISO-8601 with microseconds>`: the request's clock.
   - `X-Cognate-Replay-Config: <JSON object of dot keys>`: the config keys the recorded test changed before
     the request, for this request only (a secret key answers 403; the list is above). A string
     value that starts with `{storage_path}` or `{base_path}` takes the candidate's own storage
     and base path in place of the token; a value that holds an absolute path answers 403.
     Characters outside printable ASCII travel as JSON `\uXXXX` escapes.
   - `X-Cognate-Replay-Http-Fakes: <base64 of a JSON list>`: the answers the request's outgoing HTTP
     calls get, in order (`[{"method", "url", "status", "headers", "body": {"text"|"base64"}}`
     or `{"method", "url", "connection_failed"}`). The next call gets the next answer when its
     method and URL are the same; any other call is refused as PHP's
     `Http::preventStrayRequests()` refuses it (`StrayRequestException`, "Attempted request to
     [url] without a matching fake."). A replay copy never sends a request to the network,
     with or without the header.
   - `X-Cognate-Replay-Reconnect: 1`: the harness rebuilt the database since the last request (on
     PostgreSQL, `DROP DATABASE ... WITH (FORCE)` killed every open connection). A candidate that
     keeps database connections open between requests closes them before it handles this one.
     The harness sends it, with the token, on the first request after every reset; PHP's shim
     removes it like the other headers.

   It applies them only to a request whose TCP peer is loopback, with no forwarding header
   and the right token. Otherwise it answers 403 with an `X-Cognate-Replay-Diff-Error` header. It
   strips the headers before the app sees them, and with replay mode off it ignores them.
   CSRF verification is off in replay mode.

   An app written by `cargo cognate generate` has this shim (`src/replay.rs`, see
   [generate.md](generate.md#replay-the-generated-app-as-a-diff-candidate)), with the PHP
   marker's format. On the routes it forwards to PHP (`http_forward`), the replay travels in the
   bridge's signed envelope and the PHP app's shim applies it there; give that PHP app a replay
   copy's marker with the same token. The generated app freezes its own clock at `X-Cognate-Replay-Now`
   for the request (`src/clock.rs`, [generate.md](generate.md#the-clock)), so it is compared with
   `clock = "recorded"` (the generated `cognate/cognate-diff.toml`); laravel-rust's own clock
   (sessions, signed URLs) can't be moved by an application and stays on the system time. Its
   HTTP client (`src/http_client.rs`) answers from `X-Cognate-Replay-Http-Fakes` for that request only
   (a task-local value of the request's future). On a route it forwards to PHP the answers travel,
   for replays only, in the bridge's signed envelope (`replay.http_fakes`, [bridge.md](bridge.md)),
   and PHP's shim applies them there; a PHP app that isn't a replay copy drops them.
3. **The database snapshot.** It uses the database the harness resets:
   - SQLite: `--candidate-db path/to/file.sqlite`. Use a dedicated, writable file in
     DELETE journal mode. Finish reads and writes between requests. Idle connections
     can stay open. The harness stops on a WAL header, a `-wal`, `-shm` or `-journal`
     side file, or an active reader or writer. Let SQLite recover and close the
     database cleanly before replay. Never remove recovery files by hand.
   - PostgreSQL (experimental): `--candidate-db pgsql:cognate_<name>`. The harness drops and
     recreates this database from the snapshot's template before every request, with
     `WITH (FORCE)`, so connections are dropped; the next request carries
     `X-Cognate-Replay-Reconnect: 1`.

   It writes the same tables and columns as the PHP app, because the database comparison is
   per table and per column.
4. **Determinism where PHP is deterministic.** Anything the secondary shows as stable must
   be stable in the candidate. This includes the order of JSON arrays, ids (allocated from
   the restored sequences; shifted ids are mapped, but must keep insertion order) and
   morph values (an alias or the same class name).

### Reading a result: what a PASS measured

A request passes when the candidate answers like the primary. What that proves depends on the
primary's answer, so count passes by it:

- **success path**: the primary answers `2xx` or `3xx` (and the database changes are compared):
  the candidate did the work;
- **error path**: the primary answers `4xx`: the candidate refused like PHP (validation, a
  missing row, a guard). It says nothing about the success path of the same route;
- **both fail**: the primary answers `5xx`: the replay doesn't reproduce the test (a recorded
  `200` the primary can't repeat). Not a success of either side. A request whose recording failed
  for a setup reason is reported apart, as a setup gap (above).

Also compare the recorded status with the primary's: a request recorded as `200` that the
primary answers `401` (a token that expired because the clock wasn't the recorded one, say)
only measures a refusal. With `clock = "recorded"` the primary runs at the test's time and
reproduces it.

When the candidate is a generated app ([generate.md](generate.md)), read its FAILs with its
report: a `501` is a handler that isn't translated in full (its guard prefix answered the error
paths it could), a `403` from an input is a question the generator couldn't answer (the input is
in the report's `needs_decision` and in `cognate/review.json`). A candidate generated with a
decisions file (`--decisions`) measures the answers in that file: count its results apart from
a run without one until a human has approved them.

## 6. PostgreSQL (experimental)

Apps whose tests run on PostgreSQL are recorded and replayed through `psql` and `pg_dump`.
Both must be on `PATH`, and must be at least as new as the server.

- **Recording.** The snapshot holds every table in every non-system schema as `json_agg`
  rows, read through the test's connection, so it sees rows inside its transaction. It
  also holds the sequences' `last_value`. Alongside it goes the committed schema as
  `pg_dump --schema-only`, re-dumped only when the column layout changes. The password goes
  through `PGPASSWORD`, never the command line.
- **Replay.** Each distinct snapshot becomes a template database `cognate_snap_<hash>`:
  1. the schema dump;
  2. every table's rows through `json_populate_recordset`, with
     `session_replication_role = replica` so triggers and foreign keys don't fire;
  3. `setval` for each sequence.

  Before each request a target's database `cognate_t_<target>` is dropped and created again
  from the template (`CREATE DATABASE ... TEMPLATE`). The harness only ever creates or drops
  databases whose names start with `cognate_`.
- **Connection.** The server comes from the same `DB_*` variables the PHP targets get, for
  example
  `--env DB_HOST=127.0.0.1 --env DB_PORT=55433 --env DB_USERNAME=postgres --env DB_PASSWORD=...`.
  Use a throwaway server: the harness needs `CREATE DATABASE`, and restoring with
  `session_replication_role` needs a superuser.
- <a id="pooled-candidates"></a>**Pooled candidates.** The candidate's database is dropped and created again before every
  request, which kills the connections a pooled candidate holds; a pool that hands a dead
  connection out answers that request with a `500` ("terminating connection due to
  administrator command"). The harness therefore sends `X-Cognate-Replay-Reconnect: 1` with the first
  request after a reset. A generated Laravel Rust app closes its pools with
  `DatabaseManager::disconnect`. A generated Go app discards idle connections on its default
  writer and each cached PostgreSQL tenant schema pool. The tenant pools retain their
  configured limits. The shim leaves checked-out connections alone and only runs on an
  authenticated replay request. It does not retry application queries. The other ways were
  weighed against it. A separate database name per request
  would need the candidate to switch its default and its tenant connections per request, and
  restarting the candidate between requests would make the harness own the candidate's process
  and add its boot to every request. On a 103-request pilot the earlier stopgap (a 1 ms
  `max_lifetime` in the replay copy) still left 11 such `500`s; with the header there were none.
- **Speed.** Every reset drops a database, and PostgreSQL waits for a checkpoint on each
  `DROP DATABASE`. On a durable server that is seconds per request. On a 103-request pilot
  a single drop waited 30 s. A throwaway server needs no durability, so start it with
  `-c fsync=off -c synchronous_commit=off -c full_page_writes=off`, or run
  `ALTER SYSTEM SET ...` and then `SELECT pg_reload_conf()`. Building the templates is the
  other cost: about 4 snapshots a minute on the pilot's disk. Each one is built once per
  server and reused by later runs.
- **Schema-per-tenant apps** (stancl/tenancy with the PostgreSQL schema manager). Tenant
  schemas are ordinary non-system schemas, so their rows are in every snapshot. The request
  is replayed with its recorded `Host` header, API key and token headers. Whatever
  identified the tenant in the test identifies it again, and the central `tenants` and
  `domains` tables are restored with everything else. A tenant that the test started in
  process (`tenancy()->initialize($tenant)` before `get()`), or that comes from
  `withSession()`, is not in the request. Such requests replay without a tenant, usually as
  a 500, and are listed under `fidelity`. One requirement: `pg_dump` sees only committed
  schemas. A tenant schema created inside a test's open transaction is missing from the
  dump, so restoring its rows fails and the request is reported as `error` with the reason.
  Tests that create tenants outside the transaction (`DatabaseMigrations`, or tenancy's own
  test helpers that commit) replay fine. Smoke requests see what `migrate:fresh --seed` makes,
  which is the central schema (a seeder that writes a tenant table fails there, and the seed is
  reported as failed), and what the `--prepare` commands make. A tenant one of them creates
  (the app's demo setup) is there for the parameters: a model whose table only the tenant schema
  has is looked up inside it. Without a tenant, a parameter bound to a tenant model has no table
  to take a value from, so its route gets no smoke request (`smoke.errors` names the error). A
  guard whose users live in a tenant's schema has no first user in the central database, so
  smoke requests don't act as one.
- **Not yet supported:** generated columns (inserting into them fails), and multi-column
  foreign keys for id mapping.

## Limits

- **No MySQL snapshots.** The recorder marks a MySQL database as unsupported and its requests replay
  without a database reset, so a comparison there doesn't show that a route answers as PHP. The
  generators do write apps for [MySQL 8.4](generate.md#mysql-84-base-migrations).
- **Only HTTP requests are recorded.** Livewire component tests (`Livewire::test`), console
  commands, jobs dispatched directly and model tests that never go through the HTTP kernel
  are not replayed. Filament pages tested through Livewire are not replayed either.
- **No session carried between requests.** Each replayed request starts from the database
  snapshot, with an empty session under the tests' session driver (usually `array`). A test
  that relies on `withSession()` or on state a previous request left in the session replays
  differently. `fidelity` shows these as status mismatches.
- **Test-time state.** The config keys a test changed before its request (`config([...])`) are
  carried (`X-Cognate-Replay-Config`, above), but not secret keys or paths outside the app (the request
  is skipped) or `database.*` keys (the harness sets the database). A test's `App::setLocale()` changes `app.locale` and the
  translator's locale; the replay carries `app.locale` as config only, so the translator keeps
  the locale it was built with. An environment switched inside the test
  (`app()->detectEnvironment()`), `tenancy()->initialize()` and anything else the test did to the
  running app before the request exist only in the test process: such requests usually come
  back with another status and are listed under `fidelity`. They still count as passed when every
  target agrees, so read `fidelity` next to the pass count. Recordings made before the recorder
  captured `config` carry no overrides: record again to replay them.
- **Build assets.** The copy takes the app's `public/build`. An app whose assets were never built
  has none, and a page that uses `@vite` fails in the recording copy itself
  (`ViteManifestNotFoundException`); such requests are setup gaps (above). Build the assets in the
  app and record again.
- **Fakes.** What a request's HTTP client calls got, faked with `Http::fake()` or real, is
  replayed with the request (`X-Cognate-Replay-Http-Fakes`); a call the recording doesn't hold is
  refused (`preventStrayRequests`). Each attempt of a call with `retry()` was a call of its own
  when the test ran, and takes the next answer in the replay. A test that also fakes the client's events
  (`Event::fake()` without an exception list) records no answers, and its requests' calls are
  refused in the replay. `Queue::fake()`, `Mail::fake()`, `Storage::fake()` and `Event::fake()`
  only existed in the test process. Queues, mail and caches use the tests' drivers from
  `phpunit.xml`. Files go to the target's own storage directory, and the filesystem is not
  compared. Calls made after the response (a terminable middleware, a job pushed to a
  queue) are not recorded with the request.
- **Identity.** A test that acts as a user that was never saved (`actingAs(new User)`) can't
  be replayed, because ActAs loads users from the database. Such requests are skipped with
  a reason. Sanctum token abilities (`Sanctum::actingAs($user, ['read'])`) are not
  reproduced: the replay gets a `TransientToken`, which allows everything.
- **Clock.** `X-Cognate-Replay-Now` freezes PHP's clock for the request. SQL `CURRENT_TIMESTAMP`
  defaults and `sleep()` still use real time; the noise baseline filters what that changes.
- **Encrypted values** are masked, because their IV is random. A candidate that encrypts
  different plaintext is not caught by value.
- **Keys.** The replay copies share the recording copy's `.env` and therefore its
  `APP_KEY`. If `phpunit.xml` sets `APP_KEY`, the targets get that one.
- **Types.** SQLite values are compared as stored. A candidate that writes `'1'` where PHP
  wrote `1` into a column with numeric affinity is reported, which is usually what you
  want.
- **One run at a time per work directory.** Targets, templates and reports live under
  `replay/` next to the recording.
