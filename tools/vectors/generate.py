#!/usr/bin/env python3
"""The shared signing and matching test vectors, generated independently of the code under test.

    python3 tools/vectors/generate.py            check: the files are what this writes
    python3 tools/vectors/generate.py --write    write them

It writes php/tests/fixtures/bridge-vectors.json and php/tests/fixtures/connector-vectors.json,
which the PHP, Rust and Go suites read, and the copy of the connector vectors' signing parts in
the generated apps' route-check tests (TEMPLATE_COPIES). It uses only Python's standard library (hmac, hashlib,
base64, json) and shares no code with any of them: the signatures follow the formats docs/bridge.md
and docs/connector.md describe, so a mistake in one implementation can't hide in the vectors. Every
key, nonce and timestamp in it is a public test value. See README.md.
"""

import base64
import hashlib
import hmac
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
BRIDGE_FILE = "php/tests/fixtures/bridge-vectors.json"
CONNECTOR_FILE = "php/tests/fixtures/connector-vectors.json"

# The project's HTTP headers by who sends them. A replay guard (the generated apps' shims, the
# connector's replay intake, PHP's ActAs) acts on the replay and the bridge headers only, never
# on the connector's own: every suite checks its list against these.
HEADERS = {
    "replay": ["X-Cognate-Replay-Config", "X-Cognate-Replay-Now", "X-Cognate-Replay-Http-Fakes", "X-Cognate-Replay-Act-As", "X-Cognate-Replay-Acting-As", "X-Cognate-Replay-Reconnect", "X-Cognate-Replay-Token", "X-Cognate-Replay-Diff-Error", "X-Cognate-Replay-Debug"],
    "bridge": ["X-Cognate-Bridge-Signature", "X-Cognate-Bridge-Nonce", "X-Cognate-Bridge-Timestamp", "X-Cognate-Bridge-Forward", "X-Cognate-Bridge-Download", "X-Cognate-Bridge-Schema", "X-Cognate-Bridge-Callback-Id"],
    "connector": ["X-Cognate-Route", "X-Cognate-Nonce", "X-Cognate-Replayable", "X-Cognate-Directive", "X-Cognate-Directive-Signature", "X-Cognate-Served-By"],
}

# Public test values, never real keys: APP_KEY is the bytes 0x00..0x1f, the previous key the bytes
# 0x20..0x3f.
APP_KEY = "base64:" + base64.b64encode(bytes(range(0x00, 0x20))).decode()
PREVIOUS_KEY = "base64:" + base64.b64encode(bytes(range(0x20, 0x40))).decode()
NONCE = "00112233445566778899aabbccddeeff"
TIMESTAMP = "1764669600"


def raw(app_key):
    """The key bytes an APP_KEY value stands for (`base64:` decoded, else the text itself)."""
    if app_key.startswith("base64:"):
        return base64.b64decode(app_key[len("base64:"):])
    return app_key.encode()


def derive(app_key, context):
    """A signing key: HMAC-SHA256 of the context under the APP_KEY bytes."""
    return hmac.new(raw(app_key), context.encode(), hashlib.sha256).digest()


def sign(key, payload):
    """HMAC-SHA256 of the payload, lowercase hex."""
    return hmac.new(key, payload.encode(), hashlib.sha256).hexdigest()


def sha256_hex(data):
    return hashlib.sha256(data.encode() if isinstance(data, str) else data).hexdigest()


def canonical(value):
    """Canonical JSON: keys sorted, no spaces, UTF-8 left as is."""
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def b64url(text):
    """base64url without padding."""
    return base64.urlsafe_b64encode(text.encode()).decode().rstrip("=")


def route_header(route_id):
    """A route ID as the X-Cognate-Route value: `%`, bytes below 0x20 and above 0x7e as %XX."""
    out = []
    for byte in route_id.encode():
        if byte == 0x25 or byte < 0x20 or byte > 0x7E:
            out.append("%%%02X" % byte)
        else:
            out.append(chr(byte))
    return "".join(out)


