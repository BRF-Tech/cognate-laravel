//! The wire protocol, `cognate.bridge/1`: endpoints, headers, and signatures.
//!
//! Every request is signed with HMAC-SHA256 under a key derived from `APP_KEY`; every response to
//! a verified request is signed back, bound to the request's nonce. The PHP side
//! (`Cognate\Bridge\Signer`) computes the same values; the test vectors below are shared with its
//! test suite. See `docs/bridge.md` for the full description.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

use crate::error::BridgeError;

/// The protocol name and major version, as the health endpoint reports it.
pub const PROTOCOL: &str = "cognate.bridge/1";

/// The context string of request signatures, and the input of the key derivation.
pub const CONTEXT: &str = "cognate-bridge/v1";

/// The context string of response signatures.
pub const RESPONSE_CONTEXT: &str = "cognate-bridge/v1/response";

/// The context string of forwarded requests (`http_forward`): a request whose body is streamed,
/// so the signature covers the envelope instead of the body.
pub const FORWARD_CONTEXT: &str = "cognate-bridge/v1/forward";

/// The context string of the signature PHP puts on a forwarded request's response.
pub const FORWARD_RESPONSE_CONTEXT: &str = "cognate-bridge/v1/forward-response";

/// The context string of a call's binary result (a PHP `Download`): the metadata header and the
/// bytes' SHA-256.
pub const DOWNLOAD_CONTEXT: &str = "cognate-bridge/v1/download";

/// The context string of a queued call's envelope. PHP signs it when it pushes the job and checks
/// it before the worker runs it; the Rust side never needs it.
pub const JOB_CONTEXT: &str = "cognate-bridge/v1/job";

/// The context string of a PHP -> Rust callback request.
pub const CALLBACK_CONTEXT: &str = "cognate-bridge/v1/callback";

/// The context string of the Rust app's answer to a callback.
pub const CALLBACK_RESPONSE_CONTEXT: &str = "cognate-bridge/v1/callback-response";

/// The key context of a peer audience, before the audience: calls and forwards to an app that
/// hosts packages for the others (a Laravel Go or Laravel Rust app) are signed with
/// `HMAC-SHA256(APP_KEY bytes, "cognate-bridge/v1/peer/<audience>")`, so a key of one audience
/// signs nothing for another, nor for PHP (`docs/bridge-peers.md`).
pub const PEER_CONTEXT_PREFIX: &str = "cognate-bridge/v1/peer/";

/// The audience of a Laravel Go app.
pub const AUDIENCE_GO: &str = "laravel-go";

/// The audience of a Laravel Rust app.
pub const AUDIENCE_RUST: &str = "laravel-rust";

/// The key context of a peer audience. Audiences are data (a later target adds its own), but each
/// must be a plain name: lowercase words of letters and digits joined by `-`, at most 64 bytes.
///
/// # Errors
///
/// Fails when `audience` isn't such a name.
pub fn peer_context(audience: &str) -> Result<String, BridgeError> {
    let plain = audience.len() <= 64
        && audience.starts_with(|c: char| c.is_ascii_lowercase())
        && audience.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        });
    if !plain {
        return Err(BridgeError::config(format!(
            "`{audience}` isn't a peer audience: lowercase words joined by `-`, such as laravel-go"
        )));
    }
    Ok(format!("{PEER_CONTEXT_PREFIX}{audience}"))
}

/// Unix time of the request, in seconds.
pub const HEADER_TIMESTAMP: &str = "x-cognate-bridge-timestamp";
/// A random value used once (16 to 128 characters from `A-Z a-z 0-9 _ -`).
pub const HEADER_NONCE: &str = "x-cognate-bridge-nonce";
/// Lowercase hex HMAC-SHA256 of the request, or of the response.
pub const HEADER_SIGNATURE: &str = "x-cognate-bridge-signature";
/// The schema digest the caller was generated from; PHP answers `409 schema_mismatch` when it differs.
pub const HEADER_SCHEMA: &str = "x-cognate-bridge-schema";
/// Makes a call safe to repeat: PHP returns the first outcome for a repeated key.
pub const HEADER_IDEMPOTENCY_KEY: &str = "idempotency-key";
/// A forwarded request's envelope: base64url (no padding) of a JSON object with the client's
/// address, scheme, host, body length and contexts. Signed through its SHA-256.
pub const HEADER_FORWARD: &str = "x-cognate-bridge-forward";
/// A binary result's metadata: base64url (no padding) of `{"length", "name", "type"}`.
pub const HEADER_DOWNLOAD: &str = "x-cognate-bridge-download";
/// A callback's ID, the same each time PHP sends the same callback again.
pub const HEADER_CALLBACK_ID: &str = "x-cognate-bridge-callback-id";

