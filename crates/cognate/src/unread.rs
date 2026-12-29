//! What a generated app does with a body it answers without reading.
//!
//! A server closes the connection of a request whose body it didn't read. A proxy that still sends
//! that body may then lose the answer, and `cognate-connector` with it the request it was to send to
//! PHP. So the app's outermost step keeps the body ([`keep_unread`]), and reads what nobody took
//! before the answer goes out ([`Unread::read_out`]).

use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http_body::{Body as _, Frame, SizeHint};
use http_body_util::BodyExt;
use laravel::axum::Error;
use laravel::axum::body::Body;
use laravel::http::Request;

/// Where a body goes that is let go of before its end.
type Left = Arc<Mutex<Option<Body>>>;

/// The place, whatever became of a thread that had it.
fn place(left: &Left) -> MutexGuard<'_, Option<Body>> {
    left.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A request's body, which comes back here when it is dropped unread.
struct Kept {
    /// `None` after its end.
    body: Option<Body>,
    left: Left,
}

impl http_body::Body for Kept {
    type Data = Bytes;
    type Error = Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Error>>> {
        let Some(body) = &mut self.body else {
            return Poll::Ready(None);
        };
        let polled = Pin::new(body).poll_frame(cx);
        if matches!(polled, Poll::Ready(None | Some(Err(_)))) {
            self.body = None;
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.body.as_ref().is_none_or(Body::is_end_stream)
    }

    fn size_hint(&self) -> SizeHint {
        self.body
            .as_ref()
            .map_or_else(|| SizeHint::with_exact(0), Body::size_hint)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        if let Some(body) = self.body.take() {
            *place(&self.left) = Some(body);
        }
    }
}

/// What is left of a request's body once the app has its answer.
pub struct Unread(Left);

/// The request, whose body comes back to the [`Unread`] when the app lets go of it early.
#[must_use]
pub fn keep_unread(request: Request) -> (Request, Unread) {
    let left = Left::default();
    let (parts, mut body) = request.into_http().into_parts();
    if !body.is_end_stream() {
        body = Body::new(Kept {
            body: Some(body),
            left: Arc::clone(&left),
        });
    }
    let request = Request::from_http(http::Request::from_parts(parts, body));
    (request, Unread(left))
}

impl Unread {
    /// Reads what is left: at most `max` bytes, and no longer than `within`. A body larger than
    /// that, or slower, stays unread, and the server closes its connection after the answer. One
    /// that something still reads isn't touched.
    pub async fn read_out(self, max: usize, within: Duration) {
        let left = place(&self.0).take();
        let Some(mut body) = left else {
            return;
        };
        if body.size_hint().lower() > max as u64 {
            return;
        }
        let read = async {
            let mut room = max;
            while let Some(Ok(frame)) = body.frame().await {
                match room.checked_sub(frame.data_ref().map_or(0, Bytes::len)) {
                    Some(rest) => room = rest,
                    None => break,
                }
            }
        };
        let _ = tokio::time::timeout(within, read).await;
    }
}
