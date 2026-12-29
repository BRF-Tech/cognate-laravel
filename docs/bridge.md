# The PHP bridge (preview)

> **Status: preview.** The protocol (`cognate.bridge/1`), the PHP package's `Cognate\Bridge`
> namespace and the `cognate` crate's API can still change before 1.0. The Rust crate is on
> crates.io and the PHP package on Packagist, both as 0.1.0-beta.2. A `v0.3`, `v0.7`
> or `v0.11` below is a step of the work before that release, and is part of it.

The bridge lets a Laravel Rust app use native PHP Composer packages, such as
[spatie/laravel-medialibrary](https://github.com/spatie/laravel-medialibrary), Filament, Livewire
or stancl/tenancy, without porting them. The PHP app keeps running as it is. Its methods marked
`#[Expose]` become callable over a signed, local-only HTTP endpoint, and
`cargo cognate bridge generate` writes typed Rust clients for them. On top of that, every package
the Rust side has no counterpart for gets one of [three strategies](#every-package-from-rust-three-strategies):
its calls go through generated adapters (`adapter_call`), its routes are forwarded whole
(`http_forward`), and its tenant decides where calls run (`tenant_context`). Calls run as the
user logged in to PHP (`acting_as`), carry files both ways (uploads, `Download` results), can go
to PHP's own queue (`BridgeJob`), and PHP can call the Rust app back (signed callbacks). The
[package matrix](#the-package-matrix) shows common packages working from Rust this way.

```
Laravel Rust app                                     Laravel PHP app (FrankenPHP, Octane, php-fpm, artisan serve)
┌──────────────────────────────┐   Unix socket or    ┌──────────────────────────────────────────┐
│ route                        │   loopback HTTP/1.1  │ /_cognate-bridge/* (BridgeServiceProvider)       │
│  └ php::media(&bridge).add() │ ───────────────────▶ │  VerifyBridgeRequest: transport, size,   │
│     └ HttpBridge (signed)    │   HMAC-SHA256        │    signature, replay                     │
│ PhpUser extractor ───────────┼───────────────────▶ │  ServiceRegistry: #[Expose] allow list   │
│                              │ ◀─────────────────── │  MediaService::add() → medialibrary      │
└──────────────────────────────┘   signed response    └──────────────────────────────────────────┘
          │ reads                                                   │ writes
          └──────────────────────── shared database ────────────────┘
```

Everything runs out of process. There is no PHP embedded in the Rust binary and no Wasm. The PHP
worker is the app itself, with the package's routes added.

## Contents

- [Quick start](#quick-start)
- [Every package from Rust: three strategies](#every-package-from-rust-three-strategies)
- [Calls as the PHP user: `acting_as`](#calls-as-the-php-user-acting_as)
- [Files: uploads and downloads](#files-uploads-and-downloads)
- [Queued calls: `BridgeJob`](#queued-calls-bridgejob)
- [Signed PHP → Rust callbacks](#signed-php--rust-callbacks)
- [The package matrix](#the-package-matrix)
- [Performance](#performance)
- [What can cross the bridge](#what-can-cross-the-bridge)
- [The logged-in PHP user: `PhpUser`](#the-logged-in-php-user-phpuser)
- [Writing the PHP session: `session_write`](#writing-the-php-session-session_write)
- [PHP's session on the web routes: `session/touch`](#phps-session-on-the-web-routes-sessiontouch)
- [Guardrails: timeouts, concurrency, retries, idempotency](#guardrails)
- [Security model](#security-model)
- [Protocol `cognate.bridge/1`](#protocol-cognatebridge1)
- [Planned](#planned)
- [Limitations](#limitations)
- [How it is tested](#how-it-is-tested)

## Quick start

The working example is [`examples/medialibrary`](../examples/medialibrary): a Laravel 13 app
with medialibrary and a Laravel Rust app that attaches files through it.

### PHP side

1. Require the package. Name the version, because Composer doesn't pick a beta by itself:

   ```sh
   composer require brf-tech/cognate-laravel:0.1.0-beta.2
   ```

   Laravel discovers `Cognate\Bridge\BridgeServiceProvider`.
2. Mark what Rust may call:

   ```php
   use Cognate\Bridge\Expose;

   #[Expose('media')]
   final class MediaService
   {
       /** Attach a file from the shared inbox to a post. */
       #[Expose]
       public function add(Post $post, string $path, string $collection = 'default'): MediaDto { /* ... */ }

       /** @return list<MediaDto> */
       #[Expose(idempotent: true)]
       public function list(Post $post): array { /* ... */ }

       public function purge(Post $post): void { /* not exposed: the bridge can't call it */ }
   }
   ```

3. Publish the config with `php artisan vendor:publish --tag=cognate-bridge-config`, list the class
   in `services`, and turn the bridge on:

   ```dotenv
   COGNATE_BRIDGE_ENABLED=true
   COGNATE_BRIDGE_CACHE_STORE=file   # nonces and Idempotency-Key results; must persist (file, database, redis)
   ```

4. Give every exposed model a morph alias (`Relation::enforceMorphMap([...])`). Models cross as
   `{"type": alias, "id": key}`, never as a PHP class name.
5. Check the schema: `php artisan cognate:schema`. It fails, naming the parameter, when a
   signature can't cross the bridge.

Serve the app on a Unix socket (preferred) or on loopback:

```caddyfile
# FrankenPHP
{
	admin off
	auto_https off
	frankenphp
}

http:// {
	bind unix//run/php/app.sock
	root * /srv/app/public
	php_server
}
```

`php artisan serve --host=127.0.0.1 --port=8000` works for development. Behind php-fpm, point an
nginx or Caddy server block on a Unix socket at it. The bridge refuses requests that carry
forwarding headers, so the proxy in front must not add `X-Forwarded-For` to them.

### Rust side

```toml
[dependencies]
cognate = { version = "=0.1.0-beta.2" }
```

```rust
mod php; // generated: cargo cognate bridge generate --schema schema.json --out src/php

use laravel::container::Inject;
use cognate::{PhpBridge, PhpBridgeServiceProvider, PhpUser};

let app = laravel::Application::configure()
    .with_providers(|providers| {
        providers.add(PhpBridgeServiceProvider::expecting(php::SCHEMA_DIGEST));
    })
    // ...
    .create();

async fn attach(bridge: Inject<dyn PhpBridge>, user: PhpUser) -> laravel::Result<String> {
    let media = php::media(&*bridge)
        .add(php::PostRef::new(1), "notes.txt", None)
        .await?;

    Ok(format!("{} attached {}", user.id_string(), media.file_name))
}
```

```dotenv
APP_KEY=base64:...                          # the PHP app's APP_KEY: it derives the signing key
SESSION_COOKIE=myapp_rust_session           # must differ from the PHP app's
COGNATE_BRIDGE_URL=unix:///run/php/app.sock  # or http://127.0.0.1:8000
```

| Variable | Default | |
|---|---|---|
| `COGNATE_BRIDGE_URL` | none | `unix:///path.sock`, or `http://host:port[/base]` (no https: the bridge stays on a socket or a private network) |
| `COGNATE_BRIDGE_PREFIX` | `_cognate-bridge` | must match the PHP side's `cognate-bridge.prefix` |
| `COGNATE_BRIDGE_HOST` | `localhost` | the `Host` header over a Unix socket |
| `COGNATE_BRIDGE_TIMEOUT` | `10` | seconds per call, end to end; also how long an app behind the connector reads a body it answers without using |
| `COGNATE_BRIDGE_QUEUE_TIMEOUT` | `5` | seconds a call may wait for a free slot |
| `COGNATE_BRIDGE_MAX_CONCURRENCY` | `8` | calls in flight at once |
| `COGNATE_BRIDGE_RETRIES` | `2` | retries of idempotent calls |
| `COGNATE_BRIDGE_MAX_RESPONSE` | `16777216` | bytes |
| `COGNATE_BRIDGE_SESSION_COOKIE` | from `/health` | the PHP app's session cookie name |
| `COGNATE_BRIDGE_GUARD` | PHP's first guard | the guard `PhpUser` asks about |
| `COGNATE_BRIDGE_BOOT_CHECK` | `true` | check `/health` when the app boots |
| `COGNATE_BRIDGE_POOL` | `true` | keep connections to PHP open and reuse them (HTTP/1.1 keep-alive) |
| `COGNATE_BRIDGE_POOL_IDLE_TIMEOUT` | `4` | seconds an idle connection stays open; keep it under the PHP server's keep-alive timeout (Apache's default is 5, nginx's 75) |
| `COGNATE_BRIDGE_FORWARD` | none | comma-separated path prefixes forwarded to PHP (`http_forward`) |
| `COGNATE_BRIDGE_FORWARD_MAX_BODY` | `67108864` | bytes of a forwarded request's body, and of one an app behind the connector reads without using it |
| `COGNATE_BRIDGE_FORWARD_MAX_CONCURRENCY` | `32` | forwarded requests in flight, bodies included |
| `COGNATE_BRIDGE_CALLBACK_ALLOW` | `loopback` | who may send callbacks: `loopback` (always), `unix` (no peer address), CIDRs |
| `COGNATE_BRIDGE_CALLBACK_MAX_BODY` | `1048576` | bytes of a callback's body |

When the app boots, `PhpBridgeServiceProvider` reads `GET /_cognate-bridge/health`. It stops the app
when the PHP side speaks another protocol, its schema digest isn't the generated
`SCHEMA_DIGEST`, `COGNATE_BRIDGE_TIMEOUT` isn't shorter than PHP's `max_execution_time`, or both
apps use the same session cookie name. A generated app asks for the name before that and
[takes another one](generate.md#session-cookie-name). When PHP can't be reached yet, the app boots with a
warning. Calls then fail with `502` until PHP is up, and PHP still refuses calls from clients of
another schema (`409 schema_mismatch`), because every generated call sends its digest.

Without `COGNATE_BRIDGE_URL` a generated app that uses the bridge doesn't start: both targets stop with
"COGNATE_BRIDGE_URL is not set". They differ in one case. With `COGNATE_BRIDGE_BOOT_CHECK=false` the
Rust app starts without the address, and each request that needs PHP answers `502`. The Go app has
no such check and never starts without the address.

A failed call is a `cognate::BridgeError`. In a route, `?` turns it into a `laravel::Error` with
no PHP message in the page. Its status is `500` when the PHP method threw
(`BridgeError::Application`, `application_error`), as if it had thrown in the Rust app, and
`502` when PHP refused the call or no usable answer arrived ([bridge-peers.md](bridge-peers.md#decided),
decision 3; a PHP method that threw was `502` before). The app can map it to another status with
`with_errors`.

### Generating clients

```sh
php artisan cognate:schema --output schema.json
cargo cognate bridge generate --schema schema.json --out src/php
cargo cognate bridge generate --schema schema.json --out src/php --check   # in CI: fail when stale
```

The same command writes the clients of a package host's schema (a Laravel Go app that serves Go
packages, `--lang rust` or `--lang php`), and `cargo cognate bridge adapters --host go` writes that
host's adapters: see [bridge-peers.md](bridge-peers.md#calling-a-package-host).

`--schema` also takes the running app's URL (`unix:///...` or `http://...`); then `APP_KEY` must
be in the environment to sign the request.

The generated `mod.rs` holds:

- `SCHEMA_DIGEST`.
- A struct per data class (fields in snake_case, renamed to the PHP property names on the wire).
- An enum per backed enum, with variants named after the PHP cases.
- A `<Model>Ref` per model, which serializes as `{"type": alias, "id": key}` and refuses another
  model's alias.
- A `<Service>Client` per service, with one async method per exposed method. Parameters keep the
  PHP order; a parameter with a PHP default becomes an `Option`, and `None` leaves it out so the
  default applies.

The generator refuses a schema whose digest doesn't match its content, and names in it that would
clash in Rust.

## Every package from Rust: three strategies

The bridge's main promise: a Composer package with no Rust counterpart still works from the Rust
app. The PHP app keeps running the package; Rust asks it to do the work and gets plain data back.
`cargo cognate generate` marks every package use it can't translate with one of three strategies,
and the bridge implements each:

| Strategy | When | What crosses | PHP side | Rust side |
|---|---|---|---|---|
| [`adapter_call`](#adapter_call-package-calls-in-a-handler) | A handler body calls a package API: `$post->addMedia($file)->toMediaCollection('photos')`, `tenancy()->initialize($t)`, `Cashier::...` | Plain data, through `POST call` | A generated adapter class with `#[Expose]` methods, one per call | The typed client `cargo cognate bridge generate` writes for it |
| [`http_forward`](#http_forward-routes-a-package-owns) | A package owns the route: Filament, Livewire, Horizon's dashboard, Scramble, Boost, ... | The whole HTTP request and response, streamed | `ForwardedRequests`, before routing; the app's own middleware (session, auth, CSRF) runs | `cognate::forward_routes` / `cognate::forward_to_php` |
| [`tenant_context`](#tenant_context-php-decides-the-tenant) | PHP decides the tenant (stancl/tenancy by domain, API key, launch token) | A context ID, then calls and forwards in it | A `ContextInitializer` (stancl adapter included) around every call that names the context | `resolve_context`, `in_context`, `context_connection` |

### Installing PHP adapters for a generated Go application

Use the configuration and report from the same output directory. A PHP package call can appear
in the source of a command or handler that the Go target leaves partial. In that case the
generated application never calls that adapter. When none of the calls can run, the Go target
omits the manifest and the PHP configuration does not require `Cognate/Adapters/services.php`.
Keep any other bridge settings, such as tenant resolution. Do not copy a Rust application's
manifest into the Go output.

If the Go report explicitly records zero calls in `bridge.wired.adapter_call`, you can still
run the PHP adapter command with `--manifest cognate/bridge-adapters.json`. When the file is
absent, the command verifies the adjacent `report.json`, explains why there is nothing to install
and leaves existing files alone. In this case `--check` fails if the output directory contains
`services.php`. Review that file before removing it, especially if other applications share
the PHP host. A missing manifest at another path or a missing count still fails. An existing
manifest is always processed, including when you select `--host go` for a Go package host.

When switching a PHP host to Go alone, review any earlier `require` for `services.php` in
`config/cognate-bridge.php` before removing adapter files. Keep registrations still used by
other applications on a shared host. After changing the configuration, rebuild any cached
configuration and restart long-running workers. The adapter command checks files on disk.
It cannot check which services a running PHP process has loaded.

### What the generator writes (the contract for `cargo cognate generate`)

- **`adapter_call`**: one entry per package call in `cognate/bridge-adapters.json`
  ([format below](#the-adapter-manifest-cognatebridge-adapters1)). Generators v0.7 write it for a
  package method called on a model in a handler, on routes without a session
  ([generate.md](generate.md#the-bridge-adapter_call)), and the handler calls the adapter with the
  untyped `PhpBridge::call` and named arguments (`crate::bridge::call`), so the generated crate
  compiles before the PHP side exists. Hand-written code takes the typed client
  (`php::<service>(&*bridge).<method>(...)`) after `cargo cognate bridge adapters`,
  `php artisan cognate:schema` and `cargo cognate bridge generate`; CI checks all three with
  `--check`. Since v0.3 an entry can say `"acting_as": "required"` (the
  handler passes its `PhpUser`), take an `upload` (the request's file) and return a `download`
  (the handler returns `download.into_response()`); [the (b) table](#what-a-package-call-needs-from-the-bridge-the-generators-b-constructs)
  says which construct gets which.
- **`http_forward`** (written since generators v0.3, [generate.md](generate.md#the-bridge-http_forward)):
  the route prefixes the package owns (from `route:list`: the URI before its first parameter, cut
  at a segment boundary), written to both lists: `COGNATE_BRIDGE_FORWARD` (comma-separated, and in the
  generated code, which forwards them with or without the variable: Rust through
  `PhpBridgeServiceProvider::forwarding`, Go through `bridge.Config.Forwarding`) and
  `cognate-bridge.forward.prefixes` (PHP). Register the full list once, outside the `web` and `api` groups and before the
  application's own routes. A prefix matches whole segments. `/admin` covers `/admin` and
  `/admin/users`, and `/admin$` covers only `/admin`. Use `/$` for the home page alone.
  Reserve `/` for an application that delegates every unmatched path to PHP.
- **`tenant_context`** (classified, not written yet: the middleware that resolves the tenant is the
  app's own, and middleware bodies aren't translated yet): `cognate-bridge.contexts` gets `'tenant' => StanclTenancy::class` (or the
  app's initializer), and every handler of a tenant route resolves the tenant the way the PHP
  route's middleware did (`domain` for `InitializeTenancyByDomain`, a `ContextResolver` for an API
  key or a token), then calls through `bridge.in_context(&tenant)`. Tenant models' own queries in
  Rust go through `cognate::context_connection` (a PostgreSQL schema or a MySQL database per tenant).

Nothing is ever open by default: the PHP side exposes only listed classes and only `#[Expose]`
methods, forwards only listed prefixes, and knows only listed contexts. `anyone` isn't a default
anywhere: forwarded routes keep the PHP app's own auth middleware, and a call runs as a guest
unless it names a user (`acting_as`, from the request's `PhpUser`).

### `adapter_call`: package calls in a handler

The generator can't translate `$post->addMedia($request->file('photo'))->toMediaCollection('photos')`
into Rust, because medialibrary has no Rust counterpart. It writes the call into the manifest
instead; `cargo cognate bridge adapters` turns the manifest into PHP classes, one per adapter, whose
`#[Expose]` methods make exactly those calls:

```sh
cargo cognate bridge adapters --manifest cognate/bridge-adapters.json --out app/Cognate/Adapters
php artisan cognate:schema --output schema.json
cargo cognate bridge generate --schema schema.json --out src/php
# in CI, each with --check
```

```php
// config/cognate-bridge.php
'services' => [
    ...require app_path('Cognate/Adapters/services.php'),   // written by `bridge adapters`
],
'inbox' => storage_path('app/cognate-inbox'),                // for inbox_file parameters
```

```rust
let media = php::medialibrary(&*bridge)
    .add_media(php::PostRef::new(post), file_name, Some("photos".to_owned()))
    .await?;                                               // php::AddedMedia { id, uuid, ... }
```

The working example is the medialibrary example's
[`cognate/bridge-adapters.json`](../examples/medialibrary/cognate/bridge-adapters.json) and its
generated [`app/Cognate/Adapters`](../examples/medialibrary/php/app/Cognate/Adapters).

#### The adapter manifest (`cognate.bridge-adapters/1`)

```json
{
  "format": "cognate.bridge-adapters/1",
  "namespace": "App\\Cognate\\Adapters",
  "adapters": [
    {
      "service": "medialibrary",
      "class": "MedialibraryAdapter",
      "package": "spatie/laravel-medialibrary",
      "description": "optional; the class's PHPDoc",
      "methods": [
        {
          "name": "addMedia",
          "description": "Attach a file the Rust app wrote to the inbox to a post's collection.",
          "source": "app/Http/Controllers/PhotoController.php:21",
          "idempotent": false,
          "params": [
            { "name": "post", "type": "App\\Models\\Post" },
            { "name": "file", "type": "inbox_file" },
            { "name": "collection", "type": "string", "default": "default" }
          ],
          "call": {
            "on": { "param": "post" },
            "chain": [
              { "method": "addMedia", "args": [{ "param": "file" }] },
              { "method": "toMediaCollection", "args": [{ "param": "collection" }] }
            ]
          },
          "returns": {
            "kind": "fields",
            "class": "AddedMedia",
            "fields": [
              { "name": "id", "type": "int" },
              { "name": "uuid", "type": "?string" },
              { "name": "total", "type": "float", "from": "amount.total" }
            ]
          }
        }
      ]
    }
  ]
}
```

| Key | Rules |
|---|---|
| `format` | `cognate.bridge-adapters/1` |
| `namespace` | A PHP namespace: identifiers joined by `\`, no reserved word. The files go to `--out`, one per class (PSR-4: `App\Cognate\Adapters` → `app/Cognate/Adapters`). |
| `adapters[].service` | The bridge service name: `[a-z][a-z0-9_]{0,63}`, unique. The Rust client is `php::<service>(...)`. |
| `adapters[].class` | The adapter class: an identifier starting with an uppercase letter. |
| `adapters[].package`, `.description` | Optional; documentation only. |
| `methods[].name` | The PHP method and the exposed name: letters, digits, `_`, starting with a letter, not `__*`, unique per adapter (case-insensitively). The Rust method is its snake_case. |
| `methods[].description`, `.source` | Optional; PHPDoc. `source` should say where the call was (file and line). |
| `methods[].idempotent` | Optional, default `false`. `true` only for calls that are safe to repeat (reads): the client retries them. |
| `methods[].acting_as` | Optional: `required` (the call must name a user, `#[Expose(actingAs: 'required')]`; the Rust client takes `.acting_as(&user)`) or `optional` (the default: as the user the call names, or as a guest). Write `required` when the original call depended on `auth()->user()`, a gate or a policy. |
| `methods[].params[]` | `{name, type, default?}`, in call order. A parameter with a default can't come before one without. |
| `params[].type` | `int`, `float`, `string`, `bool`, `?` before any of them; `list<T>` and `array<string, T>` of those scalars; a fully qualified class (a model with a morph alias, a backed enum, a data class: whatever the bridge can carry, checked by `cognate:schema`); `upload` or `?upload` (a file sent with the call: the adapter gets an `Illuminate\Http\UploadedFile`, which `$request->file()` code passes on as it is); or `inbox_file`. |
| `params[].default` | A JSON scalar or `null`. Not for `inbox_file`. |
| `inbox_file` | A file the Rust app wrote to the shared inbox (`cognate-bridge.inbox`), passed by name. The adapter turns it into the file's absolute path; a name with a directory, a leading dot, or a file that isn't directly in the inbox is `422 invalid_arguments`. |
| `call.on` | Exactly one of: `{"param": name}` (the parameter's value; a model reference arrives as the loaded model), `{"function": "name", "args": [...]}` (a global or namespaced function), `{"class": "Fully\\Qualified"}` (the first `chain` step is a static call), `{"container": "Fully\\Qualified"}` (`app(Class::class)`). |
| `call.chain[]` | `{method, args?}` method calls, in order. Required, except after a `function`. A method name follows `methods[].name`'s rules. |
| `args[]` | `{"param": name}` or `{"value": scalar-or-null}`, each optionally with `"named": "argument"` (a PHP named argument). A positional argument can't follow a named one. |
| `returns` | Optional, default `void`. `{"kind": "void"}`: the call's result is dropped. `{"kind": "value", "type": T}`: returned as it is (`T` as for parameters, without `inbox_file` and `upload`). `{"kind": "fields", "class": "Name", "fields": [{name, type, from?}]}`: a data class is generated and filled from the result with `data_get($result, from)`; `type` is a scalar or nullable scalar, `from` (default `name`) is property names joined by `.`. `{"kind": "download", "name"?: arg, "type"?: arg}`: the result is a file (bytes, a Symfony response such as `Excel::download()` or `response()->streamDownload()`, or an `SplFileInfo`) and becomes a `Cognate\Bridge\Download`; `name` and `type` are `{"value": ...}` or `{"param": ...}` and default to what the response says. |

What the grammar can't say, the generator can't write: there are no expressions, operators,
closures or string interpolation, only names that pass PHP's identifier rules and JSON literals.
Functions that run code or commands (`eval`-like, `exec`, `system`, `call_user_func*`,
`unserialize`, `extract`, ...) are refused even when listed. A generated adapter exposes the calls
in the manifest and nothing else, and goes through the same allow list, signature and type checks
as any `#[Expose]` method. Generated files carry no `strict_types`, so values reach the package
coerced the way the app's own code passed them; the bridge's own argument checking stays strict.

Adapter methods run as the user the call names (`acting_as`), or as a guest. When the original
call depended on `auth()->user()`, a gate or a policy, the manifest says `"acting_as": "required"`
and the handler passes the request's `PhpUser`:
`php::reports(&*bridge).acting_as(&user).user_can("export")`.

#### What a package call needs from the bridge: the generators' (b) constructs

The generators' reports list every construct they left to the bridge (`third_party`, class (b)).
Two real apps' reports (14 each) fall into these groups; for each, what the generator should
write:

| Construct | What the bridge needs | Manifest entry |
|---|---|---|
| An app service whose signatures use a library's objects (a spreadsheet library's `Spreadsheet` and `Worksheet` built over several private methods, then written out) | Not the objects: the service's public entry point, called whole, and its result as a file | `{"on": {"container": "App\\Services\\ReportBuilder"}, "chain": [{"method": "toBytes", "args": [{"param": "report"}]}]}`, `returns: {"kind": "download", ...}`. The private methods aren't bridged: they never run in Rust. |
| An importer that reads an uploaded spreadsheet (`import($path, $user, ...)`) | The file as an argument, the acting user | A param of type `upload` (or `inbox_file` on a shared disk), `"acting_as": "required"` when it reads `auth()->user()`, and the user as a model param when it takes one. |
| A pure static helper of a library class (a column index to a letter) | Nothing new | `{"on": {"class": "..."}, "chain": [{"method": "stringFromColumnIndex", ...}]}`, `returns: value`; or a Rust port, since it is pure. |
| An admin panel's form-schema builders (`Section::make()`, `Grid::make()`, a `Schema` parameter on a class that describes a form) used only by the panel's pages | Nothing: those pages are forwarded (`http_forward`), so the builders only ever run in PHP | No adapter. The generator marks a service class that only forwarded routes reach as `bridged` with `http_forward` rather than an `adapter_call` gap ([generate.md](generate.md#the-bridge-http_forward), "Classes only forwarded routes reach"), and since v0.7 a method only forwarded routes call, on a class other code reaches too ("Methods only forwarded routes call"). |
| App exceptions that extend a base exception class carrying a status and an error code | The status and the code back in Rust | An exception that implements Symfony's `HttpExceptionInterface` (as `abort()` throws) keeps its status and message (`http_error`); one that implements `PublicException` keeps its message. (The generator reports such classes as "not the app's" when the base class lives outside the directories php-facts reads; that is a generator gap, not a package.) |
| `tenant()->getTenantKey()` in a handler, `tenancy()->initialized` in a middleware | The tenant in the Rust request | Wired since generators v0.6: the generated tenant middleware wraps the request in `cognate::with_context(tenant, ...)` (`crate::bridge::in_tenant`); translated bodies read `cognate::current_context("tenant")` (its `id`, or `is_some()`), and their bridge calls run in it. |

### `http_forward`: routes a package owns

Filament panels, Livewire's endpoints, Horizon's dashboard: their routes, views, assets and
middleware live in the package. The Rust app forwards those requests to the PHP app whole:

```rust
use cognate::BridgeConfig;

laravel::Application::configure().with_routing(|routing, config| {
    // Keep the browser's cookies and request body intact for PHP.
    let prefixes = config.section::<BridgeConfig>().forward.clone();
    routing.routes(move |route| cognate::forward_routes(route, &prefixes));
    routing.web(|route| { /* the Rust app's own pages */ });
});
```

```dotenv
COGNATE_BRIDGE_FORWARD=/admin,/livewire-4aeeedbb      # Rust: what may be forwarded
```

```php
// config/cognate-bridge.php
'forward' => [
    'prefixes' => ['/admin', '/livewire-4aeeedbb'],   // PHP: what it accepts forwarded
    'routes' => ['POST posts'],                       // and the single routes it accepts by name
    'max_body' => 64 * 1024 * 1024,
],
'connector' => [
    'table' => env('COGNATE_CONNECTOR_TABLE'),                    // the connector's signed routing table
    'previous_table' => env('COGNATE_CONNECTOR_PREVIOUS_TABLE'),  // the one before it, while a deploy rolls
],
```

A prefix gives PHP every method of every path below it. To give it one route, forward by the
route's ID instead: `cognate::forward::forward_route_to_php` with
`ForwardRoute::Named("POST posts".into())`, or `Client.AnswerRoute(r, "POST posts")` in Go. The ID is the route's methods and URI as
`php artisan route:list` shows them (`GET|HEAD posts/{post}`), with `//domain/` before the URI of
a domain route. The app must list it (`PhpBridgeServiceProvider::forwarding_routes`,
`Config.ForwardingRoutes`), PHP must list it in `forward.routes`, and PHP's router must match the
request to that very route: its other methods and the paths below it stay closed. When PHP refuses
the route, the answer is `502`, and none of the route's code ran.

To find the route of a request, an app compiles PHP's route list (`cognate::FrontRoutes`,
`front.Routes` in Go) and asks it before its own router runs. The list has every route in PHP's
order, and says which ones PHP keeps. When the app can't tell the route, it lets PHP's router
choose (`ForwardRoute::Router`, `Client.AnswerRouter`): a `POST` body over 1 MiB may hide a
`_method`, and a request with another method on such a path gets PHP's `405`. PHP's router must
then match a listed route.

#### The check before PHP

Every request forwarded to PHP is checked first, however it was chosen: by prefix, by route, by
PHP's router or by the connector. The Rust or Go app checks it before sending, and PHP checks it
again before the app's middleware runs. A refused request gets an empty `400`, `405`, `413`, `415` or `501`; the
log names the rule and the route, never a value the client sent.

| Checked | What passes |
|---|---|
| Path | No malformed escapes, NUL bytes, dot segments or paths that end in `.php` |
| Headers | The names a browser, Livewire and Inertia send, and the ones you add. Others are dropped |
| JSON and forms | Well-formed, up to 2 MiB (a route that reads the raw body: up to the forward limit); JSON up to 64 levels deep |
| Files | Only on routes you list. Livewire's upload route is always listed |
| Other bodies | Only on routes you list, such as a webhook that reads the raw body |

Set the same values on both sides:

```dotenv
COGNATE_BRIDGE_FORWARD_UPLOADS="POST /photos,POST /posts/{post}/cover"
COGNATE_BRIDGE_FORWARD_RAW="POST /webhooks/example"
COGNATE_BRIDGE_FORWARD_HEADERS=X-Example-Signature
```

`cognate-facts` finds many of these in the PHP app's code. The generator writes them to
`cognate/forward-guard.json` and builds that list into the Rust and Go apps. The PHP side has it in
the generated `cognate/php/cognate-bridge.php`, next to the forwarded routes, and
`cargo cognate connector-table --generated` puts it in the connector's signed table. There is no other
file to install. The variables above add to the list; `COGNATE_BRIDGE_FORWARD_POLICY` names a file to
use in its place, and an app doesn't start when it can't read that file. The generator also prints the
list, with a warning where the code reads a request in a way it can't follow: such a route is let
through.

A form with a file often names its method in `_method`. When no route is known yet, a `POST` may
therefore also use what the `PUT`, `PATCH` and `DELETE` routes of its path may.

**Upgrading, or using the bridge without the generator.** An app without a list keeps working: files
and raw bodies pass on every forwarded route, and the log says so (the Rust and Go apps when they
start, PHP when such a body comes, at most once a day). The checks of the path, the headers, the form,
JSON and the sizes still run. Two things can change for such an app:

- A header outside the usual set no longer reaches PHP; the log names it once. If your PHP code reads
  one, run `cognate-facts` and generate again, or add its name to `COGNATE_BRIDGE_FORWARD_HEADERS`.
- JSON or a form over 2 MiB answers `413`. List the route in `COGNATE_BRIDGE_FORWARD_RAW`, or raise
  `COGNATE_BRIDGE_FORWARD_FORM_MAX_BODY`.

Setting `COGNATE_BRIDGE_FORWARD_UPLOADS` or `COGNATE_BRIDGE_FORWARD_RAW` makes a list: from then on
only the routes in them take files and raw bodies.

This narrows the attack surface that reaches PHP. It doesn't make the PHP app safe:

- A well-formed request passes, whatever its values mean. Validation, authorization, escaping and
  bound query parameters are still the PHP app's work.
- The query string isn't checked, and uploaded files aren't scanned.
- It covers only requests that come through the Rust or Go app. Keep the PHP server on a Unix socket
  or a private network, with no public address.

`COGNATE_BRIDGE_FORWARD_GUARD=false` turns the check off. [The full rules](php-request-guard.md)
list every header and limit.

Livewire 4 derives its endpoint prefix from `APP_KEY`
(`'/livewire-'.substr(hash('sha256', APP_KEY.'livewire-endpoint'), 0, 8)`); Livewire 3 uses
`/livewire`. Read the prefixes from `php artisan route:list`, or write `{livewire}`
(`cognate::LIVEWIRE_PREFIX`) on both sides: the Rust side (`COGNATE_BRIDGE_FORWARD`,
`cognate::forward_prefix`) and the PHP side (`forward.prefixes`) compute it from the running
app's key, so the prefix follows a key rotation and a copy with another key. A generated app
writes `{livewire}`.

Register the bridge before the application's route files. `cognate::forward_routes` assumes
the default API prefix `/api`. For another prefix, pass the same value to `routing.api_prefix`
and `cognate::forward::forward_routes_with_api_prefix(route, &prefixes, "/v2")`.

An ordinary prefix registers a route for itself and one for its descendants. A trailing
`$` selects only that path. With `/` the bridge registers fallbacks at the root and at the
API prefix, including the API root itself. Other entries in that list become redundant.
Native routes keep their paths, including `405` and `OPTIONS` replies for other methods.
A later application fallback at the same prefix replaces the bridge fallback. Generated
apps install their default API miss handler first, then the bridge, then the app's routes.

The forwarding handler takes the client's address, scheme and host from Laravel Rust's request (behind trusted
proxies, the ones they report), and sends the request to `/{prefix}/forward{target}` on the PHP
server. On the PHP side, `ForwardedRequests`, prepended to the HTTP kernel's global middleware,
checks it before anything else runs, rebuilds the request as the browser sent it, and hands it to
the rest of the kernel: routing, the `web` group, sessions, auth, CSRF, the package's own
middleware. The answer streams back.

What is carried, and how:

| | |
|---|---|
| Method, path, query | As the browser sent them, signed (`target` in the signature). |
| Headers | The ones [the check](#the-check-before-php) lets through. Never hop-by-hop headers (`Connection` and the ones it lists, `Keep-Alive`, `TE`, `Trailer`, `Transfer-Encoding`, `Upgrade`, `Proxy-*`), an `X-Cognate-*`, `Host`, or a header that claims to know the client (`Forwarded`, `X-Forwarded-*`, `X-Real-IP`, `X-Client-IP`, `True-Client-IP`, `CF-Connecting-IP`). |
| Client address, scheme, host | Only from the signed envelope: PHP sets `REMOTE_ADDR`, `HTTPS`, `HTTP_HOST`, `SERVER_NAME`, `SERVER_PORT` from it, so `$request->ip()`, `isSecure()`, `url()` and redirects are the browser's, with no `TrustProxies` setting. |
| Cookies, `Set-Cookie` | Unchanged both ways, every `Set-Cookie` header kept. |
| Body | Read whole and checked, then sent with its length, a chunked one too (`php -S` can't read chunked bodies). A multipart form waits in a temporary file, so uploads aren't held in memory; other bodies are. With the check off, a body with a `Content-Length` streams. Multipart forms reach PHP's own parser: `$request->file()` works. |
| Response | Status, headers (minus hop-by-hop and `X-Cognate-*`) and a streamed body: downloads, `BinaryFileResponse`, `StreamedResponse` and assets are never buffered, and aren't held to `COGNATE_BRIDGE_MAX_RESPONSE`. Redirects, `HEAD` and `304 Not Modified` pass through. |
| Contexts | A `ForwardContexts` in the request's extensions (set by the handler or a middleware) goes in the envelope; PHP enters the contexts before its kernel handles the request and leaves them after the response was sent. |
| Replay | A `ForwardReplay` in the request's extensions (set by a generated app's replay shim after its own checks, [diff.md](diff.md#5-the-contract-a-candidate-meets)) goes in the envelope as `replay: {act_as, now, token}`; PHP puts the `X-Cognate-*` replay headers back on the rebuilt request, where the diff harness's ActAs shim (registered only in a replay copy, and ordered after `ForwardedRequests`) checks and applies them. Without it, the envelope has no `replay` key. For replays only, it may also carry `http_fakes` (the `X-Cognate-Replay-Http-Fakes` text: the recorded answers of the request's HTTP client calls) and `config` (the `X-Cognate-Replay-Config` text), each at most 256 KiB of text; PHP passes them on only in a replay copy (anywhere else they are dropped and logged, never applied), and ActAs parses and bounds them as it does the direct headers. |

Limits and failures: a path outside `COGNATE_BRIDGE_FORWARD` is `404` (never sent), a `.` or `..`
segment (plain or percent-encoded) is `400`, a body over `COGNATE_BRIDGE_FORWARD_MAX_BODY` is `413`
(PHP checks its own `forward.max_body` too). `COGNATE_BRIDGE_TIMEOUT` covers the time to the
response's headers, not the body. At most `COGNATE_BRIDGE_FORWARD_MAX_CONCURRENCY` forwarded
requests are in flight, bodies included. When PHP can't be reached, or its answer isn't signed
for this request, the route answers `502`.

Behind the connector ([connector.md](connector.md)) no app forwards: the connector sends each
request to its owner, PHP's in this same signed forward. Such a forward names the connector's
signed routing table and the route (or why PHP gets it without one), and PHP accepts it by that
table instead of `forward.prefixes` ([Signing](#signing)).

Register forwarded routes outside the `web` group, and don't put middleware that reads the body in
front of them: Laravel Rust's `EncryptCookies` would rewrite the PHP app's cookies, and a body read
by a middleware can't be streamed to PHP again. A handler of your own that forwards (to add a
context, or to forward to another path) takes the raw `laravel::axum::extract::Request` and turns
it into a `ForwardRequest` with `cognate::forward::from_laravel`: the `laravel::http::Request`
extractor loads the body's input first, which buffers it and turns a multipart body into files,
so nothing is left to send.

### `tenant_context`: PHP decides the tenant

In a stancl/tenancy app, PHP decides which tenant a request belongs to (its domain, an API key, a
launch token) and switches the database, cache and filesystem for it. Rust asks PHP to resolve the
tenant once, then runs calls and forwarded requests in it:

```php
// config/cognate-bridge.php
'contexts' => [
    'tenant' => Cognate\Bridge\Context\StanclTenancy::class,
    // or, with the app's own keys:
    // 'tenant' => [
    //     'initializer' => Cognate\Bridge\Context\StanclTenancy::class,
    //     'resolvers' => ['api_key' => App\Cognate\TenantByApiKey::class],
    // ],
],
```

```rust
let Some(tenant) = bridge.resolve_context("tenant", "domain", &host).await? else {
    return Err(laravel::abort(404));
};
let tenant_bridge = bridge.in_context(&tenant);          // every call and forward runs in it
let id = php::notes(&tenant_bridge).add(body).await?;    // tenancy()->initialize() ... end()

// or per call:
php::notes(&*bridge).with_options(CallOptions::new().context(&tenant)).add(body).await?;
```

The PHP side is generic: a context is a `Cognate\Bridge\Context\ContextInitializer` with four
methods: `resolve(by, value)` (an ID or null), `enter(id)`, `leave()` and `describe(id)`. A call
that names contexts (`"context": {"tenant": "acme"}` in its signed body) runs between `enter` and
`leave`, in name order, and the contexts are left even when the method throws; a context left
entered by a request that died is left before the next one enters. Extra keys are
`ContextResolver` classes (`resolve(value): ?string`); compare secrets with `hash_equals` or look
them up by hash.

`StanclTenancy` resolves by `id` and `domain` (the tenancy domain model), enters with
`tenancy()->initialize($tenant)` and leaves with `tenancy()->end()`, so the tenant's bootstrappers
apply to the call exactly as in the app's own tenant routes. It needs stancl/tenancy v3 and a
tenant model with `HasDatabase` for `describe`. Idempotency keys are scoped to the call's
contexts: two tenants can use the same key.

`describe` tells Rust where the tenant's data is, never how to log in to it: for stancl,
`{driver, connection, schema}` with the PostgreSQL schema manager (one schema per tenant in one
database) or `{driver, connection, database}` otherwise. `own_connection: true` says that the tenant
has connection settings of its own (`tenancy_db_host`, `tenancy_db_username`): the generated app
has no such connection and refuses the tenant. On MySQL it also refuses one without the key, as an
older version of the package answers. Whatever an initializer returns, keys that
look like credentials (`pass`, `secret`, `token`, `credential`, `dsn`, `url`, `user`, `host`,
`port`, `...key`) and non-scalar values are dropped before the answer leaves PHP.

**In a whole request.** A middleware that resolved the tenant can wrap the rest of the request in
it: `cognate::with_context(tenant, next.run(request)).await`. Inside, `cognate::current_context("tenant")`
returns it (`tenant()->getTenantKey()` is its `id`, `tenancy()->initialized` is `is_some()`), and
every call, dispatch and forwarded request `HttpBridge` makes runs in it, unless it names the
context itself.

#### The Rust app's own queries in the tenant

laravel-rust 0.1.4 can't change `search_path` per request on a shared pool: SQL added with
`ConnectionConfig::initialize` runs once per new physical connection (`init_sql`, run in the
pool's `after_connect`), and the per-checkout hook is internal (`before_acquire`, used for a ping).
It can choose a connection per request: `DatabaseManager::add_connection` registers a connection at
run time ("in boot hooks, in `booted` callbacks, and during requests"), and
`db::using_connection(name, future)` makes it the default for one future (a task-local override
that the framework's own spawned tasks inherit). `cognate::context_connection` (features `postgres`
and `mysql`) puts them together:

```rust
let connection = cognate::context_connection(&tenant, "pgsql")?;   // "pgsql@tenant_acme", once
let open = cognate::using_context_connection(connection, async {
    Invoice::query().filter(col("paid").eq(false)).count().await
})
.await?;
```

It registers `<base>@<schema>` with `base`'s configuration plus
`SET search_path TO "<schema>", public` on every new connection, the first time it is asked. The
schema must be a plain lowercase identifier (`PhpContext::schema` checks it). Each schema gets its
own pool with `base`'s `max_connections`, opened lazily and closed when idle; lower
`max_connections` for apps with many tenants. Inside a transaction, `SET LOCAL search_path` on the
transaction's connection is the alternative that needs no pool per tenant.

On MySQL each tenant has a database (`driver` is `mysql`). The connection is `<base>@<database>`, and
every new one runs ``USE `<database>` `` after `base`'s own statements. When it fails, the connection
isn't opened: a query for a tenant never runs in the central database. Its name may have ASCII
letters, digits, `_`, `-` and `$`. MySQL has no fallback like `public`, so a table that only the
central database has isn't found in a tenant, as in PHP.

The server counts the connections of every tenant against one limit (`max_connections`: 100 by
default on PostgreSQL, 151 on MySQL), and PHP closes a tenant's with its request. So only a few tenants keep
unused connections, and those close after ten seconds: the four asked for last in Go, and the last
four that `cognate::using_context_connection` is done with in Rust. The limit still has to fit the requests that
run at the same time: each uses one connection to the central database and one to its tenant's.

## Calls as the PHP user: `acting_as`

A call names the user it runs as in its signed body, `"acting_as": {"guard"?: "web", "id": 7}`.
PHP loads the user through the guard's user provider, sets it on the guard for the call only
(`Auth::setUser`, `Auth::shouldUse`), and puts the guard back afterwards, so `auth()->user()`,
gates, policies and packages that read the current user (spatie/laravel-permission's
`can()`, spatie/laravel-activitylog's causer) see it. Nothing is written to a session and no
`Login` event fires. A call without `acting_as` is a guest; no call ever falls back to a user.

```rust
async fn rename(bridge: Inject<dyn PhpBridge>, user: PhpUser, Params(post): Params<i64>) -> laravel::Result<String> {
    // The user the PHP app found for the browser's own session (PhpUser), never a client claim.
    let title = php::account(&*bridge)
        .acting_as(&user)
        .rename_post(php::PostRef::new(post), "New title")
        .await?;                                   // PostPolicy::update decides, in PHP
    Ok(title)
}
```

```php
#[Expose(actingAs: 'required')]        // a guest call is 401 `unauthenticated`
public function renamePost(Post $post, string $title): string
{
    Gate::authorize('update', $post);  // 403 `forbidden` for another user
    // ...
}
```

| | |
|---|---|
| Who names the user | Only the signed body. A header (`X-Cognate-Replay-Acting-As`), a cookie or the request's own session can't, and changing `acting_as` after signing is `401 signature_invalid`. |
| Guards | Only `cognate-bridge.auth.guards`; another one is `403 guard_not_allowed`. |
| A user that doesn't exist | `404 acting_as_not_found`, never a guest. |
| `#[Expose(actingAs: 'required')]` | The schema says `"acting_as": "required"`; the generated client refuses to send the call without `.acting_as(&user)`, and PHP answers `401 unauthenticated`. |
| Worker mode | Every call starts by forgetting the users a previous request left on the guards, and ends the same way. |
| Idempotency keys | Scoped to the acting user too: two users may use the same key. |
| Queued calls | The user's key travels in the job's envelope and is loaded again when the job runs; a user who was deleted fails the job. |

## Files: uploads and downloads

**Uploads.** A method parameter typed `Illuminate\Http\UploadedFile` (or Symfony's) takes a file
sent with the call. The call becomes `multipart/form-data`: its `call` part is the JSON body that
is signed, and each file is a part it names with its size and SHA-256:

```json
"args": {"file": {"upload": {"part": "upload0", "name": "users.csv", "type": "text/csv", "size": 37, "sha256": "..."}}}
```

PHP parses the parts with its own upload handling (files go to its temporary directory, not to
memory), refuses a part whose size or SHA-256 isn't the signed one (`422 invalid_arguments`), and
hands the method an `UploadedFile` with the signed name and type, so code written for
`$request->file('file')` (maatwebsite/excel's `import()`, intervention/image's `read()`,
medialibrary's `addMedia()`) takes it as it is. On the Rust side:

```rust
let report = php::excel(&*bridge)
    .import_users(Upload::new("users.csv", "text/csv", bytes))
    .await?;
// or by hand: let mut options = CallOptions::new(); let file = options.attach(upload); ... call_with(.., options)
```

The files count against `cognate-bridge.max_upload` (64 MiB) on top of `max_body`, and against
PHP's own `upload_max_filesize` and `post_max_size` (2 MiB and 8 MiB in a default php.ini: raise
them for larger files). The Rust client holds an upload in memory while it sends it. Only calls
take files: queued calls don't (the file would be gone when the job runs), and neither do the
other endpoints.

**Downloads.** A method declared to return `Cognate\Bridge\Download` answers with the bytes
themselves instead of JSON:

```php
#[Expose(idempotent: true)]
public function exportUsers(): Download
{
    return Download::of((new UsersExport)->download('users.xlsx'));   // a BinaryFileResponse
}
```

`Download::of()` takes what packages return: a string of bytes (`$pdf->output()`,
`$image->toPng()->toString()`), a Symfony response (a plain one, a `BinaryFileResponse` such as
`Excel::download()`, a `StreamedResponse` such as `response()->streamDownload()`, written to a
temporary file first), or an `SplFileInfo`. The name and type come from the response's headers
unless given. The answer is `Content-Type: application/octet-stream`, its length, and
`X-Cognate-Bridge-Download: base64url({"length", "name", "type"})`, signed over the nonce, the status,
that header and the bytes' SHA-256 (PHP hashes a file before it sends it, so the signature can go
in the headers while the body streams). A file is streamed from disk, never read into memory.

```rust
let export = php::excel(&*bridge).export_users(None).await?;   // cognate::Download
return Ok(export.into_response());        // streamed to the browser, as an attachment
// or: let bytes = export.bytes().await?;
```

The Rust side streams the body too, hashing it as it goes; its last frame is an error when the
bytes or their length aren't the ones PHP signed, so a download that was tampered with or cut
short never ends as a complete file. A download can't carry an `Idempotency-Key`
(`422 idempotency_unsupported`: its bytes aren't kept), and a method that returns one can't be
queued.

**Errors with a status.** A method that calls `abort(409, '...')`, or throws any Symfony
`HttpExceptionInterface`, answers with that status, the code `http_error` and its message, which
the app wrote for its HTTP clients. Other exceptions stay `500 application_error` without their
message (unless they implement `PublicException`).

## Queued calls: `BridgeJob`

A call that may outlive a request (an import, a video conversion) goes to the PHP app's own
queue instead of running now:

```rust
let job = bridge
    .dispatch("reports", "rebuild", json!({ "year": 2026 }),
        DispatchOptions::new().acting_as(&user).tries(3).queue("bridge"))
    .await?;                       // cognate::Dispatched { job, connection, queue, expires_at, .. }
```

`POST /_cognate-bridge/queue/dispatch` is signed like any call. PHP checks what the worker would refuse
(the method is exposed and can be queued, the arguments decode, the user and the contexts exist),
then pushes a `Cognate\Bridge\Queue\BridgeJob@call` job through the connection's own `push` or
`later`. Every driver (database, redis, sqs, beanstalkd) and Horizon take it like any job, and it
shows in Horizon and `failed_jobs` as `cognate:<service>.<method>`.

| | |
|---|---|
| The envelope | PHP signs it when it pushes the job (`cognate-bridge/v1/job`, over the envelope's exact JSON): ID, service, method, arguments, contexts, `acting_as`, the idempotency key, tries, timeout, backoff, `issued_at`, `expires_at`. The worker checks the signature before it runs anything, so a row or a list entry written into the queue's storage without `APP_KEY` never becomes a bridge call; such a job fails at once and no callback goes out. |
| No nonce, no 30-second window | A job may wait for hours (delay, backoff, retries), and checking it again must not use anything up, or Laravel's own retries would be refused. `expires_at` bounds it instead: the delay plus the longest the tries can take (every try's timeout and every wait between tries, plus a minute), capped by `cognate-bridge.queue.max_lifetime` (a day). Past it, the job fails without running (`expired`). |
| Once | The dispatch needs an `Idempotency-Key` (the Rust client makes one when the options have none): a second dispatch with the same key pushes nothing and answers the first job (`Idempotent-Replayed: true`). In the worker, a call that completed is never run again under the same job ID (the same envelope pushed twice, a worker that died before deleting the job): its stored outcome is reported instead. One worker at a time holds a job's lock. |
| Retries and timeouts | `tries`, `timeout` and `backoff` come from the call, within `cognate-bridge.queue`'s `max_tries` (10), `max_timeout` (600 s) and `max_backoff`; the defaults are 3 tries, 60 s and 5, 30, 120 s. They go into the job's payload, where Laravel's worker reads them. A method that throws is retried; arguments, a user, a model or a context that are gone fail the job at once. |
| The user and the contexts | Loaded again when the job runs. A user who was deleted fails the job (`acting_as_not_found`): it never runs as a guest. A tenant runs as for a call (`tenancy()->initialize()` ... `end()`). |
| The connection | `cognate-bridge.queue.connection` (default: the app's). `sync` is refused (`500 bridge_misconfigured`): the job would run inside the dispatch request and call the Rust app back from it. The Rust app may pick a queue only from `cognate-bridge.queue.queues`. |
| What can't be queued | Methods that take uploads or return a Download (`422 not_queueable`). |

The outcome goes back to the Rust app as the `cognate.job` callback (unless the call said
`callback(false)`): `{job, idempotency_key, service, method, context, status, result | error,
attempts}`, `status` being `completed`, `failed` or `expired`, its callback ID
`job:<id>:<status>` the same each time it is sent. The worker sends it at once; when the Rust app
can't be reached, it goes on the callback queue and is retried.

```rust
let callbacks = Callbacks::new().on_job(|outcome: JobOutcome, callback: Callback| async move {
    if outcome.completed() { /* outcome.result */ }
    Ok(serde_json::Value::Null)
});
```

## Signed PHP → Rust callbacks

PHP calls the Rust app back at `POST /{prefix}/callback/{name}` on the Rust app
(`cognate-bridge.callback.url`, `COGNATE_BRIDGE_CALLBACK_URL`):

```php
RustCallback::queue('invoice.paid', ['invoice' => ['type' => 'invoice', 'id' => $invoice->id]]);
RustCallback::send('cache.flushed');        // now, outside a request from the Rust app
```

```rust
let callbacks = Callbacks::new()
    .on("media.converted", |callback: Callback| async move {
        let data: MediaConverted = callback.data()?;      // callback.id stays the same on resends
        Ok(serde_json::Value::Null)                       // what PHP gets back
    });
laravel::Application::configure().with_routing(move |routing, config| {
    routing.routes(cognate::callback_routes(config, callbacks));   // outside the `web` group
});
```

| | |
|---|---|
| Signature | Like a bridge request, under `cognate-bridge/v1/callback`, with `callback/<name>` as the endpoint; 30-second window; the Rust app signs its answer (`cognate-bridge/v1/callback-response`), and PHP takes an unsigned 2xx as a failure. |
| Only what Rust registered | `Callbacks::on(name, handler)` is the allow list. A name nobody registered, a request without the signature headers, a request that carries `Forwarded`, `X-Forwarded-*`, `X-Real-IP` and the like, and a peer outside `COGNATE_BRIDGE_CALLBACK_ALLOW` (default loopback) all get `404`, like a route the app doesn't have. A bad signature, an old timestamp or a reused nonce is `401`; a body over `COGNATE_BRIDGE_CALLBACK_MAX_BODY` is `413`. Laravel Rust's kernel removes `Forwarded` and `X-Forwarded-*` from every peer that isn't a trusted proxy before any route runs, so an untrusted proxy can't be recognized by them: don't route the callback path through a proxy. |
| Replays | Nonces are kept in the Rust app's default cache store for twice the window. With the `memory` store (Laravel Rust's default), each process keeps its own: a callback replayed to another process of the app within the window would be accepted there too, so `callback_routes` logs a warning at boot. Use a shared store (database, redis) with more than one process, and drop repeats in the handler by `callback.id` (or `callback.nonce`, unique per delivery). |
| Where PHP sends | `unix:///path.sock`, `http://` only to a loopback address, `https://` anywhere else. Redirects are never followed. |
| Failures | `send()` throws `CallbackFailed` (`retryable` when the Rust app was unreachable, timed out or answered 5xx); `queue()` sends from a worker with `cognate-bridge.callback.tries` (8) and `backoff`, giving up at once on a refusal (`404`, `401`). On a `sync` connection, `queue()` sends after the response, outside the request. |
| Package events | `cognate-bridge.callback.events` maps an event class to a callback name and an optional payload class (`EventPayload`; `MediaConversion` is included for medialibrary's conversion events). The default payload is the event's public properties as plain data (models as `{type, id}`). Their listener always queues. |

**Re-entry isn't supported.** While PHP handles a request from the Rust app (a bridge call or a
forwarded request), the Rust app is waiting for it, so `RustCallback::send()` throws
`ReentryRefused` there; from a call, the Rust side gets `500 reentry_refused`. Use
`RustCallback::queue()`, which sends it from a worker once the request is over. This is why
package-event listeners always queue: a medialibrary conversion that finishes inside a forwarded
Filament or Livewire request queues its callback, and the request answers as usual.

## The package matrix

[`examples/packages`](../examples/packages) is a Laravel 13 app with common Composer packages and a
Laravel Rust app that uses each of them through the bridge. Every package call is an
[`adapter_call`](#adapter_call-package-calls-in-a-handler) generated from the example's
[manifest](../examples/packages/cognate/bridge-adapters.json); nothing in the PHP app was written
for the bridge except the morph alias and the bridge's config. The `packages` CI job runs it end to
end (`examples/packages/e2e.sh`, `php artisan serve`).

| Package | Version | From Rust | What the test checks | Result |
|---|---|---|---|---|
| spatie/laravel-medialibrary | 11 | `media.add` (an exposed service), `medialibrary.addMedia` (an adapter), its conversion event as a callback | the `media` row, the file moved out of the inbox, a thumbnail made inside a forwarded request and its `media.converted` callback from the queue ([`examples/medialibrary`](../examples/medialibrary)) | passes |
| maatwebsite/excel | 4.0 | `excel.exportUsers` (a Download), `excel.importUsers` (an upload) | an xlsx (a zip with `xl/worksheets/sheet1.xml`); a CSV upload adds a user | passes |
| barryvdh/laravel-dompdf | 3.1 | `pdf.invoice` (a Blade view, a Download) | the bytes start with `%PDF-` | passes |
| intervention/image | 3.11 | `image.thumbnail` (an upload in, a Download out) | a 4×2 PNG scaled to a width of 2 comes back 2×1 | passes |
| spatie/laravel-permission | 8.5 | `permission.assignRole`, `hasPermission`, `can` (`acting_as`) | the role gives the permission; the Gate says yes for Ada, no for Bob, and refuses a guest | passes |
| spatie/laravel-activitylog | 5.1 | `activity.log` (`acting_as` optional) | the causer is the acting user, and nobody for a guest | passes |
| laravel/socialite | 5.33 | `socialite.redirectUrl` (stateless), `/auth/github/redirect` forwarded | the GitHub authorize URL with the client ID; the forwarded route's `302` with a `state` and the PHP session cookie | passes |
| league/flysystem-aws-s3-v3 | | | not tested: no S3-compatible server in CI | not run |
| stancl/tenancy | 3 | `tenant_context` | calls and forwards in a tenant ([`examples/medialibrary`](../examples/medialibrary)) | passes |
| livewire/livewire | 4 | `http_forward` | a component's page, its script, an update with the session's CSRF token ([`examples/medialibrary`](../examples/medialibrary)) | passes |

## Performance

Measured with [`bridge_bench`](../crates/cognate/examples/bridge_bench.rs) on the example app
(Laravel 13, PHP 8.5 in FrankenPHP 1.13.6, PHP 8.4 for `php artisan serve`, `APP_DEBUG=false`,
config cached), client and server on one 4-CPU machine, 2,000 sequential requests after 50
warm-up requests, in milliseconds.
A call is `diagnostics.ping` (signed request, `#[Expose]` lookup, strict argument check, signed
response); a forward is `GET /panel/whoami` through `http_forward` (session middleware included),
and "direct" is the same GET sent straight to PHP.

| PHP server | Transport | Pool | call p50 / p99 | forward p50 / p99 | direct p50 / p99 |
|---|---|---|---|---|---|
| FrankenPHP worker mode (Octane) | Unix socket | on | 1.30 / 3.08 | 1.05 / 6.36 | 0.95 / 19.5 |
| FrankenPHP worker mode (Octane) | Unix socket | off | 1.24 / 3.62 | 1.16 / 33.9 | 0.96 / 39.7 |
| FrankenPHP worker mode (Octane) | TCP loopback | on | 1.32 / 3.34 | 1.17 / 56.7 | 0.93 / 65.8 |
| FrankenPHP worker mode (Octane) | TCP loopback | off | 1.33 / 3.07 | 1.25 / 83.5 | 1.05 / 90.3 |
| FrankenPHP classic (`php_server`) | Unix socket | on | 4.87 / 22.7 | 4.39 / 16.9 | 3.95 / 22.5 |
| FrankenPHP classic (`php_server`) | Unix socket | off | 5.05 / 103 | 5.01 / 59.9 | 4.78 / 50.8 |
| FrankenPHP classic (`php_server`) | TCP loopback | on | 5.50 / 27.7 | 4.34 / 59.7 | 4.15 / 77.2 |
| FrankenPHP classic (`php_server`) | TCP loopback | off | 4.92 / 21.9 | 5.47 / 95.2 | 4.40 / 97.2 |
| `php artisan serve`, 4 workers | TCP loopback | on | 3.73 / 220 | 3.63 / 98.6 | 3.41 / 99.4 |
| `php artisan serve`, 4 workers | TCP loopback | off | 3.82 / 190 | 3.62 / 110 | 3.43 / 121 |

The machine was shared with other jobs, so the p99 column is noisy; read the p50 column and the
differences within one row.

- **Worker mode is the gain that matters**: a call takes 1.3 ms instead of 4.9 ms, because Laravel
  boots once per worker instead of once per request. Serve the PHP side with FrankenPHP's worker
  mode (Laravel Octane) in production.
- **The pool** doesn't change the median (opening a connection over a Unix socket or loopback
  costs less than 0.1 ms) but cuts the tail: on the classic server's socket, the mean drops from
  11.6 to 6.3 ms and p90 from 22.3 to 6.3 ms. It is on by default (`COGNATE_BRIDGE_POOL`).
- **`http_forward` adds 0.1 ms** to a request in worker mode (1.05 against 0.95 ms direct) and
  0.2 to 0.45 ms on the classic server: the signature, the nonce written to the cache store, and
  rebuilding the request.
- **Unix socket or TCP**: within 0.2 ms of each other at the median.
- **Embedding PHP in the Rust process** (embed SAPI, ext-php-rs) could only remove the transport,
  and the transport is bounded by the pool's and the forward's deltas above: 0.1 to 0.2 ms of a
  1 ms worker-mode call, 10 to 20 percent at most. It would cost process isolation (a PHP crash
  takes the Rust app down), a ZTS PHP build, and the per-request state reset Octane already does.
  Not worth it for now; if an app makes many small calls per request, batching them comes first.

**Many small calls: one after the other, at once, or batched.** Measured with
`bridge_bench --batch N` on FrankenPHP's worker mode (4 workers, Unix socket, pool on):
`diagnostics.ping` N times one after the other, N at once (N tasks, at most
`COGNATE_BRIDGE_MAX_CONCURRENCY` in flight), N in one `POST batch`, and one call whose PHP method
does the N calls' work (`diagnostics.pingMany`, the floor no batch can beat). p50 in milliseconds,
`--calls / N` rounds each:

| N | one after the other | at once | one batch | one call doing N calls' work |
|---|---|---|---|---|
| 5 | 7.73 | 3.27 | 1.69 | 1.54 |
| 10 | 16.25 | 5.64 | 1.87 | 1.64 |
| 20 | 30.04 | 9.76 | 1.93 | 1.50 |

A single call took 1.46 ms (p50) in the same run. Most of a small call's 1.3 to 1.4 ms is the
request around it (the round trip, the signature, the nonce written to the cache store, Laravel's
per-request work in the worker), not the method. Calls at once share it out over the workers; a
batch costs it once. For a handler that makes many small calls, the batch is the fastest way, so
the bridge has one (`PhpBridge::call_batch`, `POST batch`); for a few calls, or calls whose
method does real work, calls at once are close and keep their own retries and idempotency keys.

## What can cross the bridge

Only plain data crosses: JSON. Reflection and PHPDoc decide each exposed signature's types;
anything else fails `cognate:schema` (and the schema endpoint) with the parameter's name.

| PHP | JSON | Rust |
|---|---|---|
| `int`, `float`, `string`, `bool` | number, string, boolean | `i64`, `f64`, `String`, `bool` |
| `?T`, `T\|null` | `T` or `null` | `Option<T>` |
| `list<T>`, `T[]`, `array<int, T>` | array | `Vec<T>` |
| `array<string, T>` | object | `BTreeMap<String, T>` |
| `DateTimeInterface` and subclasses | RFC 3339 string | `String` |
| backed enum | its value | enum |
| Eloquent model with a morph alias | `{"type": alias, "id": key}` | `<Model>Ref`; PHP loads the model, `404 model_not_found` if it's gone |
| data class: every constructor parameter a public promoted property | object | struct |
| `void`, `null` return | `null` | `()` |

Refused, at schema time:

- Unions other than `T|null`, `mixed`, `object`, `iterable`, `callable` and closures.
- Resources, untyped parameters, and variadic or by-reference parameters.
- Array shapes, and a bare `array` without PHPDoc.
- Models without a morph alias, pure enums, and recursive data classes.

Arguments are checked strictly: a string isn't an integer, unknown and missing arguments are
`422 invalid_arguments`, and a model reference must have exactly `type` and `id`.

## The logged-in PHP user: `PhpUser`

The two apps keep separate session stores with different cookie names (until a session adapter
exists, see [compat.md](compat.md#sessions)). A user who logged in on a PHP page is therefore a
guest to the Rust app's own `Auth`. `PhpUser` asks the PHP app instead:

```rust
async fn me(user: PhpUser) -> String { user.id_string() }          // 401 for a guest
async fn home(user: Option<PhpUser>) -> &'static str { "..." }     // None for a guest
```

- It runs once per request: the answer is cached in the request, whatever the number of
  extractors.
- It forwards only the PHP session cookie, cookies named like a session ID, which the `cookie`
  session driver uses, and remember-me cookies (`remember_<guard>_<sha1>`). It percent-decodes
  them, because Laravel Rust's `EncryptCookies` re-encodes the values it decrypted.
- A request with neither a PHP session cookie nor a remember-me cookie is a guest, and no call
  is made.
- When the bridge fails, the request fails (`502`). A bridge failure never turns into a guest.

On the PHP side, `POST /_cognate-bridge/auth/user` decrypts the cookies with the app's own
`EncryptCookies` if Rust sent them still encrypted. It reads the session from a copy of the
configured store, so nothing is written back: no flash data is aged and the session's lifetime
isn't extended. It works with every session driver and with `SESSION_ENCRYPT`. It honors
`AuthenticateSession`'s password hash, so a session from before a password change is a guest.

Without a user in the session, it reads the guard's remember-me cookie the way
`SessionGuard::userFromRecaller()` does (the user provider's `retrieveByToken`, then the
cookie's password hash against the user's), but without logging the user in: no session is
written, no `Login` event fires and the token isn't cycled, so the PHP app logs the user in from
the same cookie on their next PHP page, as before. A forged token, another user's ID, a password
changed since, or a cookie encrypted under another key is a guest. A session that has a user
wins over the cookie, and one from before a password change stays a guest.

`PhpUser` asks about one guard: `COGNATE_BRIDGE_GUARD`, or PHP's first allowed one. For an app
with several session guards (an admin guard next to the users'),
`PhpBridge::user_on_guard(cookie_header, guard)` asks about another one; the guard must be listed
in `cognate-bridge.auth.guards` (`403 guard_not_allowed` otherwise). The generators use it for
`Auth::guard('name')->check()` on a guard only PHP logs users in to
([generate.md](generate.md#a-second-session-guard-authguardname)).

The answer is `{type, id, attributes, via}`. `attributes` holds only
`cognate-bridge.auth.attributes` (default `name`, `email`), minus the model's `$hidden`, so
`password` never crosses even when it is listed. `via` is `session` or `remember`.

**In a differential-test replay** (`cargo cognate diff`, v0.11) the recorded test may have acted
as a user on such a guard. The generated replay shim then puts a `ReplayActAs` on the request,
and `PhpBridge::user_on_guard_replayed` sends it in the signed body:
`"replay": {"act_as": "<guard>:<id>", "token": "<the replay copy's token>"}`. PHP answers with
that user (loaded by the guard's provider, `via: replay`) only when its own replay shim
(`Cognate\Diff\ActAs`) is bound, that is in a replay copy (`COGNATE_DIFF_REPLAY=1`, not production,
a valid `.cognate-diff-replay` marker), and only with that copy's token (constant-time compare),
on the guard asked about. Anywhere else the field is refused with `403 replay_not_allowed` and
logged, so it can't do anything in a real installation.

## Writing the PHP session: `session_write`

The two apps keep separate sessions ([compat.md](compat.md#sessions)). When a route the Rust app
now serves wrote the PHP session (an admin leaves an impersonation and the PHP panel must stop
acting for the user), the Rust handler writes it through the bridge (v0.11; the generators wire it,
[generate.md](generate.md#a-write-to-the-php-apps-session-session_write-v011)):

```rust
let written = bridge
    .session_write(&cookie_header, serde_json::json!([
        { "op": "forget", "keys": ["acting_for"] },
        { "op": "regenerate", "destroy": false },
    ]))
    .await?;
if let Some(cookie) = written.cookie {
    response.headers_mut().append(SET_COOKIE, cookie.header_value()?);
}
```

`POST /_cognate-bridge/session/write`, body `{"cookies": {name: value}, "ops": [op, ...], "client"?: {ip, user_agent}}`, each op one
of `{"op": "put", "key", "value"}`, `{"op": "forget", "keys": [..]}`,
`{"op": "regenerate", "destroy": bool}` and `{"op": "migrate", "destroy": bool}`, applied in
order and saved once. The answer is `{"cookie": null | {"name", "header"}}`.

What a redirect leaves for the next page has ops of its own: `{"op": "flash", "values": {..}}`
(`->with()`; each key listed, exactly, in `cognate-bridge.session.flash`), `{"op": "input",
"values": {..}}` (`->withInput()`) and `{"op": "errors", "bag", "values": {field: [text, ..]}}`
(`->withErrors()`), each at most `cognate-bridge.session.max_flash` bytes (1 MiB). PHP stores the input
as it gets it, but for one with `"refused": [name, ...]`, a refused form's: the caller left those names
out, and PHP leaves out the others the app's exception handler never flashes (`$dontFlash`).
`{"op": "intended", "url"}` keeps the page a guest comes back to after the login
(`redirect()->guest()`), and `{"op": "pull_intended"}` takes it out (`redirect()->intended()`): both write
`url.intended`, which no `put` may name.

`"close": true` makes the write the one save at the end of a request whose touch held the session
(below): `ops` may then be empty, `previous` is kept as the touch keeps it, and the answer also has the
session's `id` and `token`. `flash_seen` is what the touch answered under that name: only that ages, and
what another request flashed in between stays for its page, unless both have the same name. The action
has run by then, so the size limits here don't apply (the body's is `cognate-bridge.forward.max_body`), and
the keys were checked at the touch (`writes`, `flashes`). What can still fail is the call itself: when PHP
can't be reached between the touch and the close, the answer is `502`, what the action wrote in the
database stays, and the session keeps what it had. The generated app doesn't repeat the call: PHP may have
saved it.

- **The allow list.** Every key a `put` or `forget` names must be listed, exactly, in
  `cognate-bridge.session.keys`. One that isn't refuses the whole write with
  `403 session_key_not_allowed` before anything is written, and the refusal is logged. There is
  no pattern and no wildcard, and nothing writes every key (`flush()`, `invalidate()`). The
  generator lists the keys it proved from the PHP code, with `file:line`, in
  `cognate/php/cognate-bridge.php`; a key it can't prove (computed at run time) isn't wired: it goes
  to `cognate/review.json` for the code owner.
- **Values.** Null, booleans, numbers, text, and lists and maps of those (what
  `json_decode(.., true)` gives), at most `cognate-bridge.session.max_value` bytes (16 KiB) each as
  JSON (`413 session_value_too_large`), but in a close. No object and no serialized PHP. The
  body is decoded only after the signature passed.
- **Which session.** The one the browser's PHP session cookie names (decrypted with the app's own
  `EncryptCookies` when it arrives encrypted, as `auth/user` does), never an ID from the body.
  Without one, a write that only forgets does nothing (PHP's session for that request would have
  been new and empty), and any other write starts a session, as `StartSession` would.
- **PHP's semantics.** The write runs on a copy of the configured store: `Store::put()`,
  `forget()`, `regenerate()` (`migrate()` plus a new CSRF token) and `migrate()`, then one
  `save()`, which ages flash data as the PHP request would have. Every session driver but
  `cookie` works (`500 session_driver_unsupported`: that driver keeps the data in the cookie,
  which the bridge doesn't write). When the session's ID changed, `cookie` is the cookie
  `StartSession::addCookieToResponse()` would set (name, path, domain, `secure`, `http_only`,
  `same_site`, `partitioned`, the lifetime), with the plain ID; the Rust app's `web` group
  `EncryptCookies` encrypts it on the way out, as PHP's does with the same `APP_KEY`
  ([compat.md](compat.md#cookies)). The client checks that it sets the PHP session cookie to a
  40-character ID.
- **Never repeated.** A timeout may mean PHP saved the write, so the client doesn't retry it.

**Threat model.** The endpoint is one of the bridge's, behind the same defenses
([Security model](#security-model)): only on the bridge's transport (a Unix socket, loopback or
an allowed CIDR, no forwarding header), signed with the bridge key over the method, the endpoint,
a timestamp (30 s window) and a nonce (accepted once), and never reachable through the app's
routes. What a caller holding the bridge key can do with it: write the allowed keys, with plain
values, into any session whose cookie it holds (or into a new one), and give any such session a
new ID. It can't read a session (the answer is the cookie only), can't write a key the allow list
doesn't name (the session guards' login keys, `_token`, `password_hash_*` are writable only when
the app's own code writes them and the generator proved it), can't name a session by ID, and
can't store an object, so no PHP deserialization follows from it. A stolen bridge key already
allows calling every exposed method as any user ([Security model](#security-model)); this
endpoint adds only the keys the app's own routes write. Keep the allow list to what the
generated `cognate-bridge.php` lists.

## PHP's session on the web routes: `session/touch`

For both `session/touch` and `session/write`, generated applications include a signed
`client` object with the browser's IP address and user agent. The target resolves the
address with the application's trusted proxy settings before calling PHP. With database
sessions Laravel writes these values to the session row and gets the user ID from
the session's guard. The client cannot supply a user ID. Older callers can omit
`client`, in which case the address is null and the user agent is empty.

On every request of the `web` group, Laravel's `StartSession` starts the PHP session the
browser's cookie names (or a new one), saves it again after the action and sends its cookie back
with the response, whatever the response is; the CSRF middleware sends `XSRF-TOKEN` with it. A
route the Rust app answers does the same through the bridge, so the PHP session the browser uses
stays alive (its cookie's expiry slides, its `last_activity` moves) and the CSRF token PHP's
pages hand out is the one the Rust app checks (the generators wire it,
[generate.md](generate.md#phps-session-and-csrf-check-on-the-web-routes)). That is at least one bridge call per
request, so a light page can be slower than PHP's own; an `api` route without a session doesn't make it. Serve
the PHP side in [worker mode](#performance): each call is then answered without booting Laravel again:

```rust
let touched = bridge.session_touch(&cookie_header, previous_url).await?;
// touched.id, touched.token: the session's ID and CSRF token (None without a session driver)
// touched.started: the browser's cookie named no valid session, this one is new
// touched.config: the session cookie's settings (name, lifetime, expire_on_close, path,
//                 domain, secure, http_only, same_site, partitioned)
// touched.xsrf: the web group's CSRF middleware adds XSRF-TOKEN (shouldAddXsrfTokenCookie())
// touched.flash_consumed: the session held a flash for this request, which the touch aged
```

`POST /_cognate-bridge/session/touch`, body `{"cookies": {name: value}, "previous": null | {"url",
"route"}, "peek_flash"?: bool, "client"?: {ip, user_agent}, "user"?: guard,
"end"?: bool, "intended"?: url, "flash"?: [key, ...], "hold"?: bool, "hold_for"?: ["flash" | "previous", ...], "writes"?: [key, ...],
"flashes"?: [key, ...], "read_previous"?: bool, "read_intended"?: bool, "login"?: "now" | "later"}`. The answer is `{"id", "token", "started", "config": null |
{"cookie", "lifetime", "expire_on_close", "path", "domain", "secure", "http_only", "same_site",
"partitioned"}, "xsrf", "flash_consumed", "flash_pending", "user"?, "flash"?, "flash_seen"?, "previous_url"?, "intended_url"?, "intended_kept"?, "released"?, "held"?, "next_token"?, "kept"?}`, and nothing else of the session.

- **Which session.** The one the browser's PHP session cookie names (decrypted with the app's own
  `EncryptCookies` when it arrives encrypted), never an ID from the body; without a valid one, a
  new session with a new CSRF token (`StartSession::getSession`, `Store::setId`, `Store::start`).
  PHP can reuse a well-formed ID after expiry or a missing store entry. The separate
  [native Rust session](compat.md#sessions) gets a fresh ID in those cases.
- **What PHP does to it**, as `StartSession` does for its own requests: the garbage collection
  lottery (`collectGarbage`), the previous URL and route name when the Rust app sends them (it
  does when `storeCurrentUrl` would keep them: a `GET` on a route, not AJAX, not a prefetch), then
  `Store::save()`: the database handler's `last_activity`, the file handler's file. One difference is
  meant: when the lottery deletes this session's own expired row, Laravel's database handler updates a
  row that is gone and loses the new session, unless a login gives it another ID; the touch saves it.
- **What comes back.** The ID and the token (40 ASCII letters and digits, checked by the client),
  whether the session is new, the session cookie's settings from `config('session')`, and whether
  the `web` group's CSRF middleware sends `XSRF-TOKEN` (its `shouldAddXsrfTokenCookie()`; the
  middleware is Laravel 13's `PreventRequestForgery` or Laravel 12's `ValidateCsrfToken` or
  `VerifyCsrfToken`, or the app's subclass of one). The CSRF middleware's own configuration
  (excluded paths, `originOnly`, `allowSameSite`) stays in PHP: the generator reads it from the
  app's code. No session attribute leaves PHP (a test asserts the exact key set, and that a
  stored value, the login key and `_previous` aren't in the answer).
- **Who is logged in** (`"user": "web"`, the name of a session guard; `client` is then required).
  The answer's `user` is `{"id", "ask", "password": {"hash", "mac"} | null, "ended"?}`: the key the
  session holds for that guard, without the user's row, which the generated app reads itself. One
  call to PHP then answers for the session and its user. `"ask": true` says that the session alone
  doesn't decide (a remember-me cookie without `login`, a guard or provider that isn't Laravel's own, a peek), and
  the app asks `auth/user`, as it does for a row it can't find. It is a guest only when `id` is
  `null` and `ask` is `false`; a user PHP names whose row the app hasn't got is a `500`.
  `password` is there when the `web` group runs `AuthenticateSession`: what the session keeps of the
  user's password hash (`mac`: as an HMAC under `APP_KEY`). A session with a login and no hash, as an older Laravel's
  login leaves it, gets the user's in this touch, a held one too, as `AuthenticateSession` puts it there on the next
  page. When it isn't the row's, the app sends
  the touch again with `"end": true`: PHP compares the two itself, ends the session as
  `AuthenticateSession` does, and says `"ended": true`; the page then answers PHP's
  `AuthenticationException`. It says so too when another request ended the session between the two
  touches, as PHP goes by the copy it read. When the other request kept the login with the new password's
  hash instead, the session is good and this request goes on as its user, as if it had come a moment later;
  PHP would end it by its older copy. PHP keeps `intended`, the page the visitor asked for, in the session it
  ended, and `forget` names the remember-me cookie to delete. The body names a guard, never a user. An older bridge package leaves
  `user` out: an app whose `web` group runs `AuthenticateSession` then answers `502`, any other
  asks `auth/user`.
- **A remembered visitor** (`"login"`, only with `user`). In PHP a remember-me cookie logs its user in
  when a request first asks who is logged in, and the session then gets another ID and another token. A
  request that never asks logs nobody in. The generated app does the same, with no more calls:
  - `"login": "now"`, for a page that certainly asks (`auth`, `guest`, `verified`, or a `web` group with
    `AuthenticateSession`) and doesn't write the session: PHP logs the user in with this touch, and the
    answer is the new session.
  - `"login": "later"`, for any other request. When the cookie would log a user in, PHP saves nothing and
    answers `"held": true`, the user in `user`, `next_token`, the random token the session gets with the
    login, and `kept`: that token and the session's data, encrypted with `app.key` for this session and
    this cookie. The handler or its view marks the request when it asks, and prints `next_token` from
    there on. The close starts with `{"op": "remembered", "kept", "login": bool}`, where `login` says the
    page asked, and PHP checks the cookie again. No user and no readable token is taken from the body,
    and a `kept` of another session or cookie is `400`. It is good for 300 seconds: a request that took longer
    is refused, `409 kept_expired`, after its action has run, and nothing of it is saved in the session.
  - When another request with the same cookies logs the visitor in between the two calls, the old session
    is gone. Laravel still has it in memory and saves its data in the session it makes; the close takes
    the data from `kept`. Both requests then have their own session with the visitor's data, as in PHP.
    A third request with the old cookie may have started an empty session under the old ID by then: its
    token isn't the held session's, so the close takes the data from `kept` there too.
  - When another request only changes the session's data in between, the close keeps that and adds what this
    request wrote; Laravel would write the older copy it has in memory over it.
  - When the visitor logs out in between, nothing comes back: `Auth::logout()` changes the remember token,
    the cookie logs nobody in, and the close starts an empty session. PHP would write its copy again.
    `kept` never has a login in it either: the keys of other session guards, the password hashes and
    `auth.password_confirmed_at` stay out, so after a race a login of another guard has to be made again.
    `Auth::logoutCurrentDevice()` leaves the token as it is: a request that still has the cookie is then
    logged in, in PHP too.
  - `kept` takes at most half of `cognate-bridge.max_body` (1 MiB by default, so about 290 KB of session
    data). A larger session isn't kept, and nothing is cut off: the request works as any other, and only
    when another request has moved that session meanwhile the close is refused, `409 session_moved`. The
    action has run by then, and the page answers an error, never one with an emptied session.
  - A session without a login can still keep the password hash of an earlier one. Where the `web` group runs
    `AuthenticateSession`, Laravel logs the user in from the cookie and then ends the session when that
    hash isn't the user's. The touch logs nobody in then, and answers the hash in `password`; the app finds
    the difference and asks with `"end": true`, as for any other session from before a password change.
  - A remember-me cookie holds the user's password hash too. Laravel's guard compares it from 12.69.0 and 13.30.1
    on, and the cookie then logs nobody in after a password change. On an older version only `AuthenticateSession`
    compares it, and ends the session. The bridge does the same: the touch logs nobody in and answers an empty
    hash in `password`, which is no user's, and the app asks with `"end": true`; a close logs nobody in.
    Where such a version runs without `AuthenticateSession`, the cookie outlives the password, in PHP and here.
  - A user without a password is logged in without a password hash in the session, as `AuthenticateSession`
    leaves such a user alone.
  - When the cookie stops being good between the two calls (a changed password, a logout elsewhere), the
    close logs nobody in and saves the session without a login. The page is answered all the same, as it
    was made for a user who was good when it asked; the browser keeps its old session cookie, the next
    request is a guest's, and a form of that page is refused (`419`). PHP, which logs in at the
    question, would still have logged the visitor in. What the handler wrote and flashed is saved in that session
    without a login all the same, under its old ID: the browser's next page shows the flash.

  A cookie that logs nobody in makes a guest (`id` null, `ask` false). Laravel's own guard decides each
  time, with the app's provider.
  **The listeners of `Login` run later than in PHP** with `later`: in the close, after the action and its
  view, and not at the question. What such a listener writes, to the database or the session, isn't
  there yet while the page is made. With `now` it is. A listener that throws makes the answer an error after the
  action has run.
  Without `login` nobody is logged in, and `ask` is true as before.
  Laravel's database handler asks who is logged in by itself while it saves. A visitor no page asked
  about is then in the row's `user_id`, and `Login` fires, though the session stays without a login. The
  bridge's save does that too.
- **The pages a redirect goes to.** With `"read_previous": true` the answer has `previous_url`, the last page
  the session saw before this request (`url()->previous()` without a `Referer`), and with
  `"read_intended": true` `intended_url` (`url.intended`); an empty text for none. An older bridge
  package leaves them out, and the client then answers `502`. `intended` without `end` is kept as
  `url.intended` for a visitor who is certainly a guest (`id` null, `ask` false), unless the session is
  held; `intended_kept` says whether it was.
- **The flash.** `flash_consumed` says the session held a flash for this request (`_flash.old`
  wasn't empty). The save ages it as PHP's own save does (`Store::save`, Laravel 13.45
  `Session/Store.php:181-185`): this request consumed it, as the request that follows a redirect
  with a flash does in PHP. With `"flash": [key, ..]` the answer has `flash`, the values of those keys
  this request was flashed: `_old_input`, `errors` (the messages by bag and field) and the keys of
  `cognate-bridge.session.flash`; any other key is `403 session_key_not_allowed`. An object, or a value the
  session keeps under such a key without a flash, isn't told: the answer then has no `flash`, and
  `flash_consumed` is true. A page that may show a flash it wasn't told answers `500` instead ([generate.md](generate.md#phps-session-and-csrf-check-on-the-web-routes),
  fail closed). Its session cookie goes out with the error, as the touch may have logged a remembered visitor in
  and given the session another ID.
- **A held session** (`"hold": true`), for a request that may write it. Laravel saves the session once,
  after the action and its error page (`StartSession::handleStatefulRequest`), so the touch opens the
  session and answers, and saves nothing; `session/write` with `close` saves it. A new session is the
  exception: it is saved at once, since its token exists nowhere else. When the request fails between
  the two calls, the session stays as it was. `writes` and `flashes` are the keys
  the request may put or forget, and flash; one the PHP app doesn't list is `403
  session_key_not_allowed` here, before the action. `flash_seen` in the answer is the names of what was
  flashed for this request; the close sends it back.
- **Held for what is there** (`"hold_for": ["flash", "previous"]`, only with `hold`), for a page that writes
  nothing and may still [leave the request to PHP](generate.md#routes-left-to-php). It names what PHP would miss if
  the touch had saved the session: `flash`, what the session was flashed, and `previous`, the page before this one
  (the caller names it when the browser sent no `Referer`; the session has it to lose when `previous` in the body is
  another page). Where the session has one of them it is held as above. Otherwise the touch saves it, as without
  `hold`, and answers `"released": true`: no close follows, so the page is one call. A new session is
  saved at once too, but not one that has expired: the browser still names it, so PHP would find this page as the one before. A visitor whose remember-me cookie logs a user in, or may, stays held. An older bridge package doesn't know the field and holds
  the session every time, and the caller closes it unless the answer says `released`.
- **Another request ended the session meanwhile**, while this one runs. The answer has the same status and the
  same redirect as PHP's, and nobody is logged in by it. What is left in the session differs, on purpose: PHP
  saves the copy it read, and the bridge keeps what the other request left.
  - *A login or a logout elsewhere* gives the session another ID and deletes the old one. The close starts an
    empty session under the old ID: a guest's, with a new token, which `XSRF-TOKEN` carries, and what this
    request wrote (a value, a flash, the page for `redirect()->intended()`). In PHP the database driver updates a
    row that is gone: nothing is kept, `XSRF-TOKEN` has the token of the deleted session, and the browser's
    next request starts an empty session. The file driver writes the file again and so brings the old session
    back, its login too. A form printed before is refused (`419`) here and with the database driver.
  - *Another token* (`regenerateToken()`). A page whose touch saved the session has the token from before it ran. When
    it took 250 ms or more and the browser has that token already, it sends no `XSRF-TOKEN`, so that it doesn't put
    the old one back over a newer one. In a faster page, or where the browser had another token, that can still
    happen: the next form answers `419` until the browser loads another page. PHP writes the old token back into the
    session too.
  - *A password changed elsewhere*, where the `web` group runs `AuthenticateSession` and another request has
    already ended the session under the same ID. This request ends too and goes to the login page. PHP empties
    the session once more by its older copy: it is left without a token and a previous page until the next
    request. Here the token and the previous page of the other request stay, and `XSRF-TOKEN` has that token.
- **A peek** (`"peek_flash": true`; anything but a boolean is `400`). Behind the connector
  ([connector.md](connector.md)), for a request it holds whole on a route that may show the
  flash, the generated app (Rust or Go) only peeks: when the session holds a flash for this
  request, the touch changes nothing (no garbage collection, no previous URL, no save, so the
  flash isn't aged) and answers `{"id": null, "token": null, "started": false, "config": null, "xsrf": false,
  "flash_consumed": false, "flash_pending": true}`. The app then answers the connector with a
  signed reroute, and PHP answers the request with its flash. Without a flash, a peek is a plain
  touch (`flash_pending: false`). The Rust and Go clients refuse a pending flash that comes with a
  session.
- **No session driver** (`session.driver` null): `{"id": null, "token": null, "started": false,
  "config": null, "xsrf": false, "flash_consumed": false, "flash_pending": false}`, and no cookie,
  as `StartSession` sets
  none. The `cookie` driver
  keeps the data in the cookie, which the bridge doesn't write: `500 session_driver_unsupported`.
- **Never repeated.** A touch saves the session, so the client doesn't retry it on a timeout.

**Threat model.** The endpoint is one of the bridge's, behind the same defenses
([Security model](#security-model)): the bridge's transport only, signed over the method, the
endpoint, a timestamp and a nonce. What a caller holding the bridge key can do with it: learn the
ID and the CSRF token of a session whose cookie it already holds (or start a new session), and
keep that session alive, and learn the page it saw last and the one its visitor was sent to the login
from, or set the latter. It can't name a session by ID, can't read or write the rest of its data,
and learns nothing of the CSRF middleware's configuration. A stolen bridge key already allows
every exposed call as any user; this adds the token of a session the caller has the cookie of.

## Guardrails

- **Timeouts.** `COGNATE_BRIDGE_TIMEOUT` covers a call end to end, and must be shorter than PHP's
  `max_execution_time`, so the client gives up before PHP kills the call halfway. The boot check
  enforces this.
- **Concurrency.** At most `COGNATE_BRIDGE_MAX_CONCURRENCY` calls are in flight. Size it to the
  PHP workers. A call that can't get a slot within `COGNATE_BRIDGE_QUEUE_TIMEOUT` fails with
  `Timeout { queued: true }` and never reaches PHP.
- **Retries.** Only for idempotent calls (`#[Expose(idempotent: true)]`) and calls with an
  `Idempotency-Key`. They happen after a transport error, a timeout or a `503`, with backoff and
  a new signature and nonce each time. Other calls are never repeated: a timeout may mean PHP
  did the work.
- **Idempotency keys.** `CallOptions::idempotency_key("order-7-attach")` makes PHP run the call
  once per key for `cognate-bridge.idempotency_ttl` seconds (default 600). Repeats get the first
  outcome, with `Idempotent-Replayed: true`. The same key with different arguments is
  `422 idempotency_key_reused`, and a repeat while the first call is still running is
  `409 idempotency_in_progress`.
- **Sizes.** Requests over `cognate-bridge.max_body` (1 MiB) get `413`. Responses over
  `COGNATE_BRIDGE_MAX_RESPONSE` fail on the client.

## Security model

An endpoint that calls PHP methods is remote code execution if it accepts the wrong request. The
bridge's defenses, each covered by a test in
[`BridgeSecurityTest`](../examples/medialibrary/php/tests/Feature/BridgeSecurityTest.php):

1. **Off by default.** Without `COGNATE_BRIDGE_ENABLED=true`, no `/_cognate-bridge` route exists. With
   it, a request without the signature headers gets the same `404` as a path the app doesn't
   have, whatever its address or headers, so nothing shows the bridge to a caller without the key.
2. **Transport.** Only Unix-socket peers and loopback (`127.0.0.0/8`, `::1`) are accepted, plus
   CIDRs you add to `cognate-bridge.allow`. The check reads the raw `REMOTE_ADDR`, never
   `$request->ip()`, so `TrustProxies` can't widen it. A request with any forwarding header
   (`X-Forwarded-For`, `Forwarded`, `X-Real-IP`, ...) is refused with `403`, even from loopback,
   because it came through a proxy.
3. **Signature.** Every request carries an HMAC-SHA256 over the method, the endpoint, a
   timestamp, a nonce and the body's hash. The key is derived from `APP_KEY` with its own context
   (`HMAC-SHA256(APP_KEY bytes, "cognate-bridge/v1")`), so it signs nothing else and nothing else
   signs for it. `APP_PREVIOUS_KEYS` still verify during a key rotation. Unsigned, malformed,
   expired (more than `max_skew`, 30 s, away) and mis-signed requests get `401`.
4. **Replay.** A nonce is accepted once within twice the skew window. The nonce store must be a
   persistent, shared cache; the bridge refuses to run on the `array` or `null` store
   (`500 bridge_misconfigured`).
5. **Allow list.** Only classes listed in `cognate-bridge.services` that carry `#[Expose]`, and
   only their public, non-static methods that carry `#[Expose]`, can be called. The client names
   a service and a method from the schema. There is no `call_user_func`, no `new $class` and no
   class name from the request. Anything else is `404 not_exposed`, with the same answer whether
   the name exists or not.
6. **No leaks.** Error responses carry a code, a fixed message, the exception class and a trace
   ID, never the exception's message, a file path or a stack trace, even with `APP_DEBUG=true`.
   A method's message reaches Rust only when its exception implements
   `Cognate\Bridge\PublicException`. The full exception goes to the PHP app's log under
   `cognate_trace_id`.
7. **Signed responses.** PHP signs every response to a verified request, bound to its nonce, and
   the client refuses unsigned or mis-signed success responses.
8. **Forwarded requests** (`http_forward`) go through 1 to 4 too, with their own signing context
   (`cognate-bridge/v1/forward`) over the method, the target and the envelope. PHP takes the
   client's address, scheme and host only from the signed envelope; a request that carries any
   forwarding header is refused (`403`), so neither the browser nor a proxy can choose them.
   Only paths under `cognate-bridge.forward.prefixes` (default: none) are forwarded, compared
   after percent-decoding as the router matches them, unless the forward names the connector's
   signed routing table: then only a route the table gives PHP (matched again by PHP's own
   router before its middleware runs) or a fallback; or names one route: then only a route
   `cognate-bridge.forward.routes` (default: none) lists, matched again in the same way. `.` and `..` segments are `400`, and the
   bridge's own prefix is never forwarded. The body isn't signed, because it is streamed: its
   length is in the envelope and must match `Content-Length` (no chunked bodies). PHP's answer
   carries a signature over the nonce and the status; the Rust app refuses an unsigned one
   (`502`) and strips the signature before the browser sees the response.
9. **Contexts** are named in the signed body of a call or in the signed envelope of a forward,
   never in a header. Only contexts listed in `cognate-bridge.contexts` exist; IDs are checked
   against `[A-Za-z0-9_.:@-]{1,191}`; an unknown ID is `404 context_not_found` before the method
   runs; `describe` never returns credentials (see [`tenant_context`](#tenant_context-php-decides-the-tenant)).
10. **Adapters** expose only the calls in their manifest, through the same allow list; their
    grammar has no expressions, and `inbox_file` arguments can't leave the inbox.
11. **The acting user** is named only in the signed body, only on an allowed guard, loaded by
    the guard's provider, set for the call only, and never becomes a guest when it doesn't exist
    ([`acting_as`](#calls-as-the-php-user-acting_as)).
12. **Files** sent with a call must match the size and SHA-256 the signed part gives; a
    download's bytes are signed with its metadata, and the Rust side fails a download whose bytes
    differ ([Files](#files-uploads-and-downloads)).
13. **Queued calls** carry an envelope PHP signed when it pushed the job; the worker checks it
    before running anything, runs a completed job ID once, and stops at `expires_at`
    ([Queued calls](#queued-calls-bridgejob)).
14. **Callbacks** to the Rust app have their own signing context, window and nonce, go only to
    names the Rust app registered, from an allowed transport, and are refused while the Rust app
    waits for the request that would send them (re-entry)
    ([Callbacks](#signed-php--rust-callbacks)).
15. **Session writes** (`session/write`) take only the keys `cognate-bridge.session.keys` lists,
    one by one, and plain values (a flash the keys of `cognate-bridge.session.flash`), and write the session the browser's cookie names, never one
    the body picks ([Writing the PHP session](#writing-the-php-session-session_write)).
16. **A session touch** (`session/touch`) answers only the ID and CSRF token of the session the
    browser's cookie names (or a new one), the session cookie's settings, and, when asked, the key of
    its user and the flash under the listed keys: never the session's other data, never a session the body names
    ([PHP's session on the web routes](#phps-session-on-the-web-routes-sessiontouch)).
17. **A replay's act-as** in `auth/user` is answered only in a differential-test replay copy,
    with its own token ([`PhpUser`](#the-logged-in-php-user-phpuser)).

What the bridge doesn't do:

- **Authorization of calls.** Exposed methods (adapters included) run without the routes' auth
  middleware: anything holding `APP_KEY` on an allowed transport may call them, as any user it
  names. Expose narrow methods that take what they need, and check permissions inside them
  (gates, policies, `#[Expose(actingAs: 'required')]`): with `acting_as`, they see the user the
  Rust app's `PhpUser` found. Forwarded requests are different: they run through the route's
  own middleware, so the PHP app's auth, policies and CSRF apply to them as before.
- **Path safety.** It doesn't sanitize paths you take as arguments. The example's
  `MediaService::add` confines its `path` to the shared inbox directory.
- **Encryption on the wire.** It relies on the transport being local (a socket or loopback) or a
  private network you trust.

## Protocol `cognate.bridge/1`

All endpoints are under `/{prefix}` (default `/_cognate-bridge`). Requests and responses are JSON
(`application/json`, UTF-8).

| Endpoint | Body | Result |
|---|---|---|
| `GET health` | none | `{protocol, package, php, laravel, sapi, schema_digest, max_execution_time, session_cookie}` |
| `GET schema` | none | the schema document |
| `POST call` | `{"service": "media", "method": "add", "args": {...}}` | the method's result |
| `POST auth/user` | `{"cookies": {name: value}, "guard"?: "web", "replay"?: {act_as, token}}` | `{"user": {type, id, attributes, via} \| null}` |
| `POST session/write` | `{"cookies": {name: value}, "ops": [{op, key?, value?, keys?, destroy?, values?, bag?}, ...], "client"?: {ip, user_agent}, "close"?: bool, "previous"?: null \| {"url", "route"}}` | `{"cookie": {name, header} \| null, "id"?, "token"?}` |
| `POST session/touch` | `{"cookies": {name: value}, "previous"?: null \| {"url", "route"}, "peek_flash"?: bool, "client"?: {ip, user_agent}, "user"?: guard, "end"?: bool, "intended"?: url, "flash"?: [key, ...], "hold"?: bool, "hold_for"?: ["flash" \| "previous", ...], "writes"?: [key, ...], "flashes"?: [key, ...], "read_previous"?: bool, "read_intended"?: bool}` | `{"id", "token", "started", "config": {cookie, lifetime, expire_on_close, path, domain, secure, http_only, same_site, partitioned} \| null, "xsrf", "flash_consumed", "flash_pending", "user"?: {id, ask, password, ended?, forget?}, "flash"?: {key: value}, "flash_seen"?: [key, ...], "released"?: bool, "previous_url"?: text, "intended_url"?: text, "intended_kept"?: bool}` |
| `POST context/resolve` | `{"context": "tenant", "by": "domain", "value": "acme.example.com"}` | `{"context": {name, id, data} \| null}` |
| `POST queue/dispatch` | a call, plus `"job": {queue?, delay?, tries?, timeout?, backoff?, callback?}`; `Idempotency-Key` required | `{"job", "connection", "queue", "expires_at"}` |
| `POST batch` | `{"calls": [call, ...]}`, at most `cognate-bridge.max_batch` (100); no files, no Download results, no `Idempotency-Key` | `[{"status", "ok": true, "result"} \| {"status", "ok": false, "error"}, ...]`, in order; one call failing doesn't stop the others, nothing is rolled back |
| any method, `forward{target}` | the browser's body, streamed | the PHP app's own answer, streamed (see below) |

`POST call` takes an optional `"context": {"tenant": "acme"}` next to `service`, `method` and
`args`: the method runs in those contexts; and an optional `"acting_as": {"guard"?, "id"}`: it
runs as that user. A call with files is `multipart/form-data`: the JSON above is its `call` part
(the signed body), and each file a part its argument names
(`{"upload": {part, name, type, size, sha256}}`). A method that returns a `Download` answers with
its bytes (`application/octet-stream`, `X-Cognate-Bridge-Download`), errors staying JSON.

The Rust app has one endpoint of its own, for callbacks:
`POST /{prefix}/callback/{name}`, body `{"data", "id", "name", "sent_at"}`, answer
`{"ok": true, "result"}`.

### Signing

```
key        = HMAC-SHA256(key = APP_KEY bytes, message = "cognate-bridge/v1")
             (APP_KEY bytes: base64-decoded after a "base64:" prefix, else the raw string)

request    = "cognate-bridge/v1\n" METHOD "\n" ENDPOINT "\n" TIMESTAMP "\n" NONCE "\n" hex(SHA-256(body))
response   = "cognate-bridge/v1/response\n" NONCE "\n" STATUS "\n" hex(SHA-256(body))
signature  = lowercase hex HMAC-SHA256(key, request or response)
```

`ENDPOINT` is the path after the prefix (`health`, `schema`, `call`, `auth/user`, `session/write`,
`session/touch`, `context/resolve`, `queue/dispatch`, `batch`), so a signature for one endpoint is
useless on another.

The v0.3 additions, each under its own context:

```
download   = "cognate-bridge/v1/download\n" NONCE "\n" STATUS "\n" hex(SHA-256(X-Cognate-Bridge-Download)) "\n" hex(SHA-256(bytes))
job        = "cognate-bridge/v1/job\n" hex(SHA-256(envelope JSON))              (signed by PHP, checked by its worker)
callback   = "cognate-bridge/v1/callback\nPOST\ncallback/" NAME "\n" TIMESTAMP "\n" NONCE "\n" hex(SHA-256(body))
answer     = "cognate-bridge/v1/callback-response\n" NONCE "\n" STATUS "\n" hex(SHA-256(body))
```

A multipart call signs its `call` part with the request context above. The shared test vectors
cover the download and callback signatures.

Calls and forwards to a Laravel Rust or Laravel Go app that hosts packages for the others (a
*peer*, [bridge-peers.md](bridge-peers.md)) are signed with the same payloads under a key of the
peer's own audience, so a key of one audience signs nothing for another, nor for PHP:

```
peer key   = HMAC-SHA256(key = APP_KEY bytes, message = "cognate-bridge/v1/peer/" AUDIENCE)
             (AUDIENCE: laravel-go or laravel-rust)
```

The shared vectors' `peer` section has both keys and, per audience, the payloads above signed
with it.

Forwarded requests sign their envelope instead of their body, which is streamed:

```
envelope   = base64url, no padding, of a JSON object:
             {"context": {name: id}, "for": client IP, "host": host[:port], "length": bytes | null,
              "proto": "http" | "https"}
forward    = "cognate-bridge/v1/forward\n" METHOD "\n" TARGET "\n" TIMESTAMP "\n" NONCE "\n" hex(SHA-256(envelope))
answer     = "cognate-bridge/v1/forward-response\n" NONCE "\n" STATUS
```

A forward from the connector ([connector.md](connector.md)) adds keys that a forward without
them leaves out, so the bytes above don't change:

```
table      = {"version": n, "digest": "sha256:..."}   the signed routing table it matched with
route      = "GET|HEAD things/{thing}"                the PHP route it matched, or
fallback   = "unmatched" | "approx" | "prefix" | "reroute:flash_pending" | "reroute:input"
replayable = true | false                             whether the connector holds the whole body
replay.reconnect = true                               a differential replay after a database reset
```

PHP accepts such a forward only when the table is `cognate-bridge.connector.table` (or
`previous_table`), signed under `APP_KEY` (or `APP_PREVIOUS_KEYS`), the route is PHP's in it (or
the forward names a fallback), and its own router matches the rebuilt request to that route
before the route's middleware runs. Otherwise it answers a signed `409` whose
`X-Cognate-Directive` names `table_unknown`, `route_not_php` or `route_mismatch`:

```
table      = "cognate-connector/v1/table\n" DIGEST     (key: HMAC-SHA256(APP_KEY bytes, "cognate-connector/v1/table"))
directive  = "cognate-connector/v1/directive\n" NONCE "\n" STATUS "\n" hex(SHA-256(X-Cognate-Directive))
```

A generated app's forward by name ([`http_forward`](#http_forward-routes-a-package-owns)) has the `route` key alone, or
`fallback` (`approx`, `unmatched`) when PHP's router finds the route. PHP accepts it by
`cognate-bridge.forward.routes`. An answer PHP gives before its router matches a
route (maintenance mode, a global middleware's) is sent on as it is.

`TARGET` is the original path and query as the browser sent them (`/admin/users?page=2`); the
request goes to `/{prefix}/forward{TARGET}`, and PHP signs `TARGET` as it reads it from the
request URI. `METHOD` is the method the request is sent with, the one on its request line: PHP
checks it as the request's real method, not the one a form's `_method` field or an
`X-HTTP-Method-Override` header asks for. That override still applies when PHP routes the
rebuilt request, so a form that posts `_method=PATCH` reaches the PATCH route. The envelope travels in `X-Cognate-Bridge-Forward`; its keys may come in any order, because
the signature covers the header's bytes. The PHP and Rust test suites share fixed test vectors
from one file both read, [`php/tests/fixtures/bridge-vectors.json`](../php/tests/fixtures/bridge-vectors.json)
(`SignerVectorTest`, `protocol::tests`).

| Header | |
|---|---|
| `X-Cognate-Bridge-Timestamp` | Unix seconds |
| `X-Cognate-Bridge-Nonce` | 16 to 128 characters of `A-Z a-z 0-9 _ -` |
| `X-Cognate-Bridge-Signature` | the request's signature; on responses, the response's |
| `X-Cognate-Bridge-Schema` | optional: the digest the caller was generated from; a mismatch is `409 schema_mismatch` |
| `Idempotency-Key` | optional: `A-Z a-z 0-9 _ . : -`, up to 200 characters |
| `Idempotent-Replayed` | response: `true` when the outcome was replayed |
| `X-Cognate-Bridge-Forward` | forwarded requests: the envelope |
| `X-Cognate-Bridge-Download` | a Download answer: base64url of `{"length", "name", "type"}` |
| `X-Cognate-Bridge-Callback-Id` | callbacks: the callback's ID, the same on every resend |

Only responses to verified requests are signed. `401` and `403` answers, unknown endpoints and
errors raised before verification are unsigned. The client accepts an unsigned answer only as a
failure.

### Responses

```json
{"ok": true, "result": ...}
{"ok": false, "error": {"code": "invalid_arguments", "message": "args.post.id: expected an integer.", "exception": null, "trace_id": null, "details": null}}
```

| Status | Codes |
|---|---|
| 400 | `bad_request` (body isn't a JSON object; a forward's bad envelope, dot segment or body length) |
| 401 | `signature_missing`, `signature_invalid`, `signature_expired`, `nonce_reused`, `unauthenticated` (a method that needs a user, without `acting_as`) |
| 403 | `transport_not_allowed`, `guard_not_allowed`, `forbidden` (the method threw an `AuthorizationException`) |
| 404 | `not_exposed`, `model_not_found`, `not_found` (also: an unsigned request), `not_forwarded`, `context_unknown`, `context_not_found`, `acting_as_not_found` |
| 4xx, 5xx | `http_error` (the method called `abort()` or threw an `HttpExceptionInterface`: its status and message) |
| 405 | `method_not_allowed` |
| 409 | `schema_mismatch`, `idempotency_in_progress`, `session_moved`, `kept_expired` |
| 413 | `body_too_large` |
| 422 | `invalid_arguments`, `validation_failed` (the method threw a `ValidationException`; `details` holds its errors), `idempotency_key_reused`, `invalid_context`, `context_key_unknown`, `invalid_acting_as`, `idempotency_unsupported` (a Download or a batch with an `Idempotency-Key`), `not_queueable`, `not_batchable`, `invalid_job` |
| 500 | `application_error` (the method threw), `reentry_refused` (it sent a callback to the Rust app while the Rust app waits for it), `result_not_serializable`, `schema_invalid`, `bridge_misconfigured` (also: queued calls on `sync`), `internal_error` |
| 503 | `unavailable` (maintenance mode) |
| 504 | `deadline_exceeded` (a package host: the call's `scope.deadline` passed, or the call didn't finish in time) |
| 508 | `peer_loop` (a package host already waiting on the call, [bridge-peers.md](bridge-peers.md#call-chains)) |

A package host's error answers also carry `exception_chain`: the PHP class callers see, its
parents and its interfaces ([bridge-peers.md](bridge-peers.md#errors-and-exceptions-across-languages)).

### Schema

JSON Schema draft 2020-12, with `x-cognate-*` keys for what JSON Schema can't say:

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "protocol": "cognate.bridge/1",
  "services": {
    "media": {"methods": {"add": {
      "description": "Attach a file from the shared inbox to a post.",
      "idempotent": false,
      "params": {"type": "object", "properties": {...}, "required": ["post", "path"],
                 "additionalProperties": false, "x-cognate-order": ["post", "path", "collection"]},
      "returns": {"$ref": "#/$defs/MediaDto"}
    }}}
  },
  "$defs": {
    "PostRef": {"type": "object", "properties": {"type": {"const": "post"}, "id": {"type": "integer"}}, "x-cognate-model": "post", ...},
    "Priority": {"type": "integer", "enum": [1, 2, 3], "x-cognate-enum": "Priority", "x-cognate-cases": ["Low", "Normal", "High"]},
    "MediaDto": {"type": "object", "properties": {...}, "x-cognate-order": [...]}
  },
  "digest": "sha256:..."
}
```

The digest is `sha256:` and the SHA-256 of the canonical JSON of the document, without `digest`
and without any `description`, so documentation can change without breaking clients. Canonical
JSON sorts object keys bytewise, has no whitespace, and leaves `/` and non-ASCII characters
unescaped. PHP (`Canonical`) and Rust (`cognate_bridge_gen::canonical_json`) compute the same
bytes. The golden test checks it on the example's schema.

## Planned

- Typed queued calls in the generated clients (`php::reports(&*bridge).later().rebuild(..)`);
  today `PhpBridge::dispatch` takes the service, the method and JSON arguments.
- The generators writing the v0.3 manifest keys (`acting_as`, `upload`, `download`) for the
  constructs their reports leave to the bridge, and wrapping tenant routes in
  `cognate::with_context` ([the (b) table](#what-a-package-call-needs-from-the-bridge-the-generators-b-constructs)).
- S3 in the package matrix, once CI has an S3-compatible server.
- Batches in the generated clients (`php::batch(&*bridge).add(..)`); today `call_batch` takes
  `BatchCall`s with JSON arguments.

## Limitations

- `http_forward` speaks HTTP/1.1 to PHP: no WebSocket upgrade (Reverb, Livewire's streaming
  needs none), no `Expect: 100-continue`, no chunked request bodies to PHP (the client reads them
  up to the limit and sends a length).
- `fields` results only hold scalars.
- Re-entry (Rust → PHP → Rust in one call) isn't supported: a synchronous callback from inside a
  call or a forwarded request is refused; queue it.
- Uploads are held in memory on the Rust side while they are sent, and are bounded by PHP's
  `upload_max_filesize` and `post_max_size`. Queued calls take no files and return no Download.
- Laravel Rust 0.1.4 serves on TCP only, so the callback route sees a peer address; a Rust app
  behind a Unix socket server of its own allows `unix` in `COGNATE_BRIDGE_CALLBACK_ALLOW`.
- Callback nonces are per process with Laravel Rust's default `memory` cache store.
- `context_connection` has a pool for each PostgreSQL schema or MySQL database.
- Dates cross as strings: the generated type is `String`, holding RFC 3339.
- A `None` for an optional parameter leaves it out, so it can't pass an explicit `null` to a
  parameter that is both nullable and has a default.
- Laravel 12 and 13, PHP 8.3+, Laravel Rust 0.5.0, stancl/tenancy 3 for `StanclTenancy`.

## How it is tested

The [`bridge` workflow](../.github/workflows/bridge.yml) runs on Laravel 12 with PHP 8.3, and on
Laravel 13 with PHP 8.4; its `packages` job runs the [package matrix](#the-package-matrix) on
Laravel 13 with PHP 8.4:

- **PHP feature tests** in the example app: security (above), calls, strict arguments, model
  references, the type round trip, idempotency keys, the schema and its digest, the logged-in
  user on the `file`, `database` and `cookie` session drivers with and without
  `SESSION_ENCRYPT`, and the shared signature vectors (forward ones included).
  `ForwardTest`: the rebuilt request (address, scheme, host, query), unsigned forwards, prefixes,
  dot segments, a tampered envelope, target or method, replays, client claims in headers, body
  length and limit, sessions and uploads, redirects, cookies, `304`, contexts in the envelope.
  `ContextTest`: stancl tenants by ID, domain and an app resolver, calls in and out of a tenant,
  bad contexts, idempotency keys per tenant. `AdapterTest`: the generated adapter's schema, its
  calls, and inbox files that try to leave the inbox. `ActingAsTest`: a guest by default, the
  user for one call only, policies, a method that needs a user, unknown users and guards, a
  user named after signing or in a header, idempotency keys per user. `BridgeAuthTest`:
  remember-me cookies on every session driver, forged and outdated ones. `FilesTest`: uploads
  that are and aren't the signed file, the signature over the `call` part, string and streamed
  downloads with their signature. `QueueTest` (database queue, `queue:work`): one run and its
  signed `cognate.job` callback, a second dispatch with the same key, the same envelope pushed
  twice, a tampered and an expired job, retries then a failed callback, the acting user loaded
  again (and deleted), what dispatch refuses, `sync`, a callback the Rust app missed and sent
  again. `CallbackTest`: the signed callback and where it may go, unsigned and failed answers,
  re-entry from a call and from a forwarded request, a medialibrary conversion event inside a
  forwarded request that queues its callback. The diff harness's replay data in a forward
  envelope (`ForwardTest`). A batch's outcomes, one per call, and its limits (`BridgeCallTest`).
- **Rust tests**:
  - `HttpBridge` against a stand-in server over TCP and a Unix socket: signatures, PHP errors,
    unsigned and forged responses, timeouts, concurrency, retries, the response limit, cookie
    forwarding.
  - The provider and `PhpUser` in a Laravel Rust app.
  - The generator's golden test, which compiles the generated module and calls it.
  - The pool (one connection for ten calls; ten with `pool: false`), and `forward` against a
    stand-in server (`tests/forward.rs`): the signed envelope, dropped headers, every
    `Set-Cookie`, requests refused before sending, chunked bodies, a 20 MiB answer streamed past
    the call limit, unsigned answers, contexts.
  - The adapter generator's golden files and its refusals (`tests/adapters.rs`), `acting_as`,
    `upload` and `download` included.
  - `tests/calls_v03.rs`: the acting user in the signed body, multipart uploads named in the
    signed JSON, downloads streamed and refused when their bytes differ, dispatches with their
    idempotency key, calls inside `with_context`, a batch's outcomes in order.
  - `tests/callbacks.rs`: `callback_routes` in a Laravel Rust app: a signed callback and its
    signed answer, job outcomes, unlisted names, unsigned, proxied and non-loopback requests,
    old timestamps, signatures for another name, replayed nonces, allowed networks, a failing
    handler.
- **Freshness**: the committed schema fixture, the example's generated clients and its generated
  adapters must match what the PHP app and the manifest produce (`cognate:schema`,
  `bridge generate --check`, `bridge adapters --check`).
- **Livewire's paths** ([`php/tests/app-key/run.sh`](../php/tests/app-key/run.sh), the `session` job): the
  facts of one app, read with different keys, generate the same files. With a third key, Livewire's update
  and upload reach PHP through the Rust app, the Go app and the connector.
- **The user of PHP's session** ([`php/tests/session/run.sh`](../php/tests/session/run.sh), the
  [`session` workflow](../.github/workflows/session.yml)): a small app as PHP serves it, and the
  programs both generators write from it, which share its session. Every state of a login
  (remembered, expired, the password changed elsewhere, the email not verified, the user deleted,
  and so on) is asked of all three, with the sessions in the database and in files, with and
  without `AuthenticateSession`: the same answer, cookies and session afterwards, no more calls
  than the state needs, and `502` without PHP. The workflow runs it on the newest Laravel, and in part on an
  older 12 and 13 whose guard doesn't compare the remember-me cookie's password hash.
- **End to end** ([`examples/medialibrary/e2e.sh`](../examples/medialibrary/e2e.sh)): the PHP app
  runs under `php artisan serve` on TCP, then under FrankenPHP on a Unix socket. Against each, the
  Rust app's tests log in to PHP, read the user through `PhpUser`, attach a file through
  `media.add`, and read the `media` row from the shared SQLite database. They also check that a
  request from a non-loopback address, an unsigned request and a request under another key are
  refused by the real server. Through the Rust app's forwarded routes they also load a Livewire
  page, its script (and its `304`), run a Livewire update with the session's CSRF token (and see
  `419` without it), upload a multipart file, follow redirects, `HEAD` and `304`, and download
  32 MiB; they add and read a stancl tenant's notes in its context, forward in a tenant, and
  attach a file through the generated medialibrary adapter. v0.3 adds: a post renamed as the
  logged-in user (and refused for another user and a guest), the user found from a remember-me
  cookie alone, a file sent to PHP and one downloaded from it (a streamed CSV checked whole), a
  callback refused from inside a call and a forwarded request, a queued call whose outcome
  reaches the Rust app (served on 127.0.0.1:8095, next to a `queue:work` worker), and a
  thumbnail made inside a forwarded request whose `media.converted` callback arrives from the
  queue, and a batch of three calls. The `artisan serve` run has opcache's function JIT on
  (`opcache.jit=1235`, the setting `setup-php` gives CI): on PHP 8.3 that JIT segfaulted on the
  first-class callable `self::encode(...)` in the schema digest code, which runs on every call,
  so the bridge's PHP code doesn't use first-class callables in code that runs per request.
