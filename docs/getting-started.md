# Getting started

> **Beta (0.1.0-beta.4).** The commands are on crates.io and the PHP package is on Packagist. Run generated code
> against test data only.

Cognate has two uses. Pick one:

- **[Connect](#connect-an-app)** a Laravel PHP app to a Rust or Go service you write.
- **[Convert](#translate-the-sample-app)** a Laravel PHP app to Laravel Rust or Laravel Go.

## Requirements

| For | You need |
|---|---|
| The command-line tools | Rust 1.99 or newer |
| Reading your own app | PHP 8.3 or newer and Composer; `psql` when the app uses PostgreSQL, the MySQL 8.4 client when it uses MySQL |
| Building a generated Go app, and the connector | Go 1.27 |

The app must be on Laravel 11.44.2+, 12.4.1+ or 13 for type facts. CI tests Laravel 12 and 13.

## Install

```sh
cargo install --locked cargo-cognate --version 0.1.0-beta.4      # cargo cognate
cargo install --locked cargo-cognate-go --version 0.1.0-beta.4   # cargo cognate-go

cargo cognate version
cargo cognate-go version
```

To [run the apps together](#run-the-apps-together) you also need the connector. `go install` puts it in
`$(go env GOPATH)/bin`, which must be on your `PATH`:

```sh
go install github.com/brf-tech/cognate-laravel/go/cmd/cognate-connector@v0.1.0-beta.4
cognate-connector version
```

Name the version: Cargo doesn't pick a beta by itself. The sample app is in the repository, and so are
the PHP tools this page runs, so get it too:

```sh
git clone https://github.com/BRF-Tech/cognate-laravel.git
cd cognate-laravel
```

To build the commands from the checkout instead, use
`cargo install --locked --path crates/cargo-cognate` and
`cargo install --locked --path crates/cargo-cognate-go`, and `go install ./cmd/cognate-connector` in `go/`.

## Translate the sample app

The repository has small Laravel apps with their facts and database schema already collected, so this
step needs no PHP. Run it from the repository's root.

To Laravel Rust:

```sh
cargo cognate generate php/tests/fixtures/diff-app \
  --php-facts crates/cognate-gen/tests/fixtures/diff-app/php-facts.json \
  --schema crates/cognate-gen/tests/fixtures/diff-app/schema.json \
  --out ../notes-rust

(cd ../notes-rust && cargo check)
```

To Laravel Go:

```sh
cargo cognate-go generate php/tests/fixtures/diff-app \
  --php-facts crates/cognate-gen/tests/fixtures/diff-app/php-facts.json \
  --schema crates/cognate-gen/tests/fixtures/diff-app/schema.json \
  --out ../notes-go

(cd ../notes-go && go mod download github.com/brf-tech/cognate-laravel/go && go build ./...)
```

Both commands warn that these facts are from a version that didn't write down which files it read. That is so for the
sample only: its facts are kept as they are for the repository's tests, without the few routes added to the app since.
[Facts of your own app](#translate-your-own-app) don't give the warning.

Open the generated `NoteController` handlers next to the
[PHP controller](../php/tests/fixtures/diff-app/app/Http/Controllers/NoteController.php). `index` is
translated in full. `destroy` isn't: its write, on a polymorphic relation, isn't translated yet. The code finds
the note and stops with `501` before that write. With PHP connected no request gets there, because
[PHP answers the route](generate.md#routes-left-to-php).

The repository keeps the output of `--untranslated=501`, with another package name:
[Rust](../crates/cognate-gen/tests/golden/diff-app), [Go](../crates/cognate-go-gen/tests/golden/diff-app).

## Read the report

`cognate/report.json` in the output says what happened to every route, model, handler and service.
Read it before the code.

| Status | Meaning |
|---|---|
| `generated` | Translated in full. Still a candidate until the comparison with PHP passes. |
| `forwarded` | PHP answers this route: the generated app sends the request on. Nothing of it is translated. |
| `partial` | Something is missing or behaves differently. `reasons` and `gaps` name it, with file and line. |
| `kept-in-PHP` | Not generated. The unit has no counterpart in the target. |
| `needs_decision` | The code can't prove the answer, such as who may submit a form. It denies until you decide. |

`cognate/review.json`, when there is one, lists the decisions with a proposed answer. See
[Proved, reviewed, decided](generate.md#proved-reviewed-decided).

## Translate your own app

Expect many routes of an ordinary app to answer `501` without PHP today. With the bridge, PHP
[answers them](generate.md#routes-left-to-php):
[what works, and what answers 501](coverage.md).

Your app is only read. The facts command copies it to a work directory and runs everything there.
These steps run the PHP tools from the checkout. To have them in the app as `vendor/bin/cognate-facts`
and `vendor/bin/cognate-diff`, run `composer require --dev brf-tech/cognate-laravel:0.1.0-beta.4` there.

```sh
# 1. Types, routes and models. PHP only.
php php/bin/cognate-facts /path/to/app --out php-facts.json

# 2. What needs care, and how each Composer package maps.
cargo cognate audit /path/to/app --php-facts php-facts.json --out audit

# 3. Write the app. The schema comes from a database your migrations have run on.
cargo cognate generate /path/to/app \
  --php-facts php-facts.json \
  --audit audit/audit.json \
  --database sqlite:/path/to/database.sqlite \
  --php=8.4 \
  --out ../app-rust
```

`--php` is the version your PHP app runs. Without it, a route whose result depends on the PHP version stays in PHP,
when composer.json admits several versions ([why](generate.md#routes-left-to-php)).

For PostgreSQL, use `--database pgsql:<name>`, and for MySQL 8.4 `--database mysql:<name>`. Set
`DB_HOST`, `DB_PORT`, `DB_USERNAME` and `DB_PASSWORD` in the environment. MySQL has
[limits of its own](generate.md#mysql-84-base-migrations), and some
[connection settings](generate.md#mysql-connection-settings) must be written out.

For Laravel Go, run step 3 with `cargo cognate-go generate`. The options are the same, except that
`--cognate-go-path <path to go/>` replaces `--cognate-path`, and `--all-gaps` lists every gap of a
body. Go covers fewer constructs than Rust today: see
[what it doesn't render yet](go.md#what-the-laravel-go-target-doesnt-render-yet).

An app that uses the bridge takes Cognate's library at the command's own version. A Go app then needs one more
command before its first build: `go mod download github.com/brf-tech/cognate-laravel/go`. To use the
checkout's copy instead, give `--cognate-path <path to crates/cognate>`, or `--cognate-go-path <path to go/>`
for Go.

These files describe private code. Don't commit them to a public repository.

## Compare it with PHP

A generated handler counts once it answers like PHP. The comparison records the requests your own
feature tests make, then replays each one from the same database state:

```sh
php php/bin/cognate-diff record /path/to/app --work-dir /tmp/diff-work
cargo cognate diff /tmp/diff-work/recording
```

The tests run on an empty SQLite database unless your `phpunit.xml` or `--test-env` names another one. **That must be a
throwaway database:** tests with `RefreshDatabase` drop every table in it. For PostgreSQL, name it for both commands:

```sh
php php/bin/cognate-diff record /path/to/app --work-dir /tmp/diff-work \
  --test-env DB_CONNECTION=pgsql --test-env DB_HOST=127.0.0.1 --test-env DB_DATABASE=app_test \
  --test-env DB_USERNAME=postgres --test-env DB_PASSWORD=secret
cargo cognate diff /tmp/diff-work/recording \
  --env DB_HOST=127.0.0.1 --env DB_USERNAME=postgres --env DB_PASSWORD=secret
```

First look at what `record` says about the tests. It ends with exit code `0` even when some of them failed, and a
recording made on the wrong database is full of `500`s that then "match". `The test suite exited with 1` in its output, and
`tests.exit` in the recording's `manifest.json`, tell you.

Without a candidate, the second command compares PHP with itself and shows what already varies
between two runs. To judge a generated app, start it as a
[replay candidate](generate.md#replay-the-generated-app-as-a-diff-candidate) and pass its address with
`--candidate-url`. [Differential testing](diff.md) explains the whole run.

The comparison restores SQLite and PostgreSQL databases. It
[can't restore a MySQL one](diff.md#limits) yet.

## Run the apps together

PHP, the generated apps and [the connector](connector.md) run side by side. The connector sends each request to the
app that owns its route. These steps run all of them on one machine, with a small sample app that has a login:

```
browser ─▶ web server :8080 ─▶ connector :8100 ─┬─▶ PHP  :8000
                                                ├─▶ Rust :8001
                                                └─▶ Go   :8002
```

With only one generated app, skip what is marked with the other's name. That app can also stand in front
[without the connector](#one-app-without-the-connector). [Install](#install) the three commands first.
Every block runs in the directory `demo`, which the first one creates next to the checkout.

### 1. The PHP app

Take the sample app or your own, not both.

#### The sample, a new app

```sh
mkdir demo && cp -R cognate-laravel/php/tests/fixtures/lodge-app demo/app && cd demo
mkdir -p app/storage/app app/storage/logs app/storage/framework/cache/data app/storage/framework/sessions app/storage/framework/views

cat > app/.env <<'EOF'
APP_NAME=Lodge
APP_ENV=local
APP_DEBUG=true
APP_KEY=
APP_URL=http://localhost:8080
DB_CONNECTION=sqlite
SESSION_DRIVER=database
CACHE_STORE=file
EOF

touch app/database/database.sqlite
(cd app && composer require brf-tech/cognate-laravel:0.1.0-beta.4)
grep -q '^APP_KEY=.' app/.env || (cd app && php artisan key:generate)
(cd app && php artisan migrate --force)
```

The `.env` above has an empty `APP_KEY`, so `key:generate` fills it. The line makes a key only when there is none.

#### Your own app

> **Keep your `APP_KEY`. Run `php artisan key:generate` only when `APP_KEY` is empty.** It replaces a key that is there, and the app
> then can't read its encrypted columns, cookies and sessions any more. Keep your `.env` too: none of the block above is for your app.

```sh
mkdir demo && cp -R /path/to/app demo/app && cd demo
(cd app && composer require brf-tech/cognate-laravel:0.1.0-beta.4)
```

The copy has your `.env`, so it uses the same database, Redis and mail as the original. Before you go on, change `app/.env` to a test
database that your migrations have run on, and to services for tests. Leave `APP_KEY` as it is.

#### Then, for both

The steps below give the other apps PHP's key. This reads it and changes nothing. Use the same terminal up to step 5:

```sh
key="$(grep '^APP_KEY=' app/.env | cut -d= -f2- | tr -d '"\r')"
```

The package isn't a `--dev` one here: PHP needs it to answer the other apps.

### 2. Facts, then the generated apps

> **Run `cognate-facts` again before every `generate`, and again before `connector-table`.** Routes, their middleware
> and the models' tables come from `php-facts.json`, not from the source. When a route, middleware, a model or a package
> has changed since, both commands stop and name the files. Collect the facts, generate and deploy again. Facts that
> 0.1.0-beta.2 collected can't be checked: from those the generated app goes on answering a route that got `auth` since
> **without a login**, and the command only warns that it can't tell.

```sh
php app/vendor/bin/cognate-facts app --out php-facts.json
cargo cognate audit app --php-facts php-facts.json --out audit
```

Rust:

```sh
cargo cognate generate app --php-facts php-facts.json --audit audit/audit.json \
  --database sqlite:app/database/database.sqlite \
  --session php --php=8.4 --name app-rust --out app-rust
(cd app-rust && cargo build --release)
```

Go:

```sh
cargo cognate-go generate app --php-facts php-facts.json --audit audit/audit.json \
  --database sqlite:app/database/database.sqlite \
  --session php --php=8.4 --name app-go --out app-go
(cd app-go && go mod download github.com/brf-tech/cognate-laravel/go && go build -o app-go .)
```

Your own app on PostgreSQL or MySQL: write `--database pgsql:<name>` or `--database mysql:<name>`, and put `DB_HOST=... DB_PORT=...
DB_USERNAME=... DB_PASSWORD=...` in front of the command. Don't `export` them: the apps you start from
this terminal would take them over their `.env`.

`--php` is the version `php -v` shows for the PHP app. `--session php` keeps the login, the forms' token and flash messages in PHP, so every app sees them.

**When the command says `review`,** it couldn't prove from the code who may send a form, and an app that owns such a
route answers `403` until you decide. Read `cognate/review.json` in the generated app. This writes its proposals to a file:

```sh
php -r 'echo json_encode(json_decode(file_get_contents($argv[1]))->decisions, JSON_PRETTY_PRINT);' "$(ls app-*/cognate/review.json | head -n 1)" > decisions.json
```

Check each `answer`. The proposal is `authenticated` or a middleware, so change it to `anyone` for a form that guests send. Put your name in `by`.
Then run the `generate` command again with `--decisions decisions.json`, and build again. In the sample app the question is about
`POST /login`, which stays in PHP, so you can go on without an answer. [Decisions](generate.md#decisions---decisions) has the details.

### 3. The routing table

Run the one for your layout. The order of `--generated` decides who gets a route that both apps translated: the first one.
A route only one of them translated goes to that one, and the rest to PHP. A placement file changes that for the
routes it names.

Rust and PHP:

```sh
cargo cognate connector-table --php-facts php-facts.json --generated app-rust --out routes.json
```

Go and PHP:

```sh
cargo cognate connector-table --php-facts php-facts.json --generated app-go --out routes.json
```

Rust, Go and PHP. The first file gives one route to Go, because Rust translated all of the sample's routes that Go did:

```sh
echo '{"format": "cognate.placement/1", "routes": {"GET|HEAD me": "go"}}' > placement.json
cargo cognate connector-table --php-facts php-facts.json --generated app-rust --generated app-go --placement placement.json --out routes.json
```

Then sign it with PHP's key. Leave out the `--app` line of an app you don't have:

```sh
mkdir -p app/cognate
APP_KEY="$key" cognate-connector table sign --in routes.json --out app/cognate/routes.signed.json \
  --app rust=http://127.0.0.1:8001 \
  --app go=http://127.0.0.1:8002 \
  --app php=http://127.0.0.1:8000
APP_KEY="$key" cognate-connector table check --table app/cognate/routes.signed.json
```

The last command says how many routes each app owns. Write and sign the table again after you generate an app again. After a
change of an address or of the key, sign it again.

### 4. PHP's settings

The commands above also wrote what PHP has to allow: the routes it answers for the other apps, session keys and
flash. With one generated app it's that app's own file. With two it's the one `connector-table` wrote beside
`routes.json`, which has what both need: neither app's own file is enough. Copy it into the PHP app, again after each `generate`.

These commands replace `config/cognate-bridge.php`. The sample has none. If your own app already has that file, don't copy: add the
new file's keys to yours.

Rust and PHP:

```sh
mkdir -p app/config && cp app-rust/cognate/php/cognate-bridge.php app/config/cognate-bridge.php
```

Go and PHP:

```sh
mkdir -p app/config && cp app-go/cognate/php/cognate-bridge.php app/config/cognate-bridge.php
```

Rust, Go and PHP:

```sh
mkdir -p app/config && cp cognate-bridge.php app/config/cognate-bridge.php
```

A setting the file doesn't have keeps the package's default and its variable. Then tell PHP where the table is. This adds two lines to
the end of `app/.env`, so run it once:

```sh
cat >> app/.env <<EOF

COGNATE_BRIDGE_CACHE_STORE=file
COGNATE_CONNECTOR_TABLE=$PWD/app/cognate/routes.signed.json
EOF
```

If your app caches its configuration, run `php artisan config:cache` in it again now.

### 5. The generated apps' settings

`APP_KEY` must be the same everywhere: the apps sign their requests to each other with it. `SESSION_COOKIE` must
not: each app needs a name of its own. `$key` is PHP's, from step 1. In a new
terminal, read it again there: with an empty key the apps can't trust each other.

These commands write a new `.env` in each generated app, for the sample's database. They don't touch PHP's. For your own app,
put your database in `DATABASE_URL`, the same one `app/.env` names:

| Database | `DATABASE_URL` |
|---|---|
| SQLite | `sqlite:///srv/demo/app/database/database.sqlite` |
| PostgreSQL | `postgres://user:password@127.0.0.1:5432/app` |
| MySQL 8.4 | `mysql://user:password@127.0.0.1:3306/app`, with nothing after the name |

Write a character such as `@`, `:`, `/` or `#` in the password percent-encoded: `@` is `%40`.

Rust:

```sh
cat > app-rust/.env <<EOF
APP_NAME=Lodge
APP_ENV=local
APP_DEBUG=false
APP_KEY=$key
APP_URL=http://localhost:8080
SESSION_COOKIE=app_rust_session
DATABASE_URL=sqlite://$PWD/app/database/database.sqlite
COGNATE_BRIDGE_URL=http://127.0.0.1:8000
TRUSTED_PROXIES=127.0.0.1
SERVER_HOST=127.0.0.1
SERVER_PORT=8001
EOF
```

Go:

```sh
cat > app-go/.env <<EOF
APP_NAME=Lodge
APP_ENV=local
APP_DEBUG=false
APP_KEY=$key
APP_URL=http://localhost:8080
SESSION_COOKIE=app_go_session
DATABASE_URL=sqlite://$PWD/app/database/database.sqlite
COGNATE_BRIDGE_URL=http://127.0.0.1:8000
TRUSTED_PROXIES=127.0.0.1
SERVER_HOST=127.0.0.1
SERVER_PORT=8002
EOF
```

`TRUSTED_PROXIES` is the connector's address. It also tells the app that it stands behind the connector.

The `.env.example` in each generated app lists the other variables it reads.

**Files on a local disk** have to be in one place for all the apps. PHP keeps them in `storage/app`, and a generated app looks in
the `storage/app` of its own directory. These commands make that a link to PHP's. Run them before the app starts for the first time.
If the app already has a `storage/app` directory, move it away first. The rest of `storage/`, such as the logs, stays each app's own.

Rust:

```sh
mkdir -p app/storage/app app-rust/storage && ln -sfn "$PWD/app/storage/app" app-rust/storage/app
```

Go:

```sh
mkdir -p app/storage/app app-go/storage && ln -sfn "$PWD/app/storage/app" app-go/storage/app
```

A disk whose files are elsewhere in the PHP app needs a link of its own, at the same path in the generated app. Disks on S3 need none.

**When PHP's cache is in the database,** the Rust app's translated `Cache::` calls
[use the same entries](generate.md#the-php-apps-cache-store-shared-v012). Give it the `CACHE_STORE`, `CACHE_PREFIX`, `DB_CACHE_CONNECTION`
and `DB_CACHE_TABLE` that `app/.env` has, and the same `APP_NAME`. With another prefix it doesn't see what PHP stored or cleared.

**The scheduler stays in PHP.** The generated apps have none. Keep the one cron entry for `php artisan schedule:run`, and don't
schedule a generated app's command beside it: it would run twice.

**When your app queues jobs,** the app that sends a job also runs it. Each generated app keeps its `database` queue in
[tables of its own](generate.md#the-database-queue) beside PHP's `jobs`: the Rust app in `cognate_jobs`, the Go app in `cognate_go_jobs`. It doesn't start without them. After PHP's migrations have run, make them. This adds tables to the database in `DATABASE_URL` and
[leaves PHP's as they are](generate.md#the-base-migration). Try it on a test database first, and never run `migrate:fresh` here: that drops PHP's tables.

```bash
(cd app-rust && ./target/release/app-rust migrate --force)
(cd app-go && ./app-go migrate --force)
```

Run it in one app at a time. It also makes the table for the framework's own cache when `CACHE_STORE=database`: `cognate_cache` for Rust, `cognate_go_cache` for
Go. PHP's `cache` table [stays PHP's](generate.md#the-apps-own-sessions-and-cache).

Then run a worker for each app beside `php artisan queue:work`; each runs only the jobs its own app sent: `./target/release/app-rust queue:work`, `./app-go queue:work`.
The sample app has no jobs, so it doesn't need this. A [`redis` queue](generate.md#the-redis-queue) needs the workers and no tables.

### 6. Start them

Give each its own terminal, in `demo`. PHP first:

```sh
(cd app && PHP_CLI_SERVER_WORKERS=4 php artisan serve --no-reload --port=8000)
```

Rust:

```sh
(cd app-rust && ./target/release/app-rust)
```

Go:

```sh
(cd app-go && ./app-go)
```

The connector. It doesn't read an `.env` file, so give it the variables:

```sh
APP_KEY="$(grep '^APP_KEY=' app/.env | cut -d= -f2- | tr -d '"\r')" \
COGNATE_CONNECTOR_LISTEN=127.0.0.1:8100 \
COGNATE_CONNECTOR_TABLE="$PWD/app/cognate/routes.signed.json" \
COGNATE_CONNECTOR_TRUSTED_PROXIES=127.0.0.1 \
COGNATE_CONNECTOR_LOG_LEVEL=debug \
  cognate-connector serve
```

`php artisan serve` is for development. On a server, run PHP with
[php-fpm or FrankenPHP on a Unix socket](bridge.md#php-side), and use that address in `table sign` and in
`COGNATE_BRIDGE_URL`. Only the web server may have a public address.

### 7. The web server

It serves the files in `public/` and gives the rest to the connector. On a public site it also does TLS. Put your own
path in place of `/srv/demo`. nginx:

```nginx
server {
    listen 8080;
    root /srv/demo/app/public;
    client_max_body_size 64m;

    location / {
        try_files $uri @connector;
    }

    location ~ \.php$ {
        try_files /none @connector;
    }

    location @connector {
        proxy_pass http://127.0.0.1:8100;
        proxy_http_version 1.1;
        proxy_set_header Host $http_host;
        proxy_set_header X-Forwarded-Host $http_host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-For $remote_addr;
    }
}
```

Or Caddy, which sets those headers itself:

```caddyfile
:8080 {
	root * /srv/demo/app/public

	@file {
		file
		not path */ *.php
	}
	handle @file {
		file_server
	}
	handle {
		reverse_proxy 127.0.0.1:8100
	}
}
```

### 8. Check who answers

```sh
curl -i http://localhost:8080/
curl -i http://localhost:8080/me
curl -i http://localhost:8080/login
```

The first and the last answer `200`. `/me` sends a guest to `/login`. The connector logs who answered, as it runs with `COGNATE_CONNECTOR_LOG_LEVEL=debug`:

```text
{..."msg":"routed","method":"GET","owner":"rust","route":"GET|HEAD /",...}
{..."msg":"routed","method":"GET","owner":"go","route":"GET|HEAD me",...}
```

A path no app translated has the owner `php`.

To compare an answer with PHP's own, ask PHP directly on port `8000`, and set `APP_DEBUG=false` in `app/.env` first. With debug on, PHP
adds the exception, its file and its trace to JSON errors, and the generated apps don't: the same `404` then has the same `message`
and another body. Keep it `false` in every app on a server. With it on, a generated app shows its framework's own debug page.

When something doesn't work:

| You see | Because |
|---|---|
| An empty `409` on every page | The app has `TRUSTED_PROXIES` and the request didn't come through the connector. |
| `502` | The app that owns the route isn't running, or `COGNATE_BRIDGE_URL` or an address in the table is wrong. |
| `403` on a form | Its question in `cognate/review.json` has no answer yet, or the form has no token. |
| The connector says `unknown field` and stops | It is older than the command that wrote the table. Install the same version. |

### One app, without the connector

With Rust or Go alone in front of PHP, the web server can send requests straight to it. It answers its own
routes and passes the others to PHP. Follow the steps above, with these differences:

- Skip step 3, and start no connector. `$key` comes from step 1.
- In step 4, leave out `COGNATE_CONNECTOR_TABLE`.
- In step 5, leave out `TRUSTED_PROXIES`. With it, the app waits for the connector and answers every other request with an
  empty `409`. Without it, the app trusts the proxies your PHP app names with `trustProxies()`. Name the web server there, so
  the app knows the visitor's address and that the page came over HTTPS.
- In step 7, use the app's port, `8001` or `8002`, in place of `8100`.
- An address like `/index.php/posts` gets `404` here, because it isn't one of the app's routes. PHP answers it, also
  behind the connector. If your site has such links, let the web server redirect them to the address without `/index.php`.

## Put it on a server

This is about the generated apps' files. [Run the apps together](#run-the-apps-together) has the settings and the web server.

**Laravel Rust** reads its views from disk while it runs. Copy `resources/` next to the program, and start it there:

```text
/srv/app/
  app-rust        target/release/<package name>
  resources/      the whole directory: views/ and errors/
  .env            or set the variables in the environment
  public/         the PHP app's, when pages use @vite or files from it
  storage/        writable, when the app keeps files, sessions or logs there;
                  storage/app is the PHP app's, by a link or a shared volume
```

```sh
cd /srv/app && ./app-rust
```

If a service manager starts it in another directory, set `APP_BASE_PATH=/srv/app` in the environment. `.env` is read only
from the directory the program starts in. When a view isn't there, the app still starts. The
page that needs it then answers `500`, and the error names the files it looked for. A missing error page is replaced by
Laravel Rust's own. So open a page with a view after each release.

**Laravel Go** has its views inside the program: `resources/` isn't needed. The rest is the same. Go looks for
`.env`, `public/` and `storage/` in the directory it starts in, or in the nearest one above it with a `go.mod`.

### Maintenance

**`php artisan down` closes the generated apps too,** where they can see the file it makes,
`storage/framework/down`. They look for it under their own directory, or where `COGNATE_DOWN_FILE` says:

```sh
COGNATE_DOWN_FILE=/srv/demo/app/storage/framework/down
```

While it is there they answer `503` with the `--retry`, `--refresh`, `--status` and `--render` of the command. Open stay
the paths that both the file and the app's own list have (`preventRequestsDuringMaintenance(except:)` and the health
route, as php-facts read them): an old file opens nothing PHP closes. Without that list, in facts of an earlier version
or where the app's middleware decides for itself, every path is closed. (An entry that is a whole URL, `https://...`, is
PHP's alone: they compare only paths.) A file they can't read closes them too. The routes left to PHP get
PHP's own answer, or `502` from the connector once its health check finds PHP closed. Without that file, on another machine or with
`APP_MAINTENANCE_DRIVER=cache`, the apps go on answering and writing: start them with the variable and make the file
yourself, or let the web server close the whole site. `php artisan up` removes the file. In the nginx `server` block:

```nginx
if (-f /srv/demo/app/storage/framework/down) {
    return 503;
}
```

In the Caddy site, before the other `handle` blocks:

```caddyfile
@down file {
	root /srv/demo/app/storage/framework
	try_files /down
}
handle @down {
	respond 503
}
```

After `php artisan up` the connector may answer `502` for PHP's routes a few seconds longer, until its next health check.

Both close the site for everybody, also for a visitor with the `--secret` of `php artisan down`; only PHP itself follows
`--secret` and `--redirect`. Their `503` has no `Retry-After` and not the page of `--render`: nginx sends a page of its own, Caddy an empty body.
Jobs aren't requests: stop the generated apps' `queue:work` too
while you change the database.

### Settings

Both programs have the settings from `config/`, the translations, the migrations and what they need of
`cognate/` built in. Don't copy the PHP app's `config/` or `lang/`. Values that `env()` reads still come from the
environment. When PHP answers some of the routes, it needs [its own settings](bridge.md#php-side).

## Connect an app

You can use the bridge without translating anything. Your PHP app marks the methods that may be
called, and a Laravel Rust or Laravel Go app calls them:

- **The PHP app:** `composer require brf-tech/cognate-laravel:0.1.0-beta.4`, then the
  [PHP side](bridge.md#php-side) of the quick start.
- **PHP and Rust:** follow the bridge's [quick start](bridge.md#quick-start).
- **Go:** see [the bridge's Go client](go.md#the-bridges-go-client).
- **A working example:** [`examples/packages`](../examples/packages) calls common Composer packages
  from Rust. It needs PHP 8.4, Composer and Rust:

```sh
(cd examples/packages/php && composer install)
bash examples/packages/e2e.sh
```

Give the two apps different session cookie names, and don't share a session store
([why](compat.md#sessions)).

## Next

- [How the generator works](generate.md), and its [limitations](generate.md#limitations)
- [The bridge's security model](bridge.md#security-model)
- [What PHP, Rust and Go can share](compat.md)
