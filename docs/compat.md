# Compatibility kit

Can a Laravel PHP app and a Laravel Rust app run side by side on the same `APP_KEY`, the same cookies and the same stores? The kit answers with round-trip tests instead of guesses: each framework produces values with its own code, and the other framework consumes them.

- **Laravel PHP produces, Laravel Rust consumes.** `compat/php/cognate-compat.php generate` writes `compat/fixtures/php/` with Laravel's own classes (`Encrypter`, the `EncryptCookies` middleware, `BcryptHasher`, the session `Store` with the `file` handler, `SessionGuard`). The Rust tests in `crates/cognate-compat/tests/php_fixtures.rs` open them with Laravel Rust.
- **Laravel Rust produces, Laravel PHP consumes.** `cargo run -p cognate-compat -- generate` writes `compat/fixtures/rust/` with Laravel Rust's public API (`laravel::crypt`, `laravel::hash`, and requests through the `web` middleware group of a small app, so `EncryptCookies`, `StartSession` and the `file` session driver run for real). `compat/php/cognate-compat.php verify` checks them with Laravel PHP.

Every test pins today's behaviour, compatible or not. When a release of either framework changes a result, a test fails and this page gets updated with it.

## Results

Laravel Rust 0.1.4 against Laravel PHP 12.75 and 13.45 (`illuminate/*`), PHP 8.3 and 8.4.

