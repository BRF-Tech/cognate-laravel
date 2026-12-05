# Phgo for Laravel

**Laravel PHP → Laravel Go.** The Go side of a bridge that keeps your Composer packages working, and a converter that moves your code over one verified unit at a time.

> **Status: trial (pre-alpha), measured on 2026-12-05.** Phgo is the sibling of [Phrust](https://github.com/brf-tech/phrust) (Laravel PHP → Laravel Rust). It shares Phrust's PHP side (the facts, the intermediate representation, the differential test, the bridge's PHP package and its protocol) and adds what is specific to [Laravel Go](https://laravel.com/go/docs): a Go client for the bridge, the Go side of the compatibility kit, and a Laravel Go target for the generators. The design, what was measured against Phrust, and the recommendation are in [docs/go.md](docs/go.md#results). **Decision (2026-12-06): Laravel Rust and Laravel Go are both primary targets**; the next phase brings the Go target to the Rust target's results.

## What it does

| Part | What it does | Trial result |
|---|---|---|
| **Compatibility kit, Go side** | Round trips between Laravel PHP and Laravel Go for `encryptString`, encrypted cookies, bcrypt and sessions, with Laravel PHP's own classes on one side and Laravel Go's on the other. | 61 Go tests; Laravel PHP 13.45.0 and 12.75.0 pass 53 of 53 checks of Laravel Go's output (42 compatible, 11 known incompatibilities, among them sessions). |
| **Bridge client** | The `phrust.bridge/1` protocol from Go: calls into the PHP app's exposed methods and package adapters, routes forwarded whole to PHP, the user logged in to PHP, and writes to the PHP session. Same PHP package, same signatures, same test vectors as Phrust's Rust client. | 43 unit tests; 16 of 16 end-to-end against a running Laravel app; a call takes 16 ms at the median. |
| **Generators** | `cargo phgo generate`: Phrust's facts and decisions, written out as a Laravel Go app pinned to one release (`go.laravel.com` v0.2.0). Every unit is judged by Phrust's differential test against the running PHP app before it counts. | Both trial apps generate and build. Every answer the Go app gives matches PHP's, and what it can't translate yet answers 501. One app passes its tests as the Rust target does; the other passes 14 of the Rust target's 48 success-path tests so far. Builds are 2 to 2.3 times faster cold and 4.4 to 5.1 times faster for release. |

## Repository layout

```
crates/phgo-gen     The Laravel Go target over Phrust's generator IR (templates/laravel-go-0.2/)
crates/cargo-phgo   CLI: `cargo phgo generate` (the same options as `cargo phrust generate`)
go/                 Go module: the bridge client (go/bridge), the compatibility kit (go/compat)
compat/             The kit's Go fixtures and the Go-specific checks run by Phrust's PHP harness
docs/               docs/go.md: design, the IR → Laravel Go mapping, measurements
docker/phgo-dev     The build image (Phrust's dev image plus a pinned Go toolchain)
```

## Not affiliated

Phgo is an independent open-source project by [BRF Tech](https://github.com/brf-tech). It is not affiliated with, endorsed by, or sponsored by Laravel Holdings Inc. "Laravel" is a trademark of Laravel Holdings Inc.; "Go" is a trademark of Google LLC.

## License

[MIT](LICENSE) © 2026 BRF Tech
