# tools/vectors

`generate.py` writes the shared test vectors that the PHP, Rust and Go suites check their
implementations against:

| File | Read by |
|---|---|
| `php/tests/fixtures/bridge-vectors.json` | `examples/medialibrary/php/tests/Feature/SignerVectorTest.php`, `crates/cognate/src/protocol.rs`, `go/bridge/protocol_test.go` |
| `php/tests/fixtures/connector-vectors.json` | `examples/medialibrary/php/tests/Feature/ConnectorVectorTest.php`, `crates/cognate-gen/src/connector.rs`, `crates/cognate/src/protocol.rs`, `go/connector/vectors_test.go` |

`php-request-guard.json` is written by hand. It has the requests, hosts and codings that the checks of
[requests forwarded to PHP](../../docs/php-request-guard.md) pass or refuse, each with the status all
three give (0 passes). `examples/medialibrary/php/tests/Feature/ForwardGuardTest.php`,
`crates/cognate/tests/forward.rs` and `go/bridge/request_guard_test.go` read it.

## Why it is separate

The generator uses only Python's standard library (`hmac`, `hashlib`, `base64`, `json`) and
shares no code with the PHP, Rust or Go implementations. It computes every signature from the
formats the docs describe ([docs/bridge.md](../../docs/bridge.md), "Signing";
[docs/connector.md](../../docs/connector.md)), so an implementation that gets a format wrong can't
also put the mistake into the values it is tested against. Every key, nonce and timestamp in it is
a public test value: `APP_KEY` is the bytes `0x00..0x1f`, the previous key the bytes `0x20..0x3f`,
the nonce `00112233445566778899aabbccddeeff`, the timestamp `1764669600`.

## What the files hold

`bridge-vectors.json` (protocol `cognate.bridge/1`):

- `app_key`, `derived_key` (HMAC-SHA256 of `cognate-bridge/v1` under the key bytes), `nonce`,
  `timestamp`;
- `request`, `response`, `forward` (with its envelope as canonical JSON and as base64url),
  `forward_response`, `download` (with its metadata header), `callback`, `callback_response`: each
  message's inputs and its signature under the derived key;
- `peer`: the keys of the `laravel-go` and `laravel-rust` audiences (HMAC-SHA256 of
  `cognate-bridge/v1/peer/<audience>`) and, under each, the signatures of the same messages plus a
  call body with a scope, as a Rust or Go host receives it.

`connector-vectors.json`:

- `signing`: a routing table (`cognate.routes/1`) as canonical JSON, its digest, its signature
  under the current and the previous key, the signed table, and directives (a flash reroute signed
  with the `laravel-rust` peer key, PHP's route mismatch signed with the bridge key, and a
  generated app's route mismatches signed with its peer key, bound to the connector's nonce or to
  `""` when the request carried none), each with its JSON, its `X-Cognate-Directive` value and its
  signature; and `route_header`, route IDs as `X-Cognate-Route` values (`%`, bytes below 0x20 and
  above 0x7e written `%XX`);
- `matching`: PHP routes as php-facts lists them (router order, domain routes first, fallbacks
  last) and requests. The routes and requests, and the route each request matches, are written by
  hand from Laravel 13's router rules, not computed: the PHP suite checks every `route` against
  Laravel's own router (also as a `route:cache` collection), the Rust suite every `compiled`
  against the table compiler, the Go suite every `connector` against the connector's matcher.

## Regenerating

```
python3 tools/vectors/generate.py            # check: the files are what it writes (exit 1 if not)
python3 tools/vectors/generate.py --write    # write them
```

It also writes the copy of the connector vectors' signing parts (`app_key`,
`directive.route_mismatch`, `route_header`) into the tests of the generated apps' route check
(`crates/cognate-gen/templates/laravel-rust/route_check.rs`,
`crates/cognate-go-gen/templates/laravel-go/php/php_test.go`): a generated app can't read Cognate's
fixtures, so it signs with its own code, which these copies pin to the same vectors.

A vector changes only when this script changes; read the diff of the JSON before committing it.
`cargo test` runs the check (`crates/cognate/tests/vectors_generated.rs`), so a file that
differs from what the script writes fails the workspace tests. The test runs the first of
`python3` and `python` that is Python 3.8 or later (always with `-I`), and fails when there is
none.

## PHP request decisions

[php-request-guard.json](php-request-guard.json) contains hand-written cases for
[HTTP forwarding](../../docs/php-request-guard.md). They are independent of the
generated signing files. The three suites read the same request bytes. Go exercises
both direct and routed forwarding, including visible duplicate fields and limits.
The PHP suite signs its own requests and checks that refusals precede dispatch.
The policy cases describe the extra grants needed for raw routes and uploads.
