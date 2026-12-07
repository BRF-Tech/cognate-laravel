//! Binary results: a PHP method that returns a `Cognate\Bridge\Download` (an Excel export, a PDF,
//! a resized image) answers with the bytes themselves instead of JSON.
//!
//! The answer carries `X-Cognate-Bridge-Download` (base64url of `{"length", "name", "type"}`) and a
//! signature over the request's nonce, the status, that header and the bytes' SHA-256
//! ([`download_payload`](crate::protocol::download_payload)). PHP knows the hash before it sends a
//! byte, so the signature arrives in the headers while the body streams. [`Download`] hashes the
//! body as it goes and fails its last frame when the bytes or their length aren't the ones PHP
//! signed: a consumer that streams it on (a download to the browser) sees an error instead of a
//! complete file.

use std::pin::Pin;
use std::task::{Context, Poll};

use base64::Engine as _;
use bytes::Bytes;
use http_body::{Body, Frame, SizeHint};
use http_body_util::BodyExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::sync::OwnedSemaphorePermit;

use crate::error::BridgeError;
use crate::protocol::{self, SigningKey};
use crate::transport::{BoxError, BridgeBody};

/// A file a PHP method returned, streamed and checked against PHP's signature.
pub struct Download {
    /// The file name PHP gave (no directory).
    pub name: String,
    /// The type PHP gave, such as
    /// `application/vnd.openxmlformats-officedocument.spreadsheetml.sheet`.
    pub content_type: String,
    /// The length in bytes, as PHP signed it.
    pub length: u64,
    body: BridgeBody,
}

impl std::fmt::Debug for Download {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Download")
            .field("name", &self.name)
            .field("content_type", &self.content_type)
            .field("length", &self.length)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Meta {
    length: u64,
    name: String,
    #[serde(rename = "type")]
    content_type: String,
}

impl Download {
    /// A download whose body is checked against the signature PHP sent for it.
    pub(crate) fn verified(
        meta_header: &str,
        signature: &str,
        nonce: &str,
        status: u16,
        key: SigningKey,
        body: BridgeBody,
        permit: Option<OwnedSemaphorePermit>,
    ) -> Result<Self, BridgeError> {
        let json = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(meta_header)
            .map_err(|_| BridgeError::invalid("the download's metadata isn't base64url"))?;
        let meta: Meta = serde_json::from_slice(&json)
            .map_err(|error| BridgeError::invalid(format!("the download's metadata: {error}")))?;

        Ok(Self {
            name: meta.name,
            content_type: meta.content_type,
            length: meta.length,
            body: VerifiedBody {
                inner: body,
                hasher: Some(Sha256::new()),
                seen: 0,
                expected_length: meta.length,
                check: Check {
                    key,
                    signature: signature.to_owned(),
                    nonce: nonce.to_owned(),
                    status,
                    meta: meta_header.to_owned(),
                },
                _permit: permit,
            }
            .boxed_unsync(),
        })
    }

    /// The bytes, read to the end and checked.
    ///
    /// # Errors
    ///
    /// Fails when the connection breaks or the bytes aren't the ones PHP signed.
    pub async fn bytes(self) -> Result<Bytes, BridgeError> {
        self.body
            .collect()
            .await
            .map(http_body_util::Collected::to_bytes)
            .map_err(|error| BridgeError::invalid(crate::transport::describe(error.as_ref())))
    }

    /// The body, to stream on. Its last frame is an error when the bytes aren't the ones PHP
    /// signed.
    #[must_use]
    pub fn into_body(self) -> BridgeBody {
        self.body
    }

    /// A response that sends the file to the browser as an attachment, streamed.
    #[cfg(feature = "laravel")]
    #[must_use]
    pub fn into_response(self) -> laravel::axum::response::Response {
        use laravel::axum::http::{HeaderValue, header};

        let disposition = content_disposition(&self.name);
        let mut response =
            laravel::axum::response::Response::new(laravel::axum::body::Body::new(self.body));
        let headers = response.headers_mut();
        if let Ok(value) = HeaderValue::try_from(self.content_type.as_str()) {
            headers.insert(header::CONTENT_TYPE, value);
        }
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(self.length));
        if let Ok(value) = HeaderValue::try_from(disposition) {
            headers.insert(header::CONTENT_DISPOSITION, value);
        }
        response
    }
}

