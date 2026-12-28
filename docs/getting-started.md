# Getting started

> **Beta (0.1.0-beta.1).** The commands are on crates.io and the PHP package is on Packagist. Run generated code
> against test data only.

Cognate has two uses. Pick one:

- **[Connect](#connect-an-app)** a Laravel PHP app to a Rust or Go service you write.
- **[Convert](#translate-the-sample-app)** a Laravel PHP app to Laravel Rust or Laravel Go.

## Requirements

| For | You need |
|---|---|
| The command-line tools | Rust 1.99 or newer |
| Reading your own app | PHP 8.3 or newer and Composer; `psql` when the app uses PostgreSQL, the MySQL 8.4 client when it uses MySQL |
| Building a generated Go app | Go 1.27 |

The app must be on Laravel 11.44.2+, 12.4.1+ or 13 for type facts. CI tests Laravel 12 and 13.

## Install

```sh
cargo install --locked cargo-cognate --version 0.1.0-beta.1      # cargo cognate
cargo install --locked cargo-cognate-go --version 0.1.0-beta.1   # cargo cognate-go

cargo cognate version
cargo cognate-go version
```

Name the version: Cargo doesn't pick a beta by itself. The sample app is in the repository, and so are
the PHP tools this page runs, so get it too:

```sh
git clone https://github.com/BRF-Tech/cognate-laravel.git
cd cognate-laravel
```

To build the commands from the checkout instead, use
`cargo install --locked --path crates/cargo-cognate` and
`cargo install --locked --path crates/cargo-cognate-go`.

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

(cd ../notes-go && go build ./...)
```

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
and `vendor/bin/cognate-diff`, run `composer require --dev brf-tech/cognate-laravel:0.1.0-beta.1` there.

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
  --out ../app-rust
```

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

Without a candidate, the second command compares PHP with itself and shows what already varies
between two runs. To judge a generated app, start it as a
[replay candidate](generate.md#replay-the-generated-app-as-a-diff-candidate) and pass its address with
`--candidate-url`. [Differential testing](diff.md) explains the whole run.

The comparison restores SQLite and PostgreSQL databases. It
[can't restore a MySQL one](diff.md#limits) yet.

## Connect an app

You can use the bridge without translating anything. Your PHP app marks the methods that may be
called, and a Laravel Rust or Laravel Go app calls them:

- **The PHP app:** `composer require brf-tech/cognate-laravel:0.1.0-beta.1`, then the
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
