//! The wire protocol, `phrust.bridge/1`: endpoints, headers, and signatures.
//!
//! Every request is signed with HMAC-SHA256 under a key derived from `APP_KEY`; every response to
//! a verified request is signed back, bound to the request's nonce. The PHP side
//! (`Phrust\Bridge\Signer`) computes the same values; the test vectors below are shared with its
//! test suite. See `docs/bridge.md` for the full description.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

use crate::error::BridgeError;

/// The protocol name and major version, as the health endpoint reports it.
pub const PROTOCOL: &str = "phrust.bridge/1";

/// The context string of request signatures, and the input of the key derivation.
pub const CONTEXT: &str = "phrust-bridge/v1";

/// The context string of response signatures.
pub const RESPONSE_CONTEXT: &str = "phrust-bridge/v1/response";

/// The context string of forwarded requests (`http_forward`): a request whose body is streamed,
/// so the signature covers the envelope instead of the body.
pub const FORWARD_CONTEXT: &str = "phrust-bridge/v1/forward";

/// The context string of the signature PHP puts on a forwarded request's response.
pub const FORWARD_RESPONSE_CONTEXT: &str = "phrust-bridge/v1/forward-response";

/// The context string of a call's binary result (a PHP `Download`): the metadata header and the
/// bytes' SHA-256.
pub const DOWNLOAD_CONTEXT: &str = "phrust-bridge/v1/download";

/// The context string of a queued call's envelope. PHP signs it when it pushes the job and checks
/// it before the worker runs it; the Rust side never needs it.
pub const JOB_CONTEXT: &str = "phrust-bridge/v1/job";

/// The context string of a PHP -> Rust callback request.
pub const CALLBACK_CONTEXT: &str = "phrust-bridge/v1/callback";

/// The context string of the Rust app's answer to a callback.
pub const CALLBACK_RESPONSE_CONTEXT: &str = "phrust-bridge/v1/callback-response";

/// Unix time of the request, in seconds.
pub const HEADER_TIMESTAMP: &str = "x-phrust-timestamp";
/// A random value used once (16 to 128 characters from `A-Z a-z 0-9 _ -`).
pub const HEADER_NONCE: &str = "x-phrust-nonce";
/// Lowercase hex HMAC-SHA256 of the request, or of the response.
pub const HEADER_SIGNATURE: &str = "x-phrust-signature";
/// The schema digest the caller was generated from; PHP answers `409 schema_mismatch` when it differs.
pub const HEADER_SCHEMA: &str = "x-phrust-schema";
/// Makes a call safe to repeat: PHP returns the first outcome for a repeated key.
pub const HEADER_IDEMPOTENCY_KEY: &str = "idempotency-key";
/// A forwarded request's envelope: base64url (no padding) of a JSON object with the client's
/// address, scheme, host, body length and contexts. Signed through its SHA-256.
pub const HEADER_FORWARD: &str = "x-phrust-forward";
/// A binary result's metadata: base64url (no padding) of `{"length", "name", "type"}`.
pub const HEADER_DOWNLOAD: &str = "x-phrust-download";
/// A callback's ID, the same each time PHP sends the same callback again.
pub const HEADER_CALLBACK_ID: &str = "x-phrust-callback-id";

/// A 32-byte signing key.
#[derive(Clone)]
pub struct SigningKey([u8; 32]);

impl SigningKey {
    /// Derives the bridge's signing key from an `APP_KEY` value (`base64:...` or the raw key):
    /// HMAC-SHA256 of `"phrust-bridge/v1"` under the decoded key bytes.
    ///
    /// # Errors
    ///
    /// Fails when the key is empty or its `base64:` part isn't valid base64.
    pub fn from_app_key(app_key: &str) -> Result<Self, BridgeError> {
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

        Ok(Self(mac(&raw, [CONTEXT.as_bytes()])))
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
/// the browser sent it), timestamp, nonce, and the SHA-256 of the `X-Phrust-Forward` header's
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
/// `X-Phrust-Download` header's value, and the bytes' SHA-256 (lowercase hex).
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

/// Encodes a forward envelope for the `X-Phrust-Forward` header.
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
                "phrust-bridge/v1\nPOST\ncall\n1764669600\n00112233445566778899aabbccddeeff\n{}",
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
