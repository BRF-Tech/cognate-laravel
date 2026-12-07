# Example: PHP packages from Laravel Rust

A Laravel 13 app ([`php/`](php)) with
[spatie/laravel-medialibrary](https://github.com/spatie/laravel-medialibrary),
[Livewire](https://livewire.laravel.com) and [stancl/tenancy](https://tenancyforlaravel.com), and a
Laravel Rust 0.1.4 app ([`rust/`](rust)) that uses all three through the
[Cognate bridge](../../docs/bridge.md): exposed methods, a generated adapter (`adapter_call`),
forwarded routes (`http_forward`), a tenant context (`tenant_context`), calls as the logged-in
user (`acting_as`), files both ways, a queued call and signed callbacks. Both apps share a SQLite
database and an inbox directory; the tenant has a SQLite database of its own.

| | |
|---|---|
| `php/app/Bridge/MediaService.php` | `#[Expose('media')]`: `add(Post, path, collection)` and `list(Post, collection)`; `purge` is public but not exposed |
| `php/app/Bridge/DiagnosticsService.php` | calls the tests use: errors, idempotency keys, a value of every type that can cross |
| `php/app/Bridge/NotesService.php` | `#[Expose('notes')]`: a tenant's notes, which only work in the tenant's context |
| `php/app/Bridge/AccountService.php`, `php/app/Policies/PostPolicy.php` | `acting_as`: who a call runs as, and a rename only a post's author may make |
| `php/app/Bridge/FilesService.php` | an uploaded file in, `Download`s out (a string, a streamed CSV), and a callback refused from inside a call |
| `php/config/cognate-bridge.php` (`queue`, `callback`) | queued calls on the `database` queue, the Rust app's callback URL, medialibrary's conversion event as the `media.converted` callback |
| `cognate/bridge-adapters.json` | `adapter_call`: three medialibrary calls (`addMedia`, `mediaCount`, `clearCollection`) |
| `php/app/Cognate/Adapters/` | the adapter `cargo cognate bridge adapters` generates from it |
| `php/routes/web.php` (`/panel/*`), `php/app/Livewire/Counter.php` | `http_forward`: routes the PHP side owns, a Livewire component, an upload, a download, redirects |
| `php/config/tenancy.php`, `php/config/cognate-bridge.php` | stancl/tenancy (database per tenant), the forwarded prefixes and the `tenant` context |
| `rust/src/php/mod.rs` | the generated clients (`cargo cognate bridge generate`) |
| `rust/src/lib.rs` | `POST /posts/{post}/media` (writes the upload to the inbox, calls `media.add`, reads the `media` row from the database), `GET /posts/{post}/media`, `GET /me` / `GET /api/me` (`PhpUser`), `POST /posts/{post}/photos` (the generated adapter), `/tenants/{domain}/notes` (a tenant's notes), `POST /posts/{post}/title` (`acting_as`), `POST /files/{name}/inspect` and `GET /exports/{name}` (files), `POST /jobs/increment/{counter}` (a queued call), the callback routes (`cognate::callback_routes`, recorded in `rust_callbacks`, listed at `GET /callbacks/{name}`) and the forwarded routes (`cognate::forward_routes`) |
| `rust/tests/e2e.rs` | the end-to-end tests, against the running PHP app |
| `e2e.sh` | runs them against `php artisan serve` (TCP) and FrankenPHP (Unix socket), with the Rust app served on 127.0.0.1:8095 for the callbacks and a `queue:work` worker |

GD is needed for the thumbnail conversion of the `images` collection (the test that a package
event inside a forwarded request queues its callback); the other collections take text files.

The `APP_KEY` in `php/.env.example` and `php/phpunit.xml` is a **public test key**, and the
seeded user (`ada@example.com`, `example-password`) is a test account. Never reuse either.

## Run it

```sh
cd examples/medialibrary/php
composer install
vendor/bin/phpunit                        # the bridge's PHP tests, including the security tests

cd ../../..
bash examples/medialibrary/e2e.sh         # both apps, over TCP and a Unix socket
```

`e2e.sh` migrates and seeds a fresh SQLite database in a temporary directory (and the `acme`
tenant's, in `php/database/`), starts the PHP app,
runs `cargo test --test e2e` in `rust/`, and stops the server. It needs PHP 8.3+, Composer, Rust
and curl (it downloads FrankenPHP; `FRANKENPHP_BIN` points it at one you have).

To run the two apps by hand, export the same `APP_KEY`, `DB_DATABASE` (PHP) /
`DATABASE_URL=sqlite:///absolute/path.sqlite` (Rust) and `MEDIA_EXAMPLE_INBOX` for both, start
the PHP app on a socket or on `127.0.0.1`, and set `COGNATE_BRIDGE_URL` and a
`SESSION_COOKIE` of its own for the Rust app before `cargo run`.

## Regenerating the adapter and the clients

```sh
cargo run -p cargo-cognate -- cognate bridge adapters \
  --manifest examples/medialibrary/cognate/bridge-adapters.json \
  --out examples/medialibrary/php/app/Cognate/Adapters
cd examples/medialibrary/php
php artisan cognate:schema --output ../../../crates/cognate-bridge-gen/tests/fixtures/medialibrary.schema.json
cd ../../..
cargo run -p cargo-cognate -- cognate bridge generate \
  --schema crates/cognate-bridge-gen/tests/fixtures/medialibrary.schema.json \
  --out examples/medialibrary/rust/src/php
cp examples/medialibrary/rust/src/php/mod.rs crates/cognate-bridge-gen/tests/fixtures/medialibrary.rs
```

CI fails when the committed adapter, schema or clients differ from what the manifest and the PHP
app produce.

## Measuring

`crates/cognate/examples/bridge_bench.rs` times calls and forwarded requests against the running
PHP app (see [Performance](../../docs/bridge.md#performance)):

```sh
APP_KEY=... cargo run --release -p cognate --example bridge_bench -- --url unix:///tmp/php.sock \
  --calls 2000 --pool on --call diagnostics.ping --forward /panel/whoami --direct /panel/whoami
```