/// The connector's directive context (`docs/connector.md`): an answer that tells the connector
/// where a request belongs is signed under it, with the answering app's peer key
/// ([`SigningKey::peer`]).
pub const DIRECTIVE_CONTEXT: &str = "cognate-connector/v1/directive";
/// The connector's nonce for one request it sends to a generated app (32 lowercase hex digits).
/// The connector strips any copy a client sends.
pub const HEADER_COGNATE_NONCE: &str = "x-cognate-nonce";
/// `1` when the connector holds the request's whole body and can send it to PHP instead, `0`
/// when it can't.
pub const HEADER_COGNATE_REPLAYABLE: &str = "x-cognate-replayable";
/// A directive: base64url (no padding) of its JSON.
pub const HEADER_COGNATE_DIRECTIVE: &str = "x-cognate-directive";
/// The directive's signature ([`directive_payload`]).
pub const HEADER_COGNATE_DIRECTIVE_SIGNATURE: &str = "x-cognate-directive-signature";
/// The route the connector chose for the request, as [`route_header`] writes its ID. A generated
/// app compares it with its own match and answers [`route_mismatch_directive`] when they differ.
pub const HEADER_COGNATE_ROUTE: &str = "x-cognate-route";
/// The status a reroute answers with, before the app's handler ran.
pub const REROUTE_STATUS: u16 = 409;
/// The reroute directive for a pending PHP flash, as the connector reads it (keys sorted).
const FLASH_REROUTE: &str = r#"{"kind":"reroute","reason":"flash_pending","to":"php","v":1}"#;
/// The same for a request whose input only PHP can judge.
const INPUT_REROUTE: &str = r#"{"kind":"reroute","reason":"input","to":"php","v":1}"#;

/// A 32-byte signing key.
#[derive(Clone)]
pub struct SigningKey([u8; 32]);

impl SigningKey {
    /// Derives the bridge's signing key from an `APP_KEY` value (`base64:...` or the raw key):
    /// HMAC-SHA256 of `"cognate-bridge/v1"` under the decoded key bytes.
    ///
    /// # Errors
    ///
    /// Fails when the key is empty or its `base64:` part isn't valid base64.
    pub fn from_app_key(app_key: &str) -> Result<Self, BridgeError> {
        Self::derive(app_key, CONTEXT)
    }

    /// Derives a signing key from an `APP_KEY` value under a key context: HMAC-SHA256 of
    /// `context` under the decoded key bytes. [`from_app_key`](Self::from_app_key) is the
    /// bridge's own context; [`peer`](Self::peer) a peer audience's.
    ///
    /// # Errors
    ///
    /// Fails when the key is empty or its `base64:` part isn't valid base64.
    pub fn derive(app_key: &str, context: &str) -> Result<Self, BridgeError> {
        let raw = match app_key.strip_prefix("base64:") {
            Some(encoded) => BASE64.decode(encoded).map_err(|_| {
                BridgeError::config("APP_KEY has a `base64:` prefix but isn't valid base64")
            })?,
            None => app_key.as_bytes().to_vec(),
        };
        if raw.is_empty() {
            return Err(BridgeError::config(
                "the bridge needs APP_KEY to sign requests",
            ));
        }

        Ok(Self(mac(&raw, [context.as_bytes()])))
    }