# The bridge's payloads (docs/bridge.md, "Signing").


def request_payload(method, endpoint, body, context="cognate-bridge/v1"):
    return "\n".join([context, method.upper(), endpoint, TIMESTAMP, NONCE, sha256_hex(body)])


def response_payload(status, body, context="cognate-bridge/v1/response"):
    return "\n".join([context, NONCE, str(status), sha256_hex(body)])


def forward_payload(method, target, envelope):
    return "\n".join(["cognate-bridge/v1/forward", method.upper(), target, TIMESTAMP, NONCE, sha256_hex(envelope)])


def forward_response_payload(status):
    return "\n".join(["cognate-bridge/v1/forward-response", NONCE, str(status)])


def download_payload(status, meta, body):
    return "\n".join(["cognate-bridge/v1/download", NONCE, str(status), sha256_hex(meta), sha256_hex(body)])


def callback_payload(endpoint, body):
    return request_payload("POST", endpoint, body, context="cognate-bridge/v1/callback")


def callback_response_payload(status, body):
    return response_payload(status, body, context="cognate-bridge/v1/callback-response")


# bridge-vectors.json


def bridge():
    """php/tests/fixtures/bridge-vectors.json: the bridge's signatures under the derived key, and
    the same payloads under each peer audience's key."""
    key = derive(APP_KEY, "cognate-bridge/v1")
    request = {"method": "post", "endpoint": "call", "body": '{"service":"media","method":"add","args":{}}'}
    response = {"status": 200, "body": '{"ok":true,"result":null}'}
    envelope_json = canonical({"context": {}, "for": "203.0.113.9", "host": "app.example.com", "length": None, "proto": "https"})
    forward = {"method": "get", "target": "/admin/users?page=2", "envelope_json": envelope_json, "envelope": b64url(envelope_json)}
    forward_response = {"status": 302}
    meta_json = canonical({
        "length": 5,
        "name": "report.xlsx",
        "type": "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    })
    download = {"status": 200, "meta_json": meta_json, "meta": b64url(meta_json), "bytes": "bytes"}
    callback = {
        "endpoint": "callback/media.converted",
        "body": canonical({"data": {"media": 7}, "id": "cb-1", "name": "media.converted", "sent_at": 1764669600}),
    }
    callback_response = {"status": 200, "body": '{"ok":true,"result":null}'}

    def signatures(k):
        return {
            "request": sign(k, request_payload(request["method"], request["endpoint"], request["body"])),
            "response": sign(k, response_payload(response["status"], response["body"])),
            "forward": sign(k, forward_payload(forward["method"], forward["target"], forward["envelope"])),
            "forward_response": sign(k, forward_response_payload(forward_response["status"])),
            "download": sign(k, download_payload(download["status"], download["meta"], download["bytes"])),
        }

    own = signatures(key)
    call_body = json.dumps(
        {
            "service": "textkit",
            "method": "shout",
            "args": {"text": "hi"},
            "acting_as": {"guard": "web", "id": 7, "attributes": {"name": "Ada"}},
            "tenant": {"id": "acme"},
            "scope": {"deadline": 1764669602500, "chain": ["php"]},
        },
        separators=(",", ":"),
    )
    peer = {
        "description": (
            "Peer keys (docs/bridge-peers.md, \"Signing and transport\"): a call or a forward to a Rust or Go app "
            "is signed with its audience's key, HMAC-SHA256 of the context below under the APP_KEY bytes. The "
            "payloads are the ones of the sections above, unchanged: each audience signs the top-level request, "
            "response, forward, forward_response and download, and `call` (a call body with scope, as a Rust or "
            "Go host receives it). A key of one audience signs nothing for another, nor for PHP's derived_key."
        ),
        "contexts": {
            "laravel-go": "cognate-bridge/v1/peer/laravel-go",
            "laravel-rust": "cognate-bridge/v1/peer/laravel-rust",
        },
        "call": {"method": "post", "endpoint": "call", "body": call_body},
    }
    for audience, context in peer["contexts"].items():
        k = derive(APP_KEY, context)
        theirs = signatures(k)
        peer[audience] = {
            "key": k.hex(),
            "request": theirs["request"],
            "response": theirs["response"],
            "forward": theirs["forward"],
            "forward_response": theirs["forward_response"],
            "call": sign(k, request_payload(peer["call"]["method"], peer["call"]["endpoint"], peer["call"]["body"])),
            "download": theirs["download"],
        }
    keys = {peer["laravel-go"]["key"], peer["laravel-rust"]["key"], key.hex()}
    assert len(keys) == 3, "an audience's key equals another's"

    document = {
        "description": (
            "The bridge's signing test vectors (protocol cognate.bridge/1, docs/bridge.md \"Signing\"). Every "
            "implementation of the protocol must produce exactly these values: the PHP suite "
            "(examples/medialibrary/php/tests/Feature/SignerVectorTest.php), the Rust suite "
            "(crates/cognate/src/protocol.rs) and the Go suite (go/bridge/protocol_test.go) read this file. "
            "app_key is a public test value (bytes 0x00..0x1f), never a real key."
        ),
        "app_key": APP_KEY,
        "derived_key": key.hex(),
        "nonce": NONCE,
        "timestamp": TIMESTAMP,
        "request": dict(request, signature=own["request"]),
        "response": dict(response, signature=own["response"]),
        "forward": dict(forward, signature=own["forward"]),
        "forward_response": dict(forward_response, signature=own["forward_response"]),
        "download": dict(download, signature=own["download"]),
        "callback": dict(callback, signature=sign(key, callback_payload(callback["endpoint"], callback["body"]))),
        "callback_response": dict(
            callback_response,
            signature=sign(key, callback_response_payload(callback_response["status"], callback_response["body"])),
        ),
        "peer": peer,
    }
    return json.dumps(document, indent=2, ensure_ascii=False) + "\n"


# connector-vectors.json


def connector():
    """php/tests/fixtures/connector-vectors.json: `signing`, the routing table's and the directives'
    signatures (docs/connector.md); `matching`, routes and requests written by hand from Laravel 13's
    router rules, each `route` checked against Laravel's own router by the PHP suite."""
    table = {
        "format": "cognate.routes/1",
        "generator": {"name": "cognate-gen", "version": "0.0.1"},
        "target": "rust",
        "version": 7,
        "issued_at": "2026-12-06T12:00:00Z",
        "apps": {
            "php": {"via": "forward", "url": "unix:///run/php/app.sock", "prefix": "_cognate-bridge"},
            "rust": {"via": "upstream", "url": "http://127.0.0.1:8081", "health": "/up", "audience": "laravel-rust"},
        },
        "prefixes": [{"prefix": "/admin", "owner": "php"}, {"prefix": "{livewire}", "owner": "php"}],
        "routes": [
            {"id": "GET|HEAD things/{thing}", "order": 0, "methods": ["GET", "HEAD"], "domain": None,
             "uri": "things/{thing}", "scheme": None, "regex": "(?s)^/things/(?:[^/]+)$", "host_regex": None,
             "approx": False, "session": True, "owner": "rust"},
            {"id": "POST things", "order": 1, "methods": ["POST"], "domain": None, "uri": "things",
             "scheme": None, "regex": "(?s)^/things$", "host_regex": None, "approx": False,
             "session": True, "owner": "php",
             "why": ["partial in the rust app's report: café/ü\tline\u2028end \"quoted\" \\ back"]},
        ],
        "unmatched": "php",
    }

    TABLE_CONTEXT = "cognate-connector/v1/table"
    DIRECTIVE_CONTEXT = "cognate-connector/v1/directive"

    table_key = derive(APP_KEY, TABLE_CONTEXT)
    previous_table_key = derive(PREVIOUS_KEY, TABLE_CONTEXT)
    canon = canonical(table)
    digest = "sha256:" + hashlib.sha256(canon.encode()).hexdigest()
    signature = sign(table_key, TABLE_CONTEXT + "\n" + digest)
    signature_previous = sign(previous_table_key, TABLE_CONTEXT + "\n" + digest)
    signed = dict(table)
    signed["digest"] = digest
    signed["signature"] = signature

    def directive(key, status, body, nonce=NONCE):
        text = canonical(body)
        header = b64url(text)
        payload = "\n".join([DIRECTIVE_CONTEXT, nonce, str(status), hashlib.sha256(header.encode()).hexdigest()])
        return {"status": status, "json": text, "header": header, "signature": sign(key, payload)}

    def mismatch(expected, matched):
        return {"code": "route_mismatch", "expected": expected, "kind": "error", "matched": matched, "v": 1}

    reroute = {"kind": "reroute", "reason": "flash_pending", "to": "php", "v": 1}
    of_input = {"kind": "reroute", "reason": "input", "to": "php", "v": 1}
    rust_key = derive(APP_KEY, "cognate-bridge/v1/peer/laravel-rust")
    go_key = derive(APP_KEY, "cognate-bridge/v1/peer/laravel-go")
    bridge_key = derive(APP_KEY, "cognate-bridge/v1")
    signing = {
        "app_key": APP_KEY,
        "previous_app_key": PREVIOUS_KEY,
        "nonce": NONCE,
        "table": {
            "context": TABLE_CONTEXT,
            "key": table_key.hex(),
            "canonical": canon,
            "digest": digest,
            "signature": signature,
            "signature_previous_key": signature_previous,
            "signed": signed,
        },
        "directive": {
            "context": DIRECTIVE_CONTEXT,
            "reroute": dict(audience="laravel-rust", key=rust_key.hex(),
                            **directive(rust_key, 409, {"kind": "reroute", "reason": "flash_pending", "to": "php", "v": 1})),
            "error": dict(audience="php", key=bridge_key.hex(),
                          **directive(bridge_key, 409, {"code": "route_mismatch", "expected": "GET|HEAD things/{thing}",
                                                        "kind": "error", "matched": "GET|HEAD things/create", "v": 1})),
            # A generated app's own route check behind the connector: the route the connector
            # chose (X-Cognate-Route, as received) against the route the app matched, each as its
            # header value (route_header below); "" for a header the request didn't carry or a
            # route the app has none for. Signed with the app's peer key, bound to the
            # connector's nonce, or to "" when the request carried none.
            "route_mismatch": [
                dict(audience="laravel-rust", key=rust_key.hex(), nonce=NONCE,
                     **directive(rust_key, 409, mismatch("GET|HEAD things/{thing}", "GET|HEAD things/create"))),
                dict(audience="laravel-go", key=go_key.hex(), nonce=NONCE,
                     **directive(go_key, 409, mismatch("GET|HEAD things/{thing}", "GET|HEAD things/create"))),
                dict(audience="laravel-rust", key=rust_key.hex(), nonce="",
                     **directive(rust_key, 409, mismatch("", "GET|HEAD things/create"), nonce="")),
                dict(audience="laravel-go", key=go_key.hex(), nonce=NONCE,
                     **directive(go_key, 409, mismatch("GET|HEAD caf%C3%A9/{x}", ""))),
                dict(audience="laravel-go", key=go_key.hex(), nonce="",
                     **directive(go_key, 409, mismatch("", "GET|HEAD things/create"), nonce="")),
            ],
            # The flash reroute of each generated app (docs/connector.md, "Flash and the
            # session"): PHP's session holds a flash for a request the connector holds whole, so
            # the app answers an empty 409 sending it to PHP, signed with its peer key and bound
            # to the connector's nonce. A nonce that isn't 32 lowercase hex digits names no
            # request of the connector's: the app signs nothing ("refused") and fails closed.
            "flash_reroute": [
                dict(audience="laravel-rust", key=rust_key.hex(), nonce=NONCE, **directive(rust_key, 409, reroute)),
                dict(audience="laravel-go", key=go_key.hex(), nonce=NONCE, **directive(go_key, 409, reroute)),
                dict(audience="laravel-go", key=go_key.hex(), nonce=NONCE.upper(), refused=True),
                dict(audience="laravel-go", key=go_key.hex(), nonce=NONCE[:31], refused=True),
                dict(audience="laravel-rust", key=rust_key.hex(), nonce="", refused=True),
            ],
            # The same for a request whose input only PHP can judge.
            "input_reroute": [
                dict(audience="laravel-rust", key=rust_key.hex(), nonce=NONCE, **directive(rust_key, 409, of_input)),
                dict(audience="laravel-go", key=go_key.hex(), nonce=NONCE, **directive(go_key, 409, of_input)),
                dict(audience="laravel-go", key=go_key.hex(), nonce=NONCE[:31], refused=True),
                dict(audience="laravel-rust", key=rust_key.hex(), nonce="", refused=True),
            ],
        },
        # X-Cognate-Route: a route ID as a header value. Each byte of its UTF-8 that is `%`, below
        # 0x20 or above 0x7e is written %XX (upper-case hex); every other byte stays as it is.
        "route_header": [
            {"id": id_, "header": route_header(id_)}
            for id_ in [
                "GET|HEAD things/{thing}",
                "GET|HEAD //{account}.example.com/dashboard",
                "GET|HEAD café/{x}",
                "GET|HEAD 100%/{x}",
                "GET|HEAD //bücher.example/{id}",
                "POST notes\u2028{note}",
            ]
        ],
    }
    GH = ["GET", "HEAD"]

    def route(id_, order, methods, uri, regex, domain=None, wheres=None, host_regex=None, approx=False,
              fallback=False, scheme=None, shared=False, session=True):
        return {
            "id": id_, "order": order, "methods": methods, "domain": domain, "uri": uri,
            "wheres": wheres or {}, "fallback": fallback, "scheme": scheme, "session": session,
            "shared": shared,
            "compiled": {"regex": regex, "host_regex": host_regex, "approx": approx},
        }

    # Registration order: the root, things, users, files, posts, docs, codes, slugs, the domain
    # dashboard, the plain dashboard, secure-only, the two dupes, the fallback. Laravel 13 lists
    # domain routes first (RouteCollection::getRoutes, allDomainRoutes + allRoutes) and php-facts
    # puts fallbacks last: these orders are php-facts'.
    routes = [
        route("GET|HEAD //{account}.example.com/dashboard", 0, GH, "dashboard", "(?s)^/dashboard$",
              domain="{account}.example.com", host_regex="(?is)^(?:[^\\.]+)\\.example\\.com$"),
        route("GET|HEAD /", 1, GH, "/", "(?s)^/$"),
        route("GET|HEAD things/create", 2, GH, "things/create", "(?s)^/things/create$"),
        route("GET|HEAD things/{thing}", 3, GH, "things/{thing}", "(?s)^/things/(?:[^/]+)$"),
        route("POST things", 4, ["POST"], "things", "(?s)^/things$"),
        route("PUT|PATCH things/{thing}", 5, ["PUT", "PATCH"], "things/{thing}", "(?s)^/things/(?:[^/]+)$"),
        route("DELETE things/{thing}", 6, ["DELETE"], "things/{thing}", "(?s)^/things/(?:[^/]+)$"),
        route("GET|HEAD users/{id}", 7, GH, "users/{id}", "(?s)^/users/(?:[0-9]+)$", wheres={"id": "[0-9]+"}),
        route("GET|HEAD users/{name}", 8, GH, "users/{name}", "(?s)^/users/(?:[^/]+)$"),
        route("GET|HEAD files/{name}.{ext}", 9, GH, "files/{name}.{ext}", "(?s)^/files/(?:[^/\\.]+)\\.(?:[^/]+)$"),
        route("GET|HEAD posts/{post?}", 10, GH, "posts/{post?}", "(?s)^/posts(?:/(?:[^/]+))?$"),
        route("GET|HEAD docs/{path}", 11, GH, "docs/{path}", "(?s)^/docs/(?:.*)$", wheres={"path": ".*"}),
        route("GET|HEAD codes/{code}", 12, GH, "codes/{code}", "(?s)^/codes/(?:\\p{Nd}{3})$", wheres={"code": "^\\d{3}$"}),
        route("GET|HEAD slugs/{slug}", 13, GH, "slugs/{slug}", "(?s)^/slugs/(?:(?s:.*))$",
              wheres={"slug": "(?=[a-z])[a-z0-9-]+"}, approx=True),
        route("GET|HEAD dashboard", 14, GH, "dashboard", "(?s)^/dashboard$"),
        route("GET|HEAD secure-only", 15, GH, "secure-only", "(?s)^/secure\\-only$", scheme="https"),
        route("GET|HEAD dupe", 16, GH, "dupe", "(?s)^/dupe$", shared=True),
        route("GET|HEAD|POST dupe", 17, ["GET", "HEAD", "POST"], "dupe", "(?s)^/dupe$", shared=True),
        route("GET|HEAD {fallbackPlaceholder}", 18, GH, "{fallbackPlaceholder}", "(?s)^/(?:.*)$",
              wheres={"fallbackPlaceholder": ".*"}, fallback=True),
    ]

    FORM = "application/x-www-form-urlencoded"
    JSON = "application/json"

    def req(method, path, expect, connector=None, host="example.com", secure=False, headers=None,
            content_type=None, body="", note=""):
        r = {"method": method, "path": path, "host": host, "secure": secure, "headers": headers or {},
             "content_type": content_type, "body": body}
        if expect is not ...:
            r["route"] = expect
        r["connector"] = connector if connector is not None else expect
        if note:
            r["note"] = note
        return r

    T = "GET|HEAD things/{thing}"
    PUT = "PUT|PATCH things/{thing}"
    DEL = "DELETE things/{thing}"
    FB = "GET|HEAD {fallbackPlaceholder}"
    BOUNDARY = "vector-boundary"

    def multipart(fields):
        parts = []
        for disposition, value in fields:
            parts.append("--" + BOUNDARY + "\r\nContent-Disposition: " + disposition + "\r\n\r\n" + value + "\r\n")
        return "".join(parts) + "--" + BOUNDARY + "--\r\n"

    requests = [
        req("GET", "/", "GET|HEAD /"),
        req("GET", "/things/create", "GET|HEAD things/create", note="registered before things/{thing}"),
        req("GET", "/things/7", T),
        req("HEAD", "/things/7", T),
        req("get", "/things/7", T, "php:approx", note="PHP uppercases the method; an upstream may not"),
        req("POST", "/things", "POST things"),
        req("POST", "/things/7", None, "php:unmatched", note="no POST route: PHP answers 405"),
        req("OPTIONS", "/things/7", None, "php:unmatched", note="PHP answers OPTIONS itself"),
        req("POST", "/things/7", PUT, content_type=FORM, body="_method=PUT"),
        req("POST", "/things/7", DEL, content_type=FORM, body="_method=delete"),
        req("POST", "/things/7", DEL, content_type=FORM, body="_method=PUT&_method=DELETE", note="the last one wins"),
        req("POST", "/things/7", PUT, content_type=FORM, body=".method=PUT", note="PHP names .method _method"),
        req("POST", "/things/7", PUT, content_type=FORM, body="+_method=PUT", note="a leading space is dropped"),
        req("POST", "/things/7", PUT, content_type=FORM, body="_method%00x=PUT", note="a name ends at a NUL byte"),
        req("POST", "/things/7", None, "php:unmatched", content_type=FORM, body="+method=PUT",
            note="a leading space is dropped, so this is `method`"),
        req("POST", "/things/7", None, "php:unmatched", content_type=FORM, body="payment_method=PUT"),
        req("POST", "/things/7", ..., "php:approx", content_type=FORM, body="_method[]=PUT", note="PHP's 400"),
        req("POST", "/things/7", ..., "php:approx", content_type=FORM, body="_method=PU+T", note="PHP's 400"),
        req("POST", "/things/7", PUT, headers={"X-HTTP-Method-Override": "PATCH"}),
        req("POST", "/things/7", DEL, headers={"X-HTTP-Method-Override": "0"}, content_type=FORM, body="_method=DELETE",
            note="an override header of 0 doesn't count"),
        req("POST", "/things/7", DEL, headers={"X-HTTP-Method-Override": "DELETE"}, content_type=FORM, body="_method=PUT",
            note="the header comes first"),
        req("POST", "/things/7?_method=PUT", PUT, note="the query's _method"),
        req("POST", "/things/7?_method=PUT", PUT, content_type=FORM, body="a=1"),
        req("POST", "/things/7?_method=PUT", DEL, content_type=FORM, body="_method=DELETE", note="the body comes first"),
        req("POST", "/things/7", PUT, content_type=JSON, body="{\"_method\":\"PUT\"}"),
        req("POST", "/things/7", PUT, content_type="application/vnd.api+json; charset=utf-8", body="{\"_method\":\"put\"}"),
        req("POST", "/things/7", None, "php:unmatched", content_type=JSON, body="{\"_method\":5}",
            note="a non-string _method leaves POST"),
        req("POST", "/things/7?_method=PUT", None, "php:unmatched", content_type=JSON, body="{\"_method\":null}",
            note="the body's null _method hides the query's"),
        req("POST", "/things/7?_method=PUT", PUT, content_type=JSON, body="[\"_method\"]", note="a list has no _method"),
        req("POST", "/things/7?_method=PUT", PUT, content_type=JSON, body="{\"_method\":", note="invalid JSON is empty"),
        req("POST", "/things/7", PUT, content_type="multipart/form-data; boundary=" + BOUNDARY,
            body=multipart([("form-data; name=\"note\"", "x"), ("form-data; name=\"_method\"", "PUT")])),
        req("POST", "/things/7", ..., "php:approx", content_type="multipart/form-data; boundary=" + BOUNDARY,
            body=multipart([("form-data; name*=UTF-8''_method", "PUT")]), note="PHP doesn't read name*="),
        req("GET", "/users/42", "GET|HEAD users/{id}"),
        req("GET", "/users/42/", "GET|HEAD users/{id}", note="trailing slashes are trimmed"),
        req("GET", "/users/bob", "GET|HEAD users/{name}"),
        req("GET", "/files/report.pdf", "GET|HEAD files/{name}.{ext}"),
        req("GET", "/files/report.tar.gz", "GET|HEAD files/{name}.{ext}"),
        req("GET", "/files/report", FB, note="no dot: the fallback"),
        req("GET", "/posts", "GET|HEAD posts/{post?}"),
        req("GET", "/posts/hello", "GET|HEAD posts/{post?}"),
        req("GET", "/docs/a/b/c", "GET|HEAD docs/{path}"),
        req("GET", "/docs", FB, note="docs/{path} needs the slash, which rtrim removed"),
        req("GET", "/codes/123", "GET|HEAD codes/{code}"),
        req("GET", "/codes/%D9%A1%D9%A2%D9%A3", "GET|HEAD codes/{code}", note="\\d under PHP's u flag is \\p{Nd}"),
        req("GET", "/codes/12", FB),
        req("GET", "/slugs/abc", "GET|HEAD slugs/{slug}", "php:approx"),
        req("GET", "/dashboard", "GET|HEAD //{account}.example.com/dashboard", host="acme.example.com"),
        req("GET", "/dashboard", "GET|HEAD //{account}.example.com/dashboard", host="ACME.Example.COM:8443"),
        req("GET", "/dashboard", "GET|HEAD dashboard", host="example.com"),
        req("GET", "/secure-only", "GET|HEAD secure-only", secure=True),
        req("GET", "/secure-only", FB, secure=False),
        req("GET", "/dupe", "GET|HEAD|POST dupe", "php:approx", note="the later route replaces the earlier for GET"),
        req("POST", "/dupe", "GET|HEAD|POST dupe", "php:approx"),
        req("GET", "/things/caf%C3%A9", T),
        req("GET", "/things/%FF", None, "php:unmatched", note="not UTF-8: PHP's u-flag regexes match nothing"),
        req("GET", "/things/a%2Fb", FB, note="an encoded slash is a slash for the router"),
        req("GET", "/things/a%zz", T, note="rawurldecode keeps a % that doesn't start an escape"),
    ]

    document = {
        "description": "The connector's shared test vectors (docs/connector.md). `signing`: the routing table's and the directives' signatures, computed with an implementation independent of the three suites. `matching`: PHP routes as php-facts lists them (router order, domain routes first, fallbacks last) and requests; `route` is the route Laravel 13's router matches (null: none, 404 or 405; absent: PHP refuses the request or reads it in a way no table can, so only the connector's answer is given), checked by the PHP suite against Laravel's router (also as a route:cache collection); `compiled` is what the table compiler writes for a route, checked by the Rust suite; `connector` is the connector's decision with every route owned by the generated app (a route ID, or php:<fallback>), checked by the Go suite. A route marked `shared` has a method, domain and URI another route has: the compiler marks both approximate. `headers`: the project's HTTP headers by family, `replay` (the differential test's harness), `bridge` (the bridge's signing and transport) and `connector` (the connector's own); a replay guard acts on the first two only, checked by every suite.",
        "signing": signing,
        "matching": {"routes": routes, "requests": requests},
        "headers": HEADERS,
    }
    return json.dumps(document, ensure_ascii=False, indent=4) + "\n"


# Generated apps cannot read the shared fixture. Copy its app key and route headers
# into both templates, but only the route mismatches for each app's own audience.
# The two generators check these copies against the complete fixture.
TEMPLATE_COPIES = [
    ("crates/cognate-gen/templates/laravel-rust/route_check.rs", "laravel-rust", 'const SHARED_VECTORS: &str = r#"', '"#;'),
    ("crates/cognate-go-gen/templates/laravel-go/php/php_test.go", "laravel-go", "const cognateSharedVectors = `", "`"),
]


def shared_copy(audience):
    signing = json.loads(connector())["signing"]
    mismatches = [row for row in signing["directive"]["route_mismatch"] if row["audience"] == audience]
    if not mismatches:
        raise SystemExit("no route mismatch vectors for " + audience)
    lists = [
        ("route_mismatch", mismatches),
        ("route_header", signing["route_header"]),
    ]
    parts = ['"app_key": ' + json.dumps(signing["app_key"])]
    for name, items in lists:
        rows = ",\n".join(json.dumps(item, sort_keys=True) for item in items)
        parts.append('"' + name + '": [\n' + rows + "\n]")
    return "{\n" + ",\n".join(parts) + "\n}"


def template_copy(path, audience, start, end):
    def make():
        with open(os.path.join(ROOT, path), encoding="utf-8", newline="") as f:
            text = f.read()
        head, found, rest = text.partition(start)
        if not found:
            raise SystemExit(path + ": no " + start)
        _, found, tail = rest.partition(end)
        if not found:
            raise SystemExit(path + ": no " + end + " after " + start)
        copy = shared_copy(audience)
        if end in copy:
            raise SystemExit(path + ": the copy holds " + end)
        return head + start + copy + end + tail

    return make


FILES = [(BRIDGE_FILE, bridge), (CONNECTOR_FILE, connector)] + [
    (path, template_copy(path, audience, start, end))
    for path, audience, start, end in TEMPLATE_COPIES
]


def main(argv):
    write = argv[1:] == ["--write"]
    if argv[1:] not in ([], ["--write"]):
        print(__doc__)
        return 2
    status = 0
    for path, make in FILES:
        text = make()
        full = os.path.join(ROOT, path)
        if write:
            with open(full, "w", encoding="utf-8", newline="\n") as out:
                out.write(text)
            print("wrote", path)
            continue
        with open(full, encoding="utf-8", newline="") as f:
            committed = f.read()
        if committed == text:
            print("same:", path)
        else:
            print("DIFFERS:", path, "(python3 tools/vectors/generate.py --write, then read the diff)")
            status = 1
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv))