| Area | PHP → Rust | Rust → PHP | Notes |
|---|---|---|---|
| `Crypt::encryptString` ↔ `crypt::encrypt_string` | **yes** | **yes** | All four ciphers (`APP_CIPHER`): AES-256-CBC (default), AES-128-CBC, AES-256-GCM, AES-128-GCM. ASCII, UTF-8, empty and 1 KiB plaintexts. The envelope is the same on both sides, see [Encryption](#encryption). |
| `APP_PREVIOUS_KEYS` rotation | **yes** | **yes** | Payloads and cookies made with the previous key open on both sides. Same variable, same comma-separated `base64:` values. |
| `Crypt::encrypt` ↔ `crypt::encrypt` | no | no | Known incompatibility: PHP serializes with `serialize()`, Rust with JSON. Workaround below. |
| Encrypted cookies | **yes** | **yes** | Through both frameworks' `EncryptCookies` middleware, including cookies from the previous key. A value moved to another cookie name is rejected on both sides. |
| bcrypt hashes | **yes** | **yes** | `$2y$`, cost 10 and 12, ASCII and UTF-8 passwords. `Hash::check` (with `hashing.bcrypt.verify` on, Laravel's default) accepts `hash::make`; `needsRehash` and `needs_rehash` agree. |
| Passwords longer than 72 bytes | **yes** | n/a | Existing hashes verify in Rust (bcrypt uses the first 72 bytes on both sides), but Laravel Rust's `hash::make` refuses such passwords with a 422, where Laravel PHP hashes them. |
| Argon2i / Argon2id hashes | no | n/a | Known incompatibility: Laravel Rust hashes and checks bcrypt only; `hash::check` returns `false`. |
| Session cookie → session ID | **yes** | **yes** | The encrypted session cookie decrypts to the same 40-character ID on both sides (same ID format). |
| Session data, PHP `serialization = 'php'` (the default) | no | no | Known incompatibility, and destructive: Rust starts an empty session under the same ID and **saves it over the PHP session** at the end of the request. See [Sessions](#sessions). |
| Session data, PHP `serialization = 'json'` | **yes** | **yes** | Data, the CSRF token (`_token`) and the flash bookkeeping (`_flash.new` / `_flash.old`) have the same layout. |
| Logged-in user | no | no | Known incompatibility: different session keys, so each side sees a guest. |
| `SESSION_ENCRYPT` / `EncryptedStore` | no | no | Known incompatibility: Laravel PHP encrypts `serialize()`d session data even with `json` serialization. |

"n/a": nothing to test in that direction.

## Encryption

Both frameworks write `base64(json)` where the JSON object has the keys `iv`, `value`, `mac`, `tag`, in that order. `iv` and `value` are base64; for the CBC ciphers `mac` is the lowercase hex HMAC-SHA256 of `iv . value` (the base64 strings, no separator) under the key and `tag` is empty; for the GCM ciphers `mac` is empty and `tag` is the base64 16-byte tag. Laravel Rust reads the key the way Laravel PHP's `EncryptionServiceProvider` does: `base64:` followed by the encoded key, or the raw key.

**Known incompatibility: `encrypt` / `decrypt`.** Laravel PHP's `Crypt::encrypt($value)` encrypts `serialize($value)`; Laravel Rust's `crypt::encrypt(value)` encrypts JSON. Rust `crypt::decrypt_string` opens a PHP payload but gets `serialize()` output such as `s:5:"hello";`, and `crypt::decrypt::<T>` fails. PHP `Crypt::decrypt` on a Rust payload calls `unserialize()` on JSON, which returns `false` with a warning, not an exception.

Workaround, tested in both directions: encrypt JSON as a string. In PHP, `Crypt::encryptString(json_encode($value))` opens with Rust `crypt::decrypt::<T>`, and `json_decode(Crypt::decryptString($payload), true)` reads what Rust `crypt::encrypt` wrote.

## Cookies

Laravel PHP's `EncryptCookies` prefixes each value with `hash_hmac('sha1', $name.'v2', $key).'|'` and encrypts it with `encryptString`; Laravel Rust does the same (`laravel-rust-http`, `cookie/mod.rs`). The kit sends the value exactly as one framework's `Set-Cookie` header carried it to the other framework's middleware. Both apps need the same `APP_KEY`, cookie names, domain and path.

## Password hashing

Laravel Rust writes `$2y$` hashes, as Laravel PHP does, and accepts `$2y$`, `$2b$` and `$2a$`. Laravel PHP's `Hash::check` with `hashing.bcrypt.verify` on (the default) throws "This password does not use the Bcrypt algorithm." for anything but `$2y$`. The kit pins this with a `$2b$` hash from the plain `bcrypt` crate (not from Laravel Rust): `password_verify` accepts it, `Hash::check` throws. Rust code outside `laravel::hash` that writes password hashes for a shared `users` table should write `$2y$`.

Apps on `HASH_DRIVER=argon` or `argon2id` need their users' hashes moved to bcrypt (for example, rehashed by the PHP app at login) before Laravel Rust can check their passwords: Laravel Rust can't check an Argon2 hash at all.

## Sessions

The kit stores sessions with the `file` driver on both sides, then sends the session cookie from one app to the other app over a copy of the session file.

What carries over: the session cookie (it decrypts to the session ID on both sides) and the ID format (40 ASCII letters and digits). With Laravel PHP set to `'serialization' => 'json'` in `config/session.php`, the data itself also carries over, including the CSRF token (`_token`), `_flash.new` / `_flash.old` and `_previous.url`.

An ID no live session has (one the store never saw, or one whose session expired) is kept on both sides, and the session under it starts empty; a value that isn't an ID gets a new one (`compat/fixtures/php/session-ids.json`, tested on both targets).

What doesn't:

- **The payload format, with Laravel PHP's default `php` serialization.** Laravel Rust stores `serde_json` output and treats a payload it can't parse as an empty session. It then saves that empty session under the same ID, so one request to the Rust app logs the user out of the PHP app and drops their session data. The other way, Laravel PHP reads a Rust payload as an empty session.
- **The logged-in user.** Laravel PHP's `SessionGuard` keeps the user ID under `login_web_<sha1(Illuminate\Auth\SessionGuard)>` (plus `password_hash_web` for `AuthenticateSession`); Laravel Rust's session guard keeps `_auth.web = {"id": ..., "fingerprint": ...}` and invalidates a session whose fingerprint doesn't match. Each side sees a guest. The Rust side of this test writes `_auth.web` the way the guard does (`laravel-rust-http`, `auth/guard.rs`); a real Rust login needs a database-backed user model, which v0.1 doesn't set up.
- **Encrypted sessions.** Laravel PHP's `EncryptedStore` calls `Encrypter::encrypt` with its default `$serialize = true`, so the plaintext is `s:N:"{...}";` even with `json` serialization. Laravel Rust encrypts the JSON with `encrypt_string`. Neither side can read the other's encrypted session.

Until a session adapter exists, don't share a session store, and give the two apps **different session cookie names** (`SESSION_COOKIE`): on the same domain, a Rust response that sets a cookie with the PHP app's name replaces the PHP session cookie in the browser, even when the stores are separate.

The Rust app still reaches the PHP session through the bridge, never through the store: it reads the logged-in PHP user (`POST /_cognate-bridge/auth/user`, [bridge.md](bridge.md#the-logged-in-php-user-phpuser)) and, for a route it serves that wrote the PHP session in PHP, writes the keys that route wrote (`POST /_cognate-bridge/session/write`, an allow list of exact keys, [bridge.md](bridge.md#writing-the-php-session-session_write)). PHP's code does the reading and the writing, so the payload format stays PHP's. On the `web` routes it answers, a generated Rust app also has PHP do what `StartSession` does on every request (`POST /_cognate-bridge/session/touch`, [bridge.md](bridge.md#phps-session-on-the-web-routes-sessiontouch)) and sends PHP's session cookie and `XSRF-TOKEN` with every response, as PHP's own routes do; it checks the CSRF token against PHP's session's ([generate.md](generate.md#phps-session-and-csrf-check-on-the-web-routes)). Its own framework session keeps its own cookie (`SESSION_COOKIE`).

### What a session adapter would need

Not built in v0.1; this is the design input the kit produced.

1. **A codec for the payload.** Either switch the PHP app to `json` serialization (a one-time logout for existing sessions; values must be JSON-safe), or give Laravel Rust a custom store that reads and writes PHP `serialize()` format. Laravel Rust supports custom stores through its public API: implement `laravel::session::SessionStore` and register it with `app.sessions().extend("name", ...)`, then set `SESSION_DRIVER=name`. A store receives and returns the payload as a string, so it can translate on both paths.
2. **A mapping for the user.** `login_web_<sha1>` ↔ `_auth.web.id`, and the password fingerprints: Laravel Rust signs the password hash with HMAC-SHA256 under the decoded key bytes, while Laravel PHP's `password_hash_web` uses HMAC-SHA256 under the `APP_KEY` string itself (with its `base64:` prefix). The fingerprints therefore differ for the same user, and the adapter has to compute the Rust one from the user's password hash, which means a lookup in the `users` table.
3. **Unwrapping encrypted sessions.** PHP: `encrypt(serialize($payload))`; Rust: `encrypt_string(payload)`.
4. **For the `database` driver**, the row format too (from source, not tested in v0.1): Laravel PHP stores `base64_encode($payload)` and an integer `last_activity` (Unix time); Laravel Rust stores the raw payload and a `timestamp` `last_activity`, and its reads compare `last_activity` with a timestamp, so the PHP table's integer column doesn't fit. Use separate tables, or a custom store that speaks the PHP row format.

## Other things to know before sharing a database

From the Laravel Rust 0.1.4 source and docs; not covered by tests.

- **`migrate:fresh` drops every table and view in the database**, "whatever created them" (on PostgreSQL also functions, types and sequences in every schema on the search path). Never run it against a database the PHP app uses.
- **The `migrations` table is shared by name and schema.** Laravel Rust creates `migrations (id, migration, batch)`, the same columns Laravel PHP uses, and both record a migration under its file name without the extension. A migration with the same name on both sides counts as already run on the other side. Rows from the other framework show up as `ran, not registered` in Rust's `migrate:status`, and as "Migration not found" in PHP's `migrate:rollback`, which skips them. Keep the names apart (or use separate databases or schemas), unless matching names are the point, as when a converted migration should adopt the PHP one.
- **Queues are not interchangeable.** Laravel Rust's `jobs` table uses `timestamp` columns where Laravel PHP uses integers, `failed_jobs` has `job_id` / `error` instead of `uuid` / `exception`, and batches use an extra `job_batch_jobs` table. Payloads differ too: Rust names the job by its Rust type path (such as `my_app::jobs::ProcessPodcast`, unless `#[job(name = "...")]` sets one) and serializes fields with serde; PHP queues `Illuminate\Queue\CallQueuedHandler@call` with a `serialize()`d command. Never point a PHP worker and a Rust worker at the same queue.
- **Cache values are not interchangeable.** Laravel Rust stores JSON values with a `timestamp` `expiration`; Laravel PHP stores `serialize()`d values with an integer `expiration`. Both default the prefix to the app name's slug plus `_cache_`, so set different `CACHE_PREFIX` values (or stores), and never `cache:clear` a store the other app uses: Rust's flush empties the whole table or Redis database, ignoring the prefix.

## Not covered yet

Eloquent `encrypted` casts ↔ `Encrypted<T>` columns, signed URLs, the `XSRF-TOKEN` cookie, remember-me cookies, the `cookie`, `database` and `redis` session drivers, a real Laravel Rust login with a database-backed user, and Laravel PHP versions before 12.

## Running the kit

Requirements: Rust 1.99 or later; PHP 8.3 or 8.4 (the versions CI tests) with OpenSSL, and Argon2 support for the Argon2 fixtures; Composer.

```sh
composer install --working-dir=compat/php

php compat/php/cognate-compat.php generate   # Laravel PHP writes compat/fixtures/php
cargo run -p cognate-compat -- generate      # Laravel Rust writes compat/fixtures/rust
cargo test -p cognate-compat                 # Laravel Rust consumes the PHP fixtures
php compat/php/cognate-compat.php verify     # Laravel PHP consumes the Rust fixtures
```

`COGNATE_COMPAT_AUTOLOAD` points the PHP harness at another `vendor/autoload.php`; `COGNATE_COMPAT_DIR` points the Rust side at another `compat/` directory. The committed fixtures come from Laravel PHP 13.45 on PHP 8.4 and Laravel Rust 0.1.4, so `cargo test` works without PHP.

The keys in `compat/keys.json` are test-only keys generated for these fixtures. They are public; never use them in an application, and never point the kit at real keys or real session files.

CI runs the whole cycle for Laravel PHP 12 (PHP 8.3) and 13 (PHP 8.4), each against the locked `laravel-rust` version and the latest 0.1.x release, on every push, every pull request, and daily.
