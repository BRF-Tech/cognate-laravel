# Cognate for Laravel

**Put Rust, Go or both in front of your Laravel PHP app, and run them as one site.** Requests reach Rust or Go before they reach PHP. The routes that Rust or Go owns are answered there; the rest are checked and passed on. Your PHP app keeps running behind them, with its packages and its login.

Cognate works with [Laravel Rust](https://github.com/laravel/rust-framework) and [Laravel Go](https://laravel.com/go/docs).

[Website](https://cognate.brf.sh) · [Documentation](https://cognate.brf.sh/docs/) · [Release notes](https://github.com/BRF-Tech/cognate-laravel/releases/tag/v0.1.0-beta.4) · [crates.io](https://crates.io/crates/cargo-cognate/0.1.0-beta.4) · [Packagist](https://packagist.org/packages/brf-tech/cognate-laravel) · [Go module](https://pkg.go.dev/github.com/brf-tech/cognate-laravel/go@v0.1.0-beta.4/bridge)

> **Status: beta (0.1.0-beta.4).** PHP has to keep running: it answers every route that Rust or Go doesn't, and in the two real applications we tested that was most of them. Run generated code against test data, and compare every route with PHP before you rely on it.

## What stands in front

You choose:

| In front | Who answers |
|---|---|
| Laravel Rust | The Rust app its translated routes, PHP the rest |
| Laravel Go | The Go app its translated routes, PHP the rest |
| [The connector](https://cognate.brf.sh/docs/connector#the-three-layouts), with both | Each route goes to the app that translated it, or to PHP |

- **Nothing has to be rewritten first.** A route that isn't translated goes to PHP by itself. Filament, Livewire and Horizon pages stay in PHP.
- **Visitors see one site.** Where PHP answers some of the pages, the login, the CSRF token and flash messages are PHP's in every layout.
- **Requests are checked before they reach PHP.** Malformed paths and bodies, oversized forms, unknown headers and uploads to routes you didn't list stop in front. This narrows the attack surface that reaches PHP. It doesn't replace the app's own validation and authorization, and [it has limits](https://cognate.brf.sh/docs/bridge#the-check-before-php).
- **`php artisan down` closes all of them,** when the Rust and Go apps [can see its file](https://cognate.brf.sh/docs/getting-started#maintenance).

[Run the apps together](https://cognate.brf.sh/docs/getting-started#run-the-apps-together) has every command, for all three layouts.

## Two ways to use it

Cognate is for teams who want to keep their Laravel PHP app and not rewrite it. The first way doesn't need the second:

| | [1. Connect](#1-connect) | [2. Convert](#2-convert) |
|---|---|---|
| **For** | A Laravel PHP app next to a Rust or Go service you write | A Laravel PHP app you want to put Rust or Go in front of, route by route |
| **You get** | Signed calls to PHP packages, the user logged in to PHP, tenants, forwarded routes | A Laravel Rust or Laravel Go app to put in front, and a report of what was translated and what wasn't |
| **Start with** | [The bridge](https://cognate.brf.sh/docs/bridge) | [Getting started](https://cognate.brf.sh/docs/getting-started) |

## Install

**The commands** need Rust 1.99 or newer:

```sh
cargo install --locked cargo-cognate --version 0.1.0-beta.4      # cargo cognate
cargo install --locked cargo-cognate-go --version 0.1.0-beta.4   # cargo cognate-go, for Laravel Go
```

**The PHP package** needs PHP 8.3 or newer. It has the bridge's PHP side and the tools that read your app. Add `--dev` if you only want the tools:

```sh
composer require brf-tech/cognate-laravel:0.1.0-beta.4
```

**The bridge's client for a Go service** needs Go 1.27 or newer. In a Rust service, the crate is `cognate = "=0.1.0-beta.4"`:

```sh
go get github.com/brf-tech/cognate-laravel/go/bridge@v0.1.0-beta.4
```

**The connector**, which shares the routes out between PHP and the generated apps, needs Go 1.27 or newer:

```sh
go install github.com/brf-tech/cognate-laravel/go/cmd/cognate-connector@v0.1.0-beta.4
```

Name the version each time: neither Cargo nor Composer picks a beta by itself. [Getting started](https://cognate.brf.sh/docs/getting-started) translates a small sample app, with no PHP needed, and then your own.

## 1. Connect

The PHP app runs as its own process. A Rust or Go app sends it signed requests over a Unix socket or a private network.

- **Use Composer packages from Rust and Go.** Only PHP methods marked `#[Expose]` can be called. CI runs [common packages](https://cognate.brf.sh/docs/bridge#the-package-matrix) from Rust end to end, medialibrary, Excel and permission among them.
- **Keep PHP's login.** The other app asks PHP who is logged in, and calls can run as that user, so gates and policies decide in PHP.
- **Forward whole routes.** Filament, Livewire and Horizon pages go to PHP with their sessions and CSRF checks.
- **Follow the tenant.** Calls and forwarded requests run in the stancl/tenancy tenant PHP resolves.
- **Call Go packages from PHP and Rust**, through a [Go package host](https://cognate.brf.sh/docs/bridge-peers#the-go-package-host).

[The bridge](https://cognate.brf.sh/docs/bridge) has the setup, the security model and [measurements](https://cognate.brf.sh/docs/bridge#performance). The [connector](https://cognate.brf.sh/docs/connector) is one routing layer in front of every app, in preview.

## 2. Convert

> **Don't expect a whole app to move today.** We tested two real applications with 140 routes together, on PostgreSQL, generated for PHP 8.4 (`--php=8.4`). The generated app answers 19 of them, and in the cases we asked, all 19 gave PHP's answer on Laravel Rust and on Laravel Go. PHP answers the other 121, so it has to keep running: 110 are package pages such as Filament, Horizon and Livewire, 10 are translated but could stop after they have written something, and 1 is translated only in part. In one of the two apps, only Laravel's own three routes are translated. On MySQL 8.4 we ran a copy of the larger one, adapted for it, with 0.1.0-beta.2: the 15 routes its app answered gave PHP's answer. The other one wasn't tried there. 0.1.0-beta.2 answered 18. In a sample blog app with 56 routes, on SQLite, PostgreSQL and MySQL 8.4 alike, the generated app answers 50 itself, with PHP's answer in the cases we asked. PHP answers the other 6: login, registration, logout, deleting the account, creating a post with an image, and setting a post's tags, which could stop after the tags are written. [Connect](#1-connect) doesn't depend on any of this.

The generator translates by rules. No LLM is involved.

1. **Collect facts.** `cognate-facts` reads types, routes and models from a copy of the PHP app. Run it again before
   every generation: `generate` stops when the app has changed since, and names the files.
2. **Audit.** `cargo cognate audit` reports what needs care and how each Composer package maps.
3. **Generate.** `cargo cognate generate` writes a Laravel Rust app. `cargo cognate-go generate` writes a Laravel Go app from the same facts. Say which PHP your app runs, such as `--php=8.4`: without it, code whose result depends on the PHP version stays in PHP.
4. **Compare.** `cargo cognate diff` replays recorded requests on PHP and on the generated app. It compares status, headers, bodies and database changes.

**A route that is translated in full runs in Rust or Go. The rest stay in PHP.** The generator doesn't guess: when it can't translate a route, the generated app sends its requests to the PHP app, and the report says why, with the file and line. An app that has to run without PHP is generated with `--untranslated=501`, and answers `501 Not Implemented` on those routes.

To run it, generate the apps, write and sign the routing table, give every app the same `APP_KEY`, and start PHP, the generated apps and the connector behind your web server. [What is translated](https://cognate.brf.sh/docs/coverage) goes feature by feature. The limits to know first:

- Go covers less than Rust today.
- A translated route can still answer `501`: when it meets a value only PHP can handle after it wrote something, or in an app that keeps a session of its own. [The rules](https://cognate.brf.sh/docs/generate#routes-left-to-php) say when, and the report names the routes it knows of.
- The databases are SQLite, PostgreSQL and MySQL 8.4. `cargo cognate diff` can't restore a MySQL database, so it doesn't prove a route there.
- Queries without a model (`DB::table()`), queries on a second connection, `throttle` routes and most cache calls aren't translated.
- Feature tests, notifications, mail and queued event listeners aren't generated.

To see a result without running anything, compare [a PHP controller](https://github.com/BRF-Tech/cognate-laravel/blob/main/crates/cognate-gen/tests/fixtures/translate-app/app/app/Http/Controllers/PostController.php) with the [Rust](https://github.com/BRF-Tech/cognate-laravel/blob/main/crates/cognate-gen/tests/golden/translate-app/src/http/handlers/post_controller.rs) and [Go](https://github.com/BRF-Tech/cognate-laravel/blob/main/crates/cognate-go-gen/tests/golden/translate-app/handlers/post_controller.go) written from it.

## Roadmap

| Phase | What | State |
|---|---|---|
| 0 | Compatibility kit | Available |
| 1 | Auditor | Preview |
| 2 | Bridge and connector | Preview, both |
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