/// `attachment; filename="..."; filename*=UTF-8''...`, ASCII fallback first.
#[cfg_attr(not(feature = "laravel"), allow(dead_code))]
fn content_disposition(name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| {
            if (c.is_ascii_graphic() && c != '"' && c != '\\') || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let encoded =
        percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC).to_string();
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

struct Check {
    key: SigningKey,
    signature: String,
    nonce: String,
    status: u16,
    meta: String,
}

/// A body hashed as it streams; its end checks the length and the signature.
struct VerifiedBody {
    inner: BridgeBody,
    hasher: Option<Sha256>,
    seen: u64,
    expected_length: u64,
    check: Check,
    _permit: Option<OwnedSemaphorePermit>,
}

impl Body for VerifiedBody {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let this = &mut *self;
        match Pin::new(&mut this.inner).poll_frame(cx) {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    this.seen += data.len() as u64;
                    if this.seen > this.expected_length {
                        this.hasher = None;
                        return Poll::Ready(Some(Err(
                            "the download is longer than PHP signed".into()
                        )));
                    }
                    if let Some(hasher) = &mut this.hasher {
                        hasher.update(data);
                    }
                }
                Poll::Ready(Some(Ok(frame)))
            }
            Poll::Ready(None) => {
                let Some(hasher) = this.hasher.take() else {
                    return Poll::Ready(None);
                };
                if this.seen != this.expected_length {
                    return Poll::Ready(Some(Err(format!(
                        "the download ended after {} of {} bytes",
                        this.seen, this.expected_length
                    )
                    .into())));
                }
                let digest = hex::encode(hasher.finalize());
                let check = &this.check;
                let payload =
                    protocol::download_payload(&check.nonce, check.status, &check.meta, &digest);
                if check.key.verify(&payload, &check.signature) {
                    Poll::Ready(None)
                } else {
                    Poll::Ready(Some(Err(
                        "the download's bytes don't match PHP's signature".into(),
                    )))
                }
            }
            other => other,
        }
    }

    fn is_end_stream(&self) -> bool {
        // The end is where the check happens: never report it early.
        false
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.expected_length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::Full;

    fn body(bytes: &'static [u8]) -> BridgeBody {
        Full::new(Bytes::from_static(bytes))
            .map_err(|never| match never {})
            .boxed_unsync()
    }

    fn signed(bytes: &'static [u8], sent: &'static [u8]) -> Download {
        let key = SigningKey::from_app_key("base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=")
            .unwrap();
        let meta = protocol::encode_envelope(&serde_json::json!({
            "length": bytes.len(), "name": "a.txt", "type": "text/plain"
        }));
        let signature = key.sign(&protocol::download_payload(
            "nonce-nonce-nonce-1",
            200,
            &meta,
            &protocol::sha256_hex(bytes),
        ));
        Download::verified(
            &meta,
            &signature,
            "nonce-nonce-nonce-1",
            200,
            key,
            body(sent),
            None,
        )
        .unwrap()
    }

    #[tokio::test]
    async fn the_signed_bytes_pass() {
        let download = signed(b"hello", b"hello");
        assert_eq!((download.name.as_str(), download.length), ("a.txt", 5));
        assert_eq!(
            download.bytes().await.unwrap(),
            Bytes::from_static(b"hello")
        );
    }

    #[tokio::test]
    async fn other_bytes_fail_at_the_end() {
        assert!(signed(b"hello", b"hellO").bytes().await.is_err());
        assert!(signed(b"hello", b"hell").bytes().await.is_err());
        assert!(signed(b"hello", b"hello!").bytes().await.is_err());
    }

    #[test]
    fn dispositions_quote_and_encode() {
        assert_eq!(
            content_disposition("rapor ö.xlsx"),
            "attachment; filename=\"rapor _.xlsx\"; filename*=UTF-8''rapor%20%C3%B6%2Exlsx"
        );
    }
}