    /// The key that signs calls and forwards to a peer of this audience, such as
    /// [`AUDIENCE_GO`].
    ///
    /// # Errors
    ///
    /// Fails when the key is empty or invalid, or the audience isn't a plain name.
    pub fn peer(app_key: &str, audience: &str) -> Result<Self, BridgeError> {
        Self::derive(app_key, &peer_context(audience)?)
    }

    /// The key as lowercase hex, for the shared test vectors only.
    #[cfg(test)]
    pub(crate) fn hex(&self) -> String {
        hex::encode(self.0)
    }

    /// The HMAC-SHA256 of `payload`, as lowercase hex.
    #[must_use]
    pub fn sign(&self, payload: &str) -> String {
        hex::encode(mac(&self.0, [payload.as_bytes()]))
    }

    /// Whether `signature` (hex) is the signature of `payload`, compared in constant time.
    #[must_use]
    pub fn verify(&self, payload: &str, signature: &str) -> bool {
        let Ok(signature) = hex::decode(signature) else {
            return false;
        };
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.0).expect("HMAC accepts keys of any length");
        mac.update(payload.as_bytes());
        mac.verify_slice(&signature).is_ok()
    }
}

impl std::fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SigningKey([redacted])")
    }
}

fn mac<'a>(key: &[u8], parts: impl IntoIterator<Item = &'a [u8]>) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts keys of any length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

/// Lowercase hex SHA-256.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// What a request signs: context, method, endpoint (such as `call` or `auth/user`, the path
/// after the bridge prefix), timestamp, nonce, and the body's SHA-256, one per line.
#[must_use]
pub fn request_payload(
    method: &str,
    endpoint: &str,
    timestamp: &str,
    nonce: &str,
    body: &[u8],
) -> String {
    format!(
        "{CONTEXT}\n{}\n{endpoint}\n{timestamp}\n{nonce}\n{}",
        method.to_ascii_uppercase(),
        sha256_hex(body)
    )
}

/// What a response signs: context, the request's nonce, the status, and the body's SHA-256.
#[must_use]
pub fn response_payload(nonce: &str, status: u16, body: &[u8]) -> String {
    format!(
        "{RESPONSE_CONTEXT}\n{nonce}\n{status}\n{}",
        sha256_hex(body)
    )
}

/// What a forwarded request signs: context, method, the target (the original path and query, as
/// the browser sent it), timestamp, nonce, and the SHA-256 of the `X-Cognate-Bridge-Forward` header's
/// value. The body isn't signed: it is streamed, and its length is in the envelope.
#[must_use]
pub fn forward_payload(
    method: &str,
    target: &str,
    timestamp: &str,
    nonce: &str,
    envelope: &str,
) -> String {
    format!(
        "{FORWARD_CONTEXT}
{}
{target}
{timestamp}
{nonce}
{}",
        method.to_ascii_uppercase(),
        sha256_hex(envelope.as_bytes())
    )
}

/// What PHP signs on a forwarded request's response: context, the request's nonce and the
/// status. The body isn't signed: it is streamed to the browser as PHP writes it.
#[must_use]
pub fn forward_response_payload(nonce: &str, status: u16) -> String {
    format!(
        "{FORWARD_RESPONSE_CONTEXT}
{nonce}
{status}"
    )
}

/// What PHP signs on a binary result: context, the request's nonce, the status, the SHA-256 of the
/// `X-Cognate-Bridge-Download` header's value, and the bytes' SHA-256 (lowercase hex).
#[must_use]
pub fn download_payload(nonce: &str, status: u16, meta: &str, body_sha256: &str) -> String {
    format!(
        "{DOWNLOAD_CONTEXT}\n{nonce}\n{status}\n{}\n{body_sha256}",
        sha256_hex(meta.as_bytes())
    )
}

/// What a PHP -> Rust callback signs: like a request, under the callback context, with
/// `callback/<name>` as the endpoint.
#[must_use]
pub fn callback_payload(endpoint: &str, timestamp: &str, nonce: &str, body: &[u8]) -> String {
    format!(
        "{CALLBACK_CONTEXT}\nPOST\n{endpoint}\n{timestamp}\n{nonce}\n{}",
        sha256_hex(body)
    )
}

