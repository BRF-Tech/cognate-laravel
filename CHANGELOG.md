# Changelog

Cognate for Laravel is in beta: until 1.0, any release can change what the last one did. The crates, the PHP
package and the Go module share one version.

## 0.1.0-beta.4 (2026-12-30)

The fixes are in the generated code: after the upgrade, generate the apps again.

### Fixed

- **`php artisan down` behind the connector.** The Rust and Go apps' routes answered `502` instead of the `503` with its
  `Retry-After` and `--render` page: the connector took the apps' answer for a refusal. The site was closed all the same.
  The `503` has PHP's `Cache-Control: no-cache, private` now too, also when an app is asked directly.
- **A CORS preflight request behind the connector,** for a Rust or Go route that takes `OPTIONS` itself, answered `502`.
- **Symfony 7.4.28, 8.1.16 and 8.2.3 (December 2026).** An app that had updated to 7.4.28 or 8.1.16 lost PHP's page for
  a status without a view of its own, such as a `405`: the generator didn't know the page's new `viewport` line, and the
  app sent its framework's page. It now has both pages. Three other answers changed with these releases, and the
  generated apps give the one of the version in `vendor/`, else in `composer.lock`: a download for Internet Explorer 8
  over HTTPS has `Cache-Control: private` (before, none); `getPreferredLanguage()` keeps a region of digits, as in
  `es-419`; `fullUrl()` keeps the order of a query whose names PHP reads as one, such as `a.b` and `a_b`. Collect the
  facts and generate again after `composer update`.

## 0.1.0-beta.3 (2026-12-30)

Fixes for running Rust, Go and PHP side by side on one app: requests that ran twice, sessions and queues with the
same names, and facts that were older than the app.

### Upgrading from 0.1.0-beta.2

- **The order.** Look at your queues first (below). Then upgrade the PHP package: the apps you have keep working with
  it. Run `cognate-facts` again and generate the apps again. With the connector, upgrade it too, and make and sign its
  table again. Then run `<app> migrate --force` for each app and start it.
