# Changelog

Cognate for Laravel is in beta: until 1.0, any release can change what the last one did. The crates, the PHP
package and the Go module share one version.

## 0.1.0-beta.2 (unreleased)

PHP now answers what the generated app can't, and every request that goes to PHP is checked first. You can put
Laravel Rust, Laravel Go or both in front of the same PHP app.

### Upgrading from 0.1.0-beta.1

- **Upgrade the PHP package first,** then the Rust and Go apps. A generated app now names the PHP route a request
  is for, and the older package accepts only path prefixes, so it refuses those requests.
- **Upgrade the connector and its table together.** The connector of 0.1.0-beta.1 refuses a table compiled by this
  version, and says the table has an unknown field.
- **Collect the facts and generate again.** Facts collected by an older version have no list of the routes that
  take files, raw bodies or headers of their own.
- **Merge the new `cognate/php/cognate-bridge.php`** into the PHP app's `config/cognate-bridge.php`. It lists the
  routes PHP answers (`forward.routes`) and what they read (`forward.policy`).
- **Custom request headers.** A forwarded request keeps only the headers a browser, Livewire and Inertia send. If
  your PHP code reads another one, run `cognate-facts` and generate again, or name it in
  `COGNATE_BRIDGE_FORWARD_HEADERS` on both sides.
- **JSON and forms over 2 MiB** that are forwarded get `413`. List the route in `COGNATE_BRIDGE_FORWARD_RAW`, or
  raise `COGNATE_BRIDGE_FORWARD_FORM_MAX_BODY`.
- **Uploads and raw bodies** on an app without a list keep passing, and the log says so.
- **The old behaviour,** `501` for what isn't translated: generate with `--untranslated=501`. An app without a
  bridge URL answers `501` too.

### Added

- **Routes left to PHP.** A route that isn't translated in full, or whose code may answer `501` to some request, is
  PHP's from the start. `--untranslated <php|501>` chooses, and `routes.php` in the report lists the routes.
  [How it works](docs/generate.md#routes-left-to-php).
- **Input only PHP can judge.** A translated route looks at its input before its code runs, and PHP gets the
  requests the code would stop at: an id like `0x1F`, a text that is no case of the enum, a password over 72 bytes.
  Behind the connector too: the app sends such a request back, and the connector
  gives it to PHP.
- **The check before PHP.** Rust, Go and the connector check the path, headers, sizes, JSON, forms and uploads of
  a request before they forward it, and PHP checks it again. It narrows the attack surface that reaches PHP. It
  doesn't replace the app's validation and authorization. [What passes](docs/bridge.md#the-check-before-php).
- **Its list comes from your code.** `cognate-facts` finds the routes that take files or a raw body, and the headers
  they read. The list is built into the generated apps, PHP's configuration and the connector's signed table.
- **Rust, Go or both in front.** `cargo cognate connector-table` takes `--generated` twice. The routes are shared
  out one by one, and PHP answers the rest. It also writes what both apps need in PHP's settings as one
  `cognate-bridge.php`. [The three layouts](docs/connector.md#the-three-layouts).
- **Forwarding one route.** An app can forward a single route by its ID, without opening a path prefix:
  `ForwardRoute::Named` in Rust, `Client.AnswerRoute` in Go.

### Changed

- `cognate-facts` no longer writes a path computed from its throwaway `APP_KEY`. Livewire's paths have a
  placeholder, and each running app computes the real value, so the same app gives the same facts and files.
- A refused forwarded request gets an empty `400`, `413` or `415`. The log names the rule and the route, never a
  value the client sent.
- A body is read and checked whole before it goes to PHP. A multipart form waits in a temporary file.
- When PHP answers some of the routes with a session, the generated app uses PHP's session, as with `--session php`.

## 0.1.0-beta.1 (2026-12-28)

The first release: the bridge, `cognate-facts`, `cargo cognate audit`, `cargo cognate generate` for Laravel Rust,
`cargo cognate-go generate` for Laravel Go, the differential test, and the connector in preview.
