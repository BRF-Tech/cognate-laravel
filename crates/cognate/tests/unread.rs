//! An answer to a body nobody read, over a real connection: the client gets it whole however slowly
//! it sends, and a body that is too large or never ends holds nothing up.

use std::convert::Infallible;
use std::time::{Duration, Instant};

use bytes::Bytes;
use cognate::keep_unread;
use http_body_util::{BodyExt, Full};
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use laravel::axum::body::Body;
use laravel::http::Request;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const PART: usize = 64 * 1024;
const LONG: Duration = Duration::from_secs(20);

/// A server that answers `409` before it reads anything.
async fn server(max: usize, within: Duration) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let answer = move |request: http::Request<hyper::body::Incoming>| async move {
                    let request = Request::from_http(request.map(Body::new));
                    let (request, unread) = keep_unread(request);
                    drop(request);
                    unread.read_out(max, within).await;
                    let answer = http::Response::builder().status(409).header("x-to", "php");
                    Ok::<_, Infallible>(answer.body(Full::new(Bytes::new())).unwrap())
                };
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service_fn(answer))
                    .await;
            });
        }
    });
    address
}

async fn open(address: std::net::SocketAddr, length: &str) -> TcpStream {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let head = format!("POST / HTTP/1.1\r\nhost: app\r\nconnection: close\r\n{length}\r\n\r\n");
    stream.write_all(head.as_bytes()).await.unwrap();
    stream
}

async fn answer(stream: &mut TcpStream) -> String {
    let mut text = Vec::new();
    let read = tokio::time::timeout(LONG, stream.read_to_end(&mut text));
    read.await.expect("no answer").expect("the answer is lost");
    String::from_utf8(text).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_sends_slowly_gets_the_answer() {
    let address = server(64 * 1024 * 1024, LONG).await;
    let parts = 20;
    let mut stream = open(address, &format!("content-length: {}", parts * PART)).await;
    for _ in 0..parts {
        let sent = stream.write_all(&[b'x'; PART]).await;
        sent.expect("the connection is closed");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let answer = answer(&mut stream).await;
    assert!(answer.starts_with("HTTP/1.1 409"), "{answer}");
    assert!(answer.contains("x-to: php"), "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_over_the_limit_is_not_read() {
    let address = server(PART, LONG).await;
    let started = Instant::now();
    // It says so, or it turns out so; neither client sends the rest.
    let mut stream = open(address, &format!("content-length: {}", 2 * PART)).await;
    let declared = answer(&mut stream).await;
    let mut stream = open(address, "transfer-encoding: chunked").await;
    for _ in 0..2 {
        let size = format!("{PART:x}\r\n");
        stream.write_all(size.as_bytes()).await.unwrap();
        stream.write_all(&[b'x'; PART]).await.unwrap();
        stream.write_all(b"\r\n").await.unwrap();
    }
    let streamed = answer(&mut stream).await;
    for answer in [declared, streamed] {
        assert!(answer.starts_with("HTTP/1.1 409"), "{answer}");
        assert!(answer.contains("connection: close"), "{answer}");
    }
    assert!(started.elapsed() < LONG / 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_that_never_ends_is_not_waited_for() {
    let address = server(64 * 1024 * 1024, Duration::from_millis(200)).await;
    let started = Instant::now();
    let mut stream = open(address, &format!("content-length: {}", 2 * PART)).await;
    stream.write_all(&[b'x'; PART]).await.unwrap();
    let answer = answer(&mut stream).await;
    assert!(answer.starts_with("HTTP/1.1 409"), "{answer}");
    assert!(started.elapsed() < LONG / 2);
}

#[tokio::test]
async fn a_body_something_still_reads_keeps_every_byte() {
    let request = http::Request::new(Body::from(vec![b'x'; PART]));
    let (request, unread) = keep_unread(Request::from_http(request));
    let body = request.into_http().into_body();
    unread.read_out(usize::MAX, LONG).await;
    assert_eq!(body.collect().await.unwrap().to_bytes().len(), PART);
}
