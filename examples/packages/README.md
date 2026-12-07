# Example: the package matrix

A Laravel 13 app ([`php/`](php)) with common Composer packages, and a Laravel Rust 0.1.4 app
([`rust/`](rust)) that uses each of them through the [Cognate bridge](../../docs/bridge.md). The
PHP app has nothing written for the bridge except the morph alias of its `User` model and the
bridge's config: every package call is an `adapter_call` that `cargo cognate bridge adapters`
generates from [`cognate/bridge-adapters.json`](cognate/bridge-adapters.json), the same manifest
`cargo cognate generate` writes for the package calls it can't translate.

| Package | From Rust |
|---|---|
| maatwebsite/excel | `excel.exportUsers` (a `Download`), `excel.importUsers` (an upload), `excel.countUsers` |
| barryvdh/laravel-dompdf | `pdf.invoice`: a Blade view as a PDF (a `Download`) |
| intervention/image | `image.thumbnail`: an uploaded image scaled, as PNG (an upload in, a `Download` out) |
| spatie/laravel-permission | `permission.assignRole`, `permission.hasPermission`, `permission.can` (as the acting user: Laravel's Gate) |
| spatie/laravel-activitylog | `activity.log`: caused by the acting user, or by nobody for a guest |
| laravel/socialite | `socialite.redirectUrl` (stateless), and `/auth/github/redirect` forwarded (`http_forward`) |

spatie/laravel-medialibrary, stancl/tenancy and Livewire are in
[`examples/medialibrary`](../medialibrary). The results are in
[docs/bridge.md](../../docs/bridge.md#the-package-matrix).

The `APP_KEY` in `php/.env.example` is a **public test key**, the seeded users are test accounts,
and the GitHub OAuth credentials are placeholders. Never reuse any of them.

## Run it

```sh
cd examples/packages/php
composer install

cd ../../..
bash examples/packages/e2e.sh             # php artisan serve, then the Rust app's tests

# after changing the manifest:
cargo cognate bridge adapters --manifest examples/packages/cognate/bridge-adapters.json --out examples/packages/php/app/Cognate/Adapters
(cd examples/packages/php && php artisan cognate:schema --output /tmp/packages-schema.json)
cargo cognate bridge generate --schema /tmp/packages-schema.json --out examples/packages/rust/src/php
```

Needs PHP 8.4 with `gd`, `zip`, `pdo_sqlite` and `fileinfo`.