/// What the Rust app signs on its answer to a callback: context, the callback's nonce, the
/// status, and the body's SHA-256.
#[must_use]
pub fn callback_response_payload(nonce: &str, status: u16, body: &[u8]) -> String {
    format!(
        "{CALLBACK_RESPONSE_CONTEXT}\n{nonce}\n{status}\n{}",
        sha256_hex(body)
    )
}

/// What a directive's signature signs: the context, the connector's nonce for the request, the
/// answer's status and the SHA-256 of the `X-Cognate-Directive` value, one per line.
#[must_use]
pub fn directive_payload(nonce: &str, status: u16, header: &str) -> String {
    format!(
        "{DIRECTIVE_CONTEXT}\n{nonce}\n{status}\n{}",
        sha256_hex(header.as_bytes())
    )
}

/// The `X-Cognate-Directive` value and its signature that send a request to PHP because PHP's
/// session holds a flash for it (`flash_pending`), for an answer of [`REROUTE_STATUS`] to the
/// connector's request `nonce`, signed with `key` (the app's peer key).
///
/// # Errors
///
/// Fails when `nonce` isn't 32 lowercase hex digits: the request didn't come from the connector.
pub fn flash_reroute_directive(
    key: &SigningKey,
    nonce: &str,
) -> Result<(String, String), BridgeError> {
    reroute_directive(key, nonce, FLASH_REROUTE)
}

/// [`flash_reroute_directive`] for a request whose input only PHP can judge (`input`).
///
/// # Errors
///
/// Fails when `nonce` isn't 32 lowercase hex digits: the request didn't come from the connector.
pub fn input_reroute_directive(
    key: &SigningKey,
    nonce: &str,
) -> Result<(String, String), BridgeError> {
    reroute_directive(key, nonce, INPUT_REROUTE)
}

fn reroute_directive(
    key: &SigningKey,
    nonce: &str,
    json: &str,
) -> Result<(String, String), BridgeError> {
    if nonce.len() != 32
        || !nonce
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(BridgeError::invalid(
            "X-Cognate-Nonce isn't 32 lowercase hex digits",
        ));
    }
    let header = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json);
    let signature = key.sign(&directive_payload(nonce, REROUTE_STATUS, &header));

    Ok((header, signature))
}

/// A route ID as the `X-Cognate-Route` value: each byte of its UTF-8 that is `%`, below 0x20 or
/// above 0x7e becomes `%XX` (upper-case hex), every other byte stays. The connector writes the
/// route it chose this way, the generated app its own match, and the two are compared as text.
#[must_use]
pub fn route_header(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for b in id.bytes() {
        if b == b'%' || !(0x20..=0x7e).contains(&b) {
            out.push_str(&format!("%{b:02X}"));
        } else {
            out.push(char::from(b));
        }
    }
    out
}

/// The connector's nonce for a request, from its `X-Cognate-Nonce` value: 32 lowercase hex digits,
/// or `""` when the request carried none (or something else), so an answer bound to it can't pass
/// for an answer to a request the connector sent.
#[must_use]
pub fn connector_nonce(value: Option<&str>) -> &str {
    match value {
        Some(n) if n.len() == 32 && n.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) => n,
        _ => "",
    }
}

/// The `X-Cognate-Directive` value and its signature that tell the connector the app matched
/// another route than the one it chose (`route_mismatch`, an `error` directive the connector
/// answers with `502` and never replays): `expected` is the `X-Cognate-Route` value as received
/// (`""` without one), `matched` the app's own route as [`route_header`] writes it (`""` for
/// none). Signed with `key` (the app's peer key) for an answer of [`REROUTE_STATUS`], bound to
/// `nonce` ([`connector_nonce`]).
#[must_use]
pub fn route_mismatch_directive(
    key: &SigningKey,
    nonce: &str,
    expected: &str,
    matched: &str,
) -> (String, String) {
    let json = serde_json::json!({
        "code": "route_mismatch",
        "expected": expected,
        "kind": "error",
        "matched": matched,
        "v": 1,
    });
    // serde_json's map is sorted (no preserve_order): the keys are in the connector's order.
    let header = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json.to_string());
    let signature = key.sign(&directive_payload(nonce, REROUTE_STATUS, &header));
    (header, signature)
}

