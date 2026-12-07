//! The connection layer: HTTP/1.1 to the PHP app over TCP or a Unix socket, with a keep-alive
//! pool, so a call doesn't pay for a new connection.

use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::combinators::UnsyncBoxBody;
use hyper::Uri;
use hyper::rt::{Read, ReadBufCursor, Write};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::{Connected, Connection};
use hyper_util::rt::{TokioExecutor, TokioIo};

use crate::config::Endpoint;

/// An error from a body or a connection, boxed.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// The body type the client sends and receives: any body, boxed. Request bodies are streamed, so
/// an upload isn't held in memory.
pub type BridgeBody = UnsyncBoxBody<Bytes, BoxError>;

/// The pooled HTTP/1.1 client.
pub(crate) type HttpClient = Client<Connector, BridgeBody>;

/// Builds the client for an endpoint. Without `pool`, every request gets its own connection,
/// which the server closes after the response (what v0.1 did).
pub(crate) fn client(
    endpoint: &Endpoint,
    pool: bool,
    idle_timeout: Duration,
    max_idle: usize,
) -> HttpClient {
    let mut builder = Client::builder(TokioExecutor::new());
    builder
        .pool_idle_timeout(idle_timeout)
        .pool_max_idle_per_host(if pool { max_idle.max(1) } else { 0 })
        .set_host(false);

    builder.build(Connector {
        endpoint: endpoint.clone(),
    })
}

/// The scheme and authority every request's URI gets: the pool's key. Over a Unix socket the
/// authority is a placeholder; the connector ignores it.
pub(crate) fn authority(endpoint: &Endpoint) -> String {
    match endpoint {
        Endpoint::Unix(_) => "http://cognate.socket".to_owned(),
        Endpoint::Tcp { host, port, .. } => {
            if host.contains(':') {
                format!("http://[{host}]:{port}")
            } else {
                format!("http://{host}:{port}")
            }
        }
    }
}

/// Connects to the PHP app, whatever the request's URI says.
#[derive(Clone, Debug)]
pub(crate) struct Connector {
    endpoint: Endpoint,
}

type ConnectFuture = Pin<Box<dyn Future<Output = Result<Stream, io::Error>> + Send>>;

impl tower_service::Service<Uri> for Connector {
    type Response = Stream;
    type Error = io::Error;
    type Future = ConnectFuture;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _: Uri) -> Self::Future {
        let endpoint = self.endpoint.clone();
        Box::pin(async move {
            match endpoint {
                Endpoint::Tcp { host, port, .. } => {
                    let stream = tokio::net::TcpStream::connect((host.as_str(), port))
                        .await
                        .map_err(|error| {
                            io::Error::new(
                                error.kind(),
                                format!("connect to {host}:{port}: {error}"),
                            )
                        })?;
                    let _ = stream.set_nodelay(true);
                    Ok(Stream::Tcp(TokioIo::new(stream)))
                }
                Endpoint::Unix(path) => connect_unix(path).await,
            }
        })
    }
}

#[cfg(unix)]
async fn connect_unix(path: PathBuf) -> io::Result<Stream> {
    let stream = tokio::net::UnixStream::connect(&path)
        .await
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("connect to {}: {error}", path.display()),
            )
        })?;
    Ok(Stream::Unix(TokioIo::new(stream)))
}

#[cfg(not(unix))]
async fn connect_unix(_: PathBuf) -> io::Result<Stream> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Unix sockets need a Unix system; use http://",
    ))
}

/// A connection to the PHP app.
pub(crate) enum Stream {
    Tcp(TokioIo<tokio::net::TcpStream>),
    #[cfg(unix)]
    Unix(TokioIo<tokio::net::UnixStream>),
}

impl Connection for Stream {
    fn connected(&self) -> Connected {
        Connected::new()
    }
}

impl Read for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(stream) => Pin::new(stream).poll_read(cx, buf),
            #[cfg(unix)]
            Self::Unix(stream) => Pin::new(stream).poll_read(cx, buf),
        }
    }
}

impl Write for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Tcp(stream) => Pin::new(stream).poll_write(cx, buf),
            #[cfg(unix)]
            Self::Unix(stream) => Pin::new(stream).poll_write(cx, buf),
        }
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Tcp(stream) => Pin::new(stream).poll_write_vectored(cx, bufs),
            #[cfg(unix)]
            Self::Unix(stream) => Pin::new(stream).poll_write_vectored(cx, bufs),
        }
    }

    fn is_write_vectored(&self) -> bool {
        match self {
            Self::Tcp(stream) => stream.is_write_vectored(),
            #[cfg(unix)]
            Self::Unix(stream) => stream.is_write_vectored(),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(stream) => Pin::new(stream).poll_flush(cx),
            #[cfg(unix)]
            Self::Unix(stream) => Pin::new(stream).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(stream) => Pin::new(stream).poll_shutdown(cx),
            #[cfg(unix)]
            Self::Unix(stream) => Pin::new(stream).poll_shutdown(cx),
        }
    }
}

/// The text of a client error, with its causes: hyper-util's own message is only "client error".
pub(crate) fn describe(error: &dyn std::error::Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if !message.contains(&text) {
            message.push_str(": ");
            message.push_str(&text);
        }
        source = cause.source();
    }
    message
}
