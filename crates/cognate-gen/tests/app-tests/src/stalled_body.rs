//! A request body that stops half-way and goes on later: the app waits for the rest and answers as
//! it does when the body comes whole. laravel-rust 0.1.5 has no limit on the wait; 0.4 has one
//! (`SERVER_BODY_TIMEOUT`, 60 seconds, a 408), which the test sets below its pause, so that the new
//! answer shows here. PHP has no part in it: the web server in front holds the request until the body
//! is whole.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const PAUSE: Duration = Duration::from_secs(3);

/// `POST /route-methods/skiffs` (it validates and shows `name`) with the body cut in two and a pause
/// between: what came back during the pause, and the whole answer.
async fn post(port: u16, pause: Duration) -> (String, String) {
    let body = r#"{"name":"jib and mainsail"}"#;
    let (first, rest) = body.split_at(9);
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let head = format!(
        "POST /route-methods/skiffs HTTP/1.1\r\nHost: localhost\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{first}",
        body.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut early = vec![0; 4096];
    let early = match tokio::time::timeout(pause, stream.read(&mut early)).await {
        Ok(n) => String::from_utf8_lossy(&early[..n.unwrap()]).into_owned(),
        Err(_) => String::new(),
    };
    let mut answer = String::new();
    if early.is_empty() {
        stream.write_all(rest.as_bytes()).await.unwrap();
        stream.read_to_string(&mut answer).await.unwrap();
    }
    (early, answer)
}

/// The status line and the body: the headers have a date.
fn parts(answer: &str) -> (&str, &str) {
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.lines().next().unwrap(), body)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_that_stalls_is_waited_for() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let app = crate::routes_app(&[("SERVER_BODY_TIMEOUT", "1")]);
    let server = tokio::spawn(async move { app.serve(("127.0.0.1", port)).await });
    for _ in 0..100 {
        if TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let (early, whole) = post(port, Duration::from_millis(10)).await;
    assert_eq!(early, "", "an answer before the body was whole");
    let (early, stalled) = post(port, PAUSE).await;
    assert_eq!(early, "", "an answer while the body stalled");
    assert_eq!(parts(&whole), ("HTTP/1.1 200 OK", "name=jib and mainsail"));
    assert_eq!(parts(&stalled), parts(&whole));
    server.abort();
}