- **Collect the facts again before you generate.** `generate` and `connector-table` now stop when the PHP app has changed
  since its facts were collected, and name the files. 0.1.0-beta.2 didn't: a route that got `->middleware('auth')`
  afterwards was still answered without a login. Facts that 0.1.0-beta.2 collected can't be checked, and only give a warning.
  [What counts as a change](docs/php-facts.md#sources).
- **Visitors of an app that keeps its own sessions, not PHP's, may get a new session once.** An app that had PHP's name for its
  cookie, from PHP's `.env`, now has `app_rust_session` or `app_go_session`. A `SESSION_COOKIE` that isn't PHP's name stays, and
  `COGNATE_SESSION_COOKIE` is taken as it is. Sessions in files move to a directory of their own, so those start again
  with any name. Such a visitor logs in again, and a form that was open answers `419`.
- **Redis queues with names that start with `go:` or `rust:`.** The Rust app puts `rust:` before them now. Stop both
  apps and their workers, and empty such a queue with the old version first, its delayed and failed jobs too. If both
  apps sent to it, start no worker on it: a worker would take the other app's jobs.
  [The steps, in their order](docs/generate.md#queues-named-go-or-rust).
- **A Go app with a `database` queue and a `COGNATE_QUEUE_PREFIX` with a character such as `:` or `.` in it.** Its four tables have
  other names now: `acme:go_jobs` is `acme_go_jobs`, and so on for `…failed_jobs`, `…job_batches` and `…job_batch_jobs`. Stop the
  app and its workers and rename them before you start the new version. The jobs in them stay. Until then `migrate`
  stops and names them, and the app doesn't start.
- **A Rust app with a prefix such as `app.` on PostgreSQL or MySQL,** which it took for a schema's name: rename `app.jobs` to
  `app_jobs`, and the other three. `migrate` stops and names them until then.
- **A Rust app doesn't start with a `COGNATE_QUEUE_PREFIX` that ends in `go_`, `go:` or the like,** because a Go app's tables
  have such names. Choose another prefix. [How the tables get their names](docs/generate.md#the-database-queue).

### Changed

- **`php artisan down` closes the generated apps too,** where they can see its file. On another path, name it with
  `COGNATE_DOWN_FILE`. [Maintenance](docs/getting-started.md#maintenance).
- **Some routes with `auth:sanctum` move to PHP.** Setting a "last used" time, such as Sanctum's `last_used_at`, is a write.
  0.1.0-beta.2 left it out when it chose the routes, so a request that stopped after it got a `501`. Routes whose code is
  known to stop at some value after such a write are PHP's now.
- **Fewer routes move to PHP for a stored date nobody looks at.** A date the app can't hold, past the year 9999 say, made
  every route PHP's that read its row after a write. Now only a route whose code may look at the column is: by name, in
  a view, or with the whole model in an answer, an event or a job.
- **Idle connections close after 4 seconds** instead of 20, before the server behind closes them. In the apps
  `COGNATE_BRIDGE_POOL_IDLE_TIMEOUT` sets it.
- **The connector answers `TRACE` with `405`.**

### Fixed

- **A request could run twice.** When a connection broke after the connector had sent a request and before the answer
  began, it sent the request again. It did so for `GET`, `HEAD` and `OPTIONS`, and for a request without a body that had an
  `Idempotency-Key`. A route that writes then wrote twice. The answer is a `502` now, unless nothing of the request had
  been sent. The Go app did the same with requests for PHP, but PHP refused the second one. The Rust app never did.
  [Failure modes](docs/connector.md#failure-modes).
- **Session cookies and files.** With PHP's `.env` unchanged, Rust, Go and PHP had one cookie name, and each answer
  replaced the last one's session. With `SESSION_DRIVER=file` they shared a directory too.
  [What each app uses now](docs/generate.md#the-apps-own-sessions-and-cache).
- **Two `migrate`s at once** ran a migration twice in the Rust app, or stopped at a table the other had just made. They wait for
  each other now, the Go app's too, on PostgreSQL and MySQL. On SQLite run one at a time. A Go app's `migrate` needs 3
  connections to the database at once.
  [Connections, SQLite, and what has no lock](docs/generate.md#the-apps-own-sessions-and-cache).
- **When PHP's session cookie got the same name as the app's** after the facts were collected, every form answered `419` in
  the Go app, and the Rust app didn't start. An app with the bridge now asks PHP for the name when it starts, and takes
  another one if they are the same. Until PHP has answered, the app sends no session cookie of its own.
  [What it does when PHP is away](docs/generate.md#session-cookie-name).
- **`COGNATE_QUEUE_PREFIX=acme:`** with the `database` queue stopped the Rust app's start. A table's name has `_` for such a
  character now, in the Go app too.
- **Redis queues.** With one `COGNATE_QUEUE_PREFIX` for both apps, a queue named `go:default` in the Rust app was the Go
  app's `default`.
- **An expired session on a page that goes to PHP.** `url()->previous()` gave that page itself. The fix is in the PHP
  package.
- **`SESSION_CONNECTION`** with the name of a Redis connection only PHP has stopped the Go app's start.
- **`APP_ENV=testing`** turned off the check for the app's own tables, so the first page failed instead of the start.
- **Laravel 13.50** answers a few requests in another way, and the apps now answer as the release your facts were collected with. With `APP_DEBUG`
  off, a model that isn't found is `Not Found`, no longer the name of its class and its key. The errors of a rule for a list's items
  (`tags.*`) come in the order they were sent, and a signed file URL takes one `expires`. After you upgrade Laravel, collect the facts and generate
  again. [What follows the release](docs/generate.md#what-follows-the-laravel-release). When a remember-me cookie logs a
  visitor in through the bridge, the PHP package keeps the password hash in the session where the installed Laravel does
  so: 13.50 and later, and 12.79 and later of Laravel 12.
- **A table of PHP's called `cognate_cache`** (or another name the apps use) was taken for the app's own and left out
  without a word. The generator now stops and names any whose columns aren't exactly the app's.
- **JSON read before a write and used after it.** A stored number past a float's range, which PHP reads as `INF`, stopped
  the code where it was used, and after a write that was `501`. The app now looks for such a value as it reads the row,
  while PHP can still take the request over. So it does with arrays nested deeper than 256.
- **What a loop did counts for its condition.** A `while` or `for` whose body wrote a row and whose condition, or step, then
  read one only PHP can answer for got `501`. So did a route with such a read in what `refresh()` loads again. They are
  PHP's from the start now. A `continue` or `break` alone no longer counts as something done.
- **`sync()`, `attach()`, `detach()` and `toggle()` count as writes** when the routes are chosen. A route that then read a
  row only PHP can answer for got `501` with the join rows written. It is PHP's from the start now.
- **A value an `encrypted` cast can't decrypt, in Go.** It answered `501`, or left the route to PHP. The app now raises
  PHP's `DecryptException` with PHP's message, which the app's code can catch; uncaught it answers `500`, as in Rust.
- **A stored date PHP can't parse.** PHP throws once the code asks for such a column. With `APP_TIMEZONE=UTC` the Go app
  read a date past the year 9999 and went on, and both apps did so with one before the year 1 on PostgreSQL. They
  stop there now, and PHP answers. PostgreSQL's `infinity` gave `500` in Go without asking PHP; it goes to PHP too.
- **The year 0 on SQLite, in Go.** PHP parses `0000-03-15 01:02:03`, and so did the Rust app. The Go app reads it now too.
- **"May still answer 501" in the report.** `may_answer_501` had only routes with a session. It left out the others that
  can stop at a stored value, such as a far date, where the app sends PHP no request. They are counted now.
- **A lost `400` in Rust.** When the check before PHP refuses a request with a body, a `GET` with one say, a client still
  sending could see its connection break and never get the answer. The rest of the body is read first now, up to
  the size an accepted body may have and for two seconds at most. In Go this didn't happen.
- **A model with `$refreshes` stays in PHP.** Since Laravel 13.33 Eloquent reads the columns it names again after every save.
  The generated code didn't, so an answer could show their old values. `#[Refreshes]` already kept a model in PHP.
- **A Go app with no route left to PHP didn't compile** (`undefined: php.SavedSum`, `undefined: php.IntPassed`) when its
  code had an integer sum whose overflow is an error in PHP. It happened where the app answers every route itself, all of
  them with its own session, and with facts that don't have the router's order. The Rust app didn't have this.

## 0.1.0-beta.2 (2026-12-29)

PHP now answers what the generated app can't, and every request that goes to PHP is checked first. You can put
Laravel Rust, Laravel Go or both in front of the same PHP app.

### Upgrading from 0.1.0-beta.1

- **On SQLite, 0.1.0-beta.1 can log your PHP app's visitors out.** A Rust app of 0.1.0-beta.1 that reads
  `SESSION_DRIVER=database` from PHP's `.env`, and whose `web` routes keep a session of its own, writes to PHP's
  `sessions` table. When it cleans up expired sessions, on about 2 requests in 100, it deletes PHP's valid ones too: in our test
  one clean-up took 2 of 2. On PostgreSQL and MySQL nothing was deleted, but those pages answered `500`, in the Rust
  and the Go app. `cache:clear` empties PHP's `cache` table on all three, and `cache:prune` took a valid row on SQLite (Rust
  and Go) and MySQL (Rust). Until you upgrade, give the generated app `SESSION_DRIVER=file` and don't run these two commands.
- **Never run `migrate:fresh` from a generated app on the database PHP uses.** It drops every table, PHP's too, and
  `--force` skips its question. An app that 0.1.0-beta.1 generated does this without a word, until you generate it
  again. This version's apps refuse it where `migrations` has PHP's rows.
  [What they can't tell](docs/generate.md#the-base-migration).
- **Empty the Go app's queue first.** Its jobs move to tables and Redis keys of their own (`cognate_go_jobs`
  instead of `cognate_jobs`). Before you replace the 0.1.0-beta.1 Go app, stop sending jobs, let its worker
  empty the queue, and retry or drop its failed jobs. The new version doesn't run what is left; its
  `migrate --force` says how many jobs are left, only the first time, when it makes the new tables. It counts every row
  of the old tables, so a Rust app's waiting and failed jobs too. A Rust app's queue stays as it is.
- **Upgrade the PHP package first,** then the Rust and Go apps. A generated app now names the PHP route a request
  is for, and the older package accepts only path prefixes, so it refuses those requests.
- **Collect the facts and generate again.** Facts collected by an older version have no list of the routes that
  take files, raw bodies or headers of their own, and don't say which routes take the session's lock (`->block()`,
  `session.block`). Such a route stays with PHP only with new facts. What [Fixed](#fixed) says is in 0.1.0-beta.1 is in
  the apps it generated, and stays there until you generate again.
- **Then upgrade the connector and its table together.** Compile the table with `connector-table` from the new facts
  and the newly generated apps, and sign it again. From the old ones the command makes a table too, without an error,
  but the connector's new check before PHP isn't in it. The connector of 0.1.0-beta.1 refuses a table compiled by
  this version, and says the table has an unknown field.
- **Merge the new `cognate-bridge.php`** into the PHP app's `config/cognate-bridge.php`. It lists the
  routes PHP answers (`forward.routes`) and what they read (`forward.policy`). With one generated app it is that app's
  `cognate/php/cognate-bridge.php`. With two, take the one `connector-table` writes beside `routes.json`: it has what
  both need. [Where each is](docs/getting-started.md#4-phps-settings).
- **Run `<app> migrate --force` before you start each app.** It leaves PHP's tables as they are and makes the app's own: for a
  `database` queue, and now with `SESSION_DRIVER=database` or `CACHE_STORE=database` for its sessions and its cache too. Without
  them the app doesn't start, or its `queue:work` doesn't. If you wrote the base migration's row into `migrations` by
  hand for 0.1.0-beta.1, leave it there. Visitors who logged in through a generated app with sessions of its own in the database log in again.
- **Custom request headers.** A forwarded request keeps only the headers a browser, Livewire and Inertia send. If
  your PHP code reads another one, run `cognate-facts` and generate again, or name it in
  `COGNATE_BRIDGE_FORWARD_HEADERS` on both sides.
- **JSON and forms over 2 MiB** that are forwarded get `413`. List the route in `COGNATE_BRIDGE_FORWARD_RAW`, or
  raise `COGNATE_BRIDGE_FORWARD_FORM_MAX_BODY`.
- **`GET` and `HEAD` with a body** that are forwarded get `400`. Some search clients send JSON with a `GET`. Let them
  send a `POST`, or put the values in the query. `COGNATE_BRIDGE_FORWARD_RAW` doesn't allow it. Only
  `COGNATE_BRIDGE_FORWARD_GUARD=false` on both sides does, and that turns off the new checks for every route.
- **Uploads and raw bodies** on an app without a list keep passing, and the log says so.
- **Your own tests of the Rust app:** with an `https://` `APP_URL`, a test of a route PHP answers gets `400`. In
  that test, trust `127.0.0.1` as a proxy and send `X-Forwarded-Proto: https`.
  [Why](docs/php-request-guard.md#order-of-checks).
- **`config/cognate-bridge.php`:** a variable can start to count now, where your file has the section it belongs to but not
  its key. For example, a `forward` without `prefixes` now takes them from `COGNATE_BRIDGE_FORWARD`. Unset the
  ones you don't want.
- **The old behaviour,** `501` for what isn't translated: generate with `--untranslated=501`. An app that uses
  the bridge for nothing else also answers `501` when it has no `COGNATE_BRIDGE_URL`. One generated with
  `--session php` needs the address and doesn't start without it, also with `--untranslated=501`.

### Added

- **Routes left to PHP.** A route that isn't translated in full, or whose code may answer `501` to some request, is
  PHP's from the start. `--untranslated <php|501>` chooses, and `routes.php` in the report lists the routes.
  [How it works](docs/generate.md#routes-left-to-php).
- **Routes with the session's lock stay PHP's.** `->block()` on a route, or `session.block`, runs one visitor's
  requests one after the other in PHP; the generated apps take no lock. Collect the facts again for it.
- **Input only PHP can judge.** A translated route looks at its input before its code runs, and PHP gets the
  requests the code would stop at: an id like `0x1F`, a text that is no case of the enum, a password over 72 bytes.
  Behind the connector too: the app sends such a request back, and the connector
  gives it to PHP.
- **Code that stops hands over to PHP.** Where translated code meets a value only PHP has the answer for, and the request
  did nothing up to there, PHP answers it from the start. Rows written
  in a transaction are rolled back first. [What counts](docs/generate.md#routes-left-to-php). Such a page
  asks PHP twice for its session only when PHP would miss a flash, or the page before it, without that.
- **The check before PHP.** Rust, Go and the connector check the path, headers, sizes, JSON, forms and uploads of
  a request before they forward it, and PHP checks it again. It narrows the attack surface that reaches PHP. It
  doesn't replace the app's validation and authorization. [What passes](docs/bridge.md#the-check-before-php).
- **Its list comes from your code.** `cognate-facts` finds the routes that take files or a raw body, and the headers
  they read. The list is built into the generated apps, PHP's configuration and the connector's signed table.
- **Rust, Go or both in front.** `cargo cognate connector-table` takes `--generated` twice. The routes are shared
  out one by one, and PHP answers the rest. It also writes what both apps need in PHP's settings as one
  `cognate-bridge.php`. [The three layouts](docs/connector.md#the-three-layouts).
- **The PHP version.** `--php=8.4` says which PHP your app runs. Where the versions your `composer.json` admits
  round, convert or trim a value differently, the generated code then does what that one does, and the route is the
  app's. PHP answers it until it confirms its version.
- **Brotli and Zstandard in the Go app.** A response in `br` or `zstd` that Laravel's HTTP client gets is decoded.
  It answered `501` before.
- **Forwarding one route.** An app can forward a single route by its ID, without opening a path prefix:
  `ForwardRoute::Named` in Rust, `Client.AnswerRoute` in Go.

### Changed

- `cognate-facts` no longer writes a path computed from its throwaway `APP_KEY`. Livewire's paths have a
  placeholder, and each running app computes the real value, so the same app gives the same facts and files.
- A refused forwarded request gets an empty `400`, `405`, `413`, `415` or `501`. The log names the rule and the route, never a
  value the client sent.
- A request for PHP with a method no PHP route has gets `405`. One with a host that isn't a host name, a path that isn't
  UTF-8, a whole address in the request line (in Rust, one the Host header doesn't repeat), or two of a header that has one value, such as `Authorization`, gets `400`.
  One with another `Transfer-Encoding` than `chunked` gets `501`. Rust, Go and PHP decide the same, also for multipart
  bodies: a file or field name with a NUL or bytes that aren't UTF-8, and a part with more than 16 KiB of headers, get
  `400`. [The rules](docs/php-request-guard.md#body-decisions).
- A body is read and checked whole before it goes to PHP. A multipart form waits in a temporary file.
- An app that leaves routes to PHP checks at its start what only the environment decides, and doesn't start without
  it: a database connection that a setting names, and the queue its jobs go to, with its tables. The error names the
  setting. Run `migrate` first.
- The PHP package fills in what your `config/cognate-bridge.php` leaves out at every level, not only the first. Before,
  a file with some keys of `forward` lost the others and their variables. What your file sets stays as it is, and a list isn't
  mixed with the package's.
- When PHP answers some of the routes with a session, the generated app uses PHP's session, as with `--session php`.

### Fixed

- **`migrate` on the database PHP uses.** An app with a `database` queue needs tables of its own there, but the
  base migration stopped at PHP's tables, and the way around was a row written into `migrations` by hand.
  `<app> migrate --force` now leaves the tables it finds as they are and adds only the app's own. With a part of
  them there it stops and creates nothing. An app that can't start without its queue's tables names the
  command. [How it works](docs/generate.md#the-base-migration).
- **A Rust and a Go app on one database took each other's jobs.** Both kept their queue in `cognate_jobs`, or
  under the same Redis keys, and neither can run the other's jobs: a job could fail or wait in the wrong
  worker. The Go app now has names of its own for its tables, its migration, its Redis keys and its cache, also when both read the
  same `COGNATE_QUEUE_PREFIX`. This is in 0.1.0-beta.1. [The tables](docs/generate.md#the-database-queue).
- **The app's own sessions and cache in PHP's tables.** With PHP's `.env` as it is (`SESSION_DRIVER=database`,
  `CACHE_STORE=database`, as in a new Laravel application) the generated Rust and Go apps used PHP's `sessions`, `cache`
  and `cache_locks`, in a format of their own. They now have tables of their own, and with PHP's session on the `web`
  routes they store none. PHP values without a driver there (`file` for the cache, `memcached`, `dynamodb`)
  no longer stop the start, and neither does a new application's `LOG_CHANNEL=stack`. [How it works](docs/generate.md#the-apps-own-sessions-and-cache).
- **`queue:clear` and `queue:flush` in an app without jobs of its own** worked on PHP's `jobs` and `failed_jobs`. The
  generated app has none of PHP's queue connections now. This is in 0.1.0-beta.1.
- **A queued job with `$tries = 0`** (no limit in PHP) ran once and then counted as failed in the Rust app, and in the Go
  app an application with no other job didn't compile. The routes that send such a job stay with PHP.
- **`cache:clear` in Redis** emptied the whole Redis database, PHP's keys too. The generated app now refuses it.
- **`migrate:fresh` on the database PHP uses** dropped every table, PHP's too. The generated app now refuses it
  where `migrations` has PHP's rows. This is in 0.1.0-beta.1: [don't run it there](#upgrading-from-010-beta1).
- **Uploads over 2 MiB to a package PHP answers** (Livewire's file uploads, for one) got `400` from the Rust app.
  They now reach PHP up to `COGNATE_BRIDGE_FORWARD_MAX_BODY` (64 MiB), as they do from the Go app.
  Laravel Rust's own route timeout no longer applies to these routes either: `COGNATE_BRIDGE_TIMEOUT` does.
  This is in 0.1.0-beta.1.
- **A number or `true` in a JSON body passed for text.** Where a handler or a middleware kept
  `$request->input('key')`, `$request->key` or `$request['key']` in a variable, gave it to a `?string` parameter
  or compared it with `===`, the generated Rust and Go apps read a JSON `7` as `"7"`. With `strict_types` PHP
  answers `500` there and writes nothing; the app answered `200` and wrote its rows. The app now stops at such a
  value before it uses it: PHP answers the request, or `501` without a bridge. Fields that a `string` rule had
  checked, forms and query strings were never affected. This is in 0.1.0-beta.1: generate your app again with
  this version. Your PHP code doesn't change.
- **An array as the signature of a served file's URL** (`/storage/a.txt?signature[]=x`) got `500` from the Go app,
  where PHP answers `404` (`403` outside production). Both apps now follow the rules of your app's Laravel for an
  array in `signature` and `expires`: these changed in Laravel 13.7. This is in 0.1.0-beta.1.
- **A form whose body arrived late could end in `502`.** Behind the connector, a page or form that had to go to PHP
  (for a flash PHP left, or input the app can't read) was sent back before the app had read the body. The Rust app
  then closed the connection, and the connector could lose the answer. Both apps now read the body first, up to
  `COGNATE_BRIDGE_FORWARD_MAX_BODY`. This is in 0.1.0-beta.1 for a form sent to a route that shows flash data,
  while PHP had some waiting for that visitor.
- **An app that only gives the session a new ID didn't build.** Where translated code called
  `$request->session()->regenerate()` or `migrate()`, and none named a key of PHP's session, the generated
  code used a type that wasn't generated. This is in 0.1.0-beta.1.
- `Model::find()` of a list, from a signed token's claim for one, found nothing where PHP finds a collection. It
  stops now too.
- **`getMessage()` in a catch gave a driver's text (Rust).** Where a `catch` took an error of the database, Redis
  or HTTP client that has no PHP class here, `$e->getMessage()` was the Rust driver's text. PHP's text isn't
  known, so the app stops there now, as the Go app did. This is in 0.1.0-beta.1.
- **A number past a float's range in a JSON column (Go).** PHP reads `1e999` as INF. The Go app read the whole
  column as null, and now has INF. This is in 0.1.0-beta.1.
- **A job whose `handle()` ends in a `throw` (Rust)** gave the compiler warning "unreachable expression". A build
  that treats warnings as errors stopped there. This is in 0.1.0-beta.1.
- **JSON columns nested deeper than 128 levels (Rust)** answered `501`. They are read up to PHP's 511 levels, and
  a deeper one is null, as in PHP. A number past a float's range stops only code that uses the column.

## 0.1.0-beta.1 (2026-12-28)

The first release: the bridge, `cognate-facts`, `cargo cognate audit`, `cargo cognate generate` for Laravel Rust,
`cargo cognate-go generate` for Laravel Go, the differential test, and the connector in preview.