/// Encodes a forward envelope for the `X-Cognate-Bridge-Forward` header.
#[must_use]
pub fn encode_envelope(envelope: &serde_json::Value) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(envelope.to_string())
}

/// A fresh nonce: 16 random bytes as 32 hex characters.
///
/// # Errors
///
/// Fails when the operating system has no randomness to give.
pub fn nonce() -> Result<String, BridgeError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|error| BridgeError::config(format!("no randomness for a nonce: {error}")))?;
    Ok(hex::encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shared vectors (`php/tests/fixtures/bridge-vectors.json`), read by the PHP suite too
    /// (examples/medialibrary/php/tests/Feature/SignerVectorTest.php): both sides must produce
    /// these exact values. The key is a public test value.
    fn vectors() -> serde_json::Value {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../php/tests/fixtures/bridge-vectors.json"
        )))
        .expect("the shared vectors are JSON")
    }

    /// A string of the shared vectors, by JSON pointer.
    fn text(vectors: &serde_json::Value, pointer: &str) -> String {
        vectors
            .pointer(pointer)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_else(|| panic!("the shared vectors have no string at {pointer}"))
            .to_owned()
    }

    /// A status of the shared vectors, by JSON pointer.
    fn status(vectors: &serde_json::Value, pointer: &str) -> u16 {
        vectors
            .pointer(pointer)
            .and_then(serde_json::Value::as_u64)
            .and_then(|status| u16::try_from(status).ok())
            .unwrap_or_else(|| panic!("the shared vectors have no status at {pointer}"))
    }

    #[test]
    fn signatures_match_the_shared_vectors() {
        let vectors = vectors();
        let key = SigningKey::from_app_key(&text(&vectors, "/app_key")).unwrap();
        let nonce = text(&vectors, "/nonce");
        let body = text(&vectors, "/request/body");
        let payload = request_payload(
            &text(&vectors, "/request/method"),
            &text(&vectors, "/request/endpoint"),
            &text(&vectors, "/timestamp"),
            &nonce,
            body.as_bytes(),
        );

        assert_eq!(
            payload,
            format!(
                "cognate-bridge/v1\nPOST\ncall\n1764669600\n00112233445566778899aabbccddeeff\n{}",
                sha256_hex(body.as_bytes())
            )
        );
        let signature = text(&vectors, "/request/signature");
        assert_eq!(key.sign(&payload), signature);
        assert!(key.verify(&payload, &signature));

        let response = response_payload(
            &nonce,
            status(&vectors, "/response/status"),
            text(&vectors, "/response/body").as_bytes(),
        );
        assert_eq!(key.sign(&response), text(&vectors, "/response/signature"));
    }

    #[test]
    fn forward_signatures_match_the_shared_vectors() {
        let vectors = vectors();
        let key = SigningKey::from_app_key(&text(&vectors, "/app_key")).unwrap();
        let nonce = text(&vectors, "/nonce");
        // Keys in sorted order: the same text with or without serde_json's `preserve_order`.
        let fields: serde_json::Value =
            serde_json::from_str(&text(&vectors, "/forward/envelope_json")).unwrap();
        let envelope = encode_envelope(&fields);
        assert_eq!(envelope, text(&vectors, "/forward/envelope"));
        let payload = forward_payload(
            &text(&vectors, "/forward/method"),
            &text(&vectors, "/forward/target"),
            &text(&vectors, "/timestamp"),
            &nonce,
            &envelope,
        );

        assert_eq!(key.sign(&payload), text(&vectors, "/forward/signature"));
        assert_eq!(
            key.sign(&forward_response_payload(
                &nonce,
                status(&vectors, "/forward_response/status")
            )),
            text(&vectors, "/forward_response/signature")
        );
    }

    #[test]
    fn download_and_callback_signatures_match_the_shared_vectors() {
        let vectors = vectors();
        let key = SigningKey::from_app_key(&text(&vectors, "/app_key")).unwrap();
        let nonce = text(&vectors, "/nonce");
        let fields: serde_json::Value =
            serde_json::from_str(&text(&vectors, "/download/meta_json")).unwrap();
        let meta = encode_envelope(&fields);
        assert_eq!(meta, text(&vectors, "/download/meta"));
        let bytes = text(&vectors, "/download/bytes");
        assert_eq!(
            key.sign(&download_payload(
                &nonce,
                status(&vectors, "/download/status"),
                &meta,
                &sha256_hex(bytes.as_bytes())
            )),
            text(&vectors, "/download/signature")
        );

        assert_eq!(
            key.sign(&callback_payload(
                &text(&vectors, "/callback/endpoint"),
                &text(&vectors, "/timestamp"),
                &nonce,
                text(&vectors, "/callback/body").as_bytes()
            )),
            text(&vectors, "/callback/signature")
        );
        assert_eq!(
            key.sign(&callback_response_payload(
                &nonce,
                status(&vectors, "/callback_response/status"),
                text(&vectors, "/callback_response/body").as_bytes()
            )),
            text(&vectors, "/callback_response/signature")
        );
    }

    /// The connector's shared vectors (`php/tests/fixtures/connector-vectors.json`), read by the
    /// Go connector's and the PHP suite's tests too.
    fn connector_vectors() -> serde_json::Value {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../php/tests/fixtures/connector-vectors.json"
        )))
        .expect("the connector's vectors are JSON")
    }

    #[test]
    fn the_flash_reroute_directive_matches_the_shared_vectors() {
        let vectors = connector_vectors();
        let app_key = text(&vectors, "/signing/app_key");
        let nonce = text(&vectors, "/signing/nonce");
        assert_eq!(
            text(&vectors, "/signing/directive/context"),
            DIRECTIVE_CONTEXT
        );
        let audience = text(&vectors, "/signing/directive/reroute/audience");
        assert_eq!(audience, AUDIENCE_RUST);
        let key = SigningKey::peer(&app_key, &audience).unwrap();
        assert_eq!(key.hex(), text(&vectors, "/signing/directive/reroute/key"));
        assert_eq!(
            status(&vectors, "/signing/directive/reroute/status"),
            REROUTE_STATUS
        );
        assert_eq!(
            FLASH_REROUTE,
            text(&vectors, "/signing/directive/reroute/json")
        );

        let (header, signature) = flash_reroute_directive(&key, &nonce).unwrap();
        assert_eq!(header, text(&vectors, "/signing/directive/reroute/header"));
        assert_eq!(
            signature,
            text(&vectors, "/signing/directive/reroute/signature")
        );

        // Bound to the nonce and to the key: another nonce or the bridge's own key signs
        // something else.
        let other = "0123456789abcdef0123456789abcdef";
        assert_ne!(flash_reroute_directive(&key, other).unwrap().1, signature);
        let bridge_key = SigningKey::from_app_key(&app_key).unwrap();
        assert_ne!(
            flash_reroute_directive(&bridge_key, &nonce).unwrap().1,
            signature
        );
    }

    /// The `flash_reroute` and `input_reroute` lists: each laravel-rust entry signs as listed, a
    /// refused nonce signs nothing (the other audiences' entries are their apps').
    #[test]
    fn the_reroute_lists_match_for_this_audience() {
        the_list_matches("flash_reroute", FLASH_REROUTE, flash_reroute_directive);
        the_list_matches("input_reroute", INPUT_REROUTE, input_reroute_directive);
    }

    type Sign = fn(&SigningKey, &str) -> Result<(String, String), BridgeError>;

    fn the_list_matches(
        name: &str,
        json: &str,
        sign: Sign,
    ) {
        let vectors = connector_vectors();
        let app_key = text(&vectors, "/signing/app_key");
        let list = vectors
            .pointer(&format!("/signing/directive/{name}"))
            .and_then(serde_json::Value::as_array)
            .expect("the connector's vectors have the reroute directives");
        let mut own = 0;
        for d in list {
            let field = |k: &str| d[k].as_str().unwrap_or_default().to_owned();
            if field("audience") != AUDIENCE_RUST {
                continue;
            }
            own += 1;
            let key = SigningKey::peer(&app_key, AUDIENCE_RUST).unwrap();
            assert_eq!(key.hex(), field("key"));
            let signed = sign(&key, &field("nonce"));
            if d["refused"].as_bool() == Some(true) {
                assert!(signed.is_err(), "{d}");
                continue;
            }
            assert_eq!(d["status"].as_u64(), Some(u64::from(REROUTE_STATUS)), "{d}");
            assert_eq!(field("json"), json);
            assert_eq!(
                signed.unwrap(),
                (field("header"), field("signature")),
                "{d}"
            );
        }
        assert!(own >= 2, "{own} laravel-rust entries");
    }

    #[test]
    fn route_mismatches_and_route_headers_match_the_shared_vectors() {
        let vectors = connector_vectors();
        let app_key = text(&vectors, "/signing/app_key");
        let list = vectors
            .pointer("/signing/directive/route_mismatch")
            .and_then(serde_json::Value::as_array)
            .expect("the connector's vectors have route_mismatch directives");
        let mut rust = 0;
        for d in list {
            let s = |k: &str| d[k].as_str().unwrap().to_owned();
            if s("audience") != AUDIENCE_RUST {
                continue;
            }
            rust += 1;
            let key = SigningKey::peer(&app_key, AUDIENCE_RUST).unwrap();
            let json: serde_json::Value = serde_json::from_str(&s("json")).unwrap();
            let (header, signature) = route_mismatch_directive(
                &key,
                &s("nonce"),
                json["expected"].as_str().unwrap(),
                json["matched"].as_str().unwrap(),
            );
            assert_eq!(header, s("header"));
            assert_eq!(signature, s("signature"));
            assert_eq!(d["status"].as_u64(), Some(u64::from(REROUTE_STATUS)));
        }
        assert!(rust >= 2, "{rust} laravel-rust route_mismatch vectors");

        let headers = vectors
            .pointer("/signing/route_header")
            .and_then(serde_json::Value::as_array)
            .expect("the connector's vectors have route headers");
        assert!(headers.len() >= 5);
        for r in headers {
            assert_eq!(
                route_header(r["id"].as_str().unwrap()),
                r["header"].as_str().unwrap()
            );
        }
    }

    #[test]
    fn only_a_connector_nonce_binds_an_answer() {
        let nonce = "00112233445566778899aabbccddeeff";
        assert_eq!(connector_nonce(Some(nonce)), nonce);
        for other in [
            None,
            Some(""),
            Some("0011223344556677889AABBCCDDEEFF"),
            Some("00112233445566778899aabbccddeef"),
            Some("forged"),
        ] {
            assert_eq!(connector_nonce(other), "", "{other:?}");
        }
    }

    #[test]
    fn a_reroute_needs_the_connectors_nonce() {
        let key = SigningKey::peer(
            "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            AUDIENCE_RUST,
        )
        .unwrap();
        for nonce in [
            "",
            "0123456789ABCDEF0123456789abcdef",
            "0123456789abcdef0123456789abcde",
            "0123456789abcdef0123456789abcdef0",
            "0123456789abcdef\n123456789abcdef",
        ] {
            assert!(flash_reroute_directive(&key, nonce).is_err(), "{nonce:?}");
        }
    }

    #[test]
    fn peer_keys_and_signatures_match_the_shared_vectors() {
        let vectors = vectors();
        let app_key = text(&vectors, "/app_key");
        let nonce = text(&vectors, "/nonce");
        let timestamp = text(&vectors, "/timestamp");
        let contexts = vectors
            .pointer("/peer/contexts")
            .and_then(serde_json::Value::as_object)
            .expect("the shared vectors have peer contexts");
        let audiences: Vec<&str> = contexts.keys().map(String::as_str).collect();
        assert_eq!(audiences.len(), 2);
        assert!(audiences.contains(&AUDIENCE_GO) && audiences.contains(&AUDIENCE_RUST));

        let mut keys = Vec::new();
        for audience in audiences {
            let context = text(&vectors, &format!("/peer/contexts/{audience}"));
            assert_eq!(peer_context(audience).unwrap(), context);
            let key = SigningKey::peer(&app_key, audience).unwrap();
            assert_eq!(key.hex(), text(&vectors, &format!("/peer/{audience}/key")));
            assert_eq!(
                SigningKey::derive(&app_key, &context).unwrap().hex(),
                key.hex()
            );
            assert_ne!(key.hex(), text(&vectors, "/derived_key"));
            keys.push(key.hex());

            let meta = text(&vectors, "/download/meta");
            let signed = [
                (
                    "request",
                    request_payload(
                        &text(&vectors, "/request/method"),
                        &text(&vectors, "/request/endpoint"),
                        &timestamp,
                        &nonce,
                        text(&vectors, "/request/body").as_bytes(),
                    ),
                ),
                (
                    "response",
                    response_payload(
                        &nonce,
                        status(&vectors, "/response/status"),
                        text(&vectors, "/response/body").as_bytes(),
                    ),
                ),
                (
                    "forward",
                    forward_payload(
                        &text(&vectors, "/forward/method"),
                        &text(&vectors, "/forward/target"),
                        &timestamp,
                        &nonce,
                        &text(&vectors, "/forward/envelope"),
                    ),
                ),
                (
                    "forward_response",
                    forward_response_payload(&nonce, status(&vectors, "/forward_response/status")),
                ),
                (
                    "call",
                    request_payload(
                        &text(&vectors, "/peer/call/method"),
                        &text(&vectors, "/peer/call/endpoint"),
                        &timestamp,
                        &nonce,
                        text(&vectors, "/peer/call/body").as_bytes(),
                    ),
                ),
                (
                    "download",
                    download_payload(
                        &nonce,
                        status(&vectors, "/download/status"),
                        &meta,
                        &sha256_hex(text(&vectors, "/download/bytes").as_bytes()),
                    ),
                ),
            ];
            for (name, payload) in signed {
                assert_eq!(
                    key.sign(&payload),
                    text(&vectors, &format!("/peer/{audience}/{name}")),
                    "{audience} {name}"
                );
            }
        }
        assert_ne!(keys[0], keys[1]);
    }

    #[test]
    fn an_audience_is_a_plain_name() {
        assert_eq!(
            peer_context("laravel-zig").unwrap(),
            "cognate-bridge/v1/peer/laravel-zig"
        );
        for audience in [
            "",
            "Laravel-Go",
            "laravel-go/x",
            "laravel go",
            "-go",
            "go-",
            "a--b",
            "9go",
            &"a".repeat(65),
        ] {
            assert!(peer_context(audience).is_err(), "{audience}");
            assert!(SigningKey::peer("secret", audience).is_err(), "{audience}");
        }
    }

    #[test]
    fn verification_rejects_anything_else() {
        let key = SigningKey::from_app_key(&text(&vectors(), "/app_key")).unwrap();
        let other = SigningKey::from_app_key("base64:HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=")
            .unwrap();
        let payload = request_payload("GET", "health", "1", "nonce-nonce-nonce", b"");
        let signature = key.sign(&payload);

        assert!(!other.verify(&payload, &signature));
        assert!(!key.verify(&payload.replace("health", "schema"), &signature));
        assert!(!key.verify(&payload, &signature[..62]));
        assert!(!key.verify(&payload, "not hex"));
    }

    #[test]
    fn raw_keys_and_bad_keys() {
        assert!(SigningKey::from_app_key("a raw key works too").is_ok());
        assert!(SigningKey::from_app_key("").is_err());
        assert!(SigningKey::from_app_key("base64:").is_err());
        assert!(SigningKey::from_app_key("base64:!!!").is_err());
        assert_eq!(
            format!("{:?}", SigningKey::from_app_key("secret").unwrap()),
            "SigningKey([redacted])"
        );
    }

    #[test]
    fn nonces_are_unique_hex() {
        let (a, b) = (nonce().unwrap(), nonce().unwrap());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
        assert!(a.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }
}
