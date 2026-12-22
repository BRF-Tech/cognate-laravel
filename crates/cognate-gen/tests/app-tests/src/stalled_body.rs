//! A partial request sent to the generated app's HTTP server. Only a response
//! from the server while the body is still incomplete can establish a 408.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

async fn connect(address: SocketAddr) -> TcpStream {
    for _ in 0..100 {
        match TcpStream::connect(address).await {
            Ok(stream) => return stream,
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(e) => panic!("connecting to the app: {e}"),
        }
    }
    panic!("the app did not start");
}

/// Withhold the rest of the JSON until `resume`, or indefinitely for the timeout case.
async fn post(address: SocketAddr, resume: Option<Duration>) -> (Duration, String) {
    let body = r#"{"name":"jib and mainsail"}"#;
    let (first, rest) = body.split_at(9);
    let mut stream = connect(address).await;
    let head = format!(
        "POST /route-methods/skiffs HTTP/1.1\r\nHost: localhost\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{first}",
        body.len()
    );
    let started = Instant::now();
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut first_byte = [0; 1];
    if let Some(pause) = resume {
        // An early response, EOF or a socket error all fail this control.
        assert!(
            timeout(pause, stream.peek(&mut first_byte)).await.is_err(),
            "the connection ended or the app replied before the body was complete"
        );
        stream.write_all(rest.as_bytes()).await.unwrap();
    }
    assert_eq!(stream.peek(&mut first_byte).await.unwrap(), 1, "early EOF");
    let elapsed = started.elapsed();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    (elapsed, answer)
}

async fn check(seconds: u64, resume: Option<Duration>) {
    let address = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let app = crate::routes_app(&[("SERVER_BODY_TIMEOUT", &seconds.to_string())]);
    let limit = Duration::from_secs(seconds);
    assert_eq!(*app.config().server.body_timeout, limit);
    let server = tokio::spawn(async move { app.serve(address).await });
    let result = timeout(Duration::from_secs(12), post(address, resume)).await;
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());

    let (elapsed, answer) = result.expect("no complete HTTP response within the client budget");
    let (head, body) = answer.split_once("\r\n\r\n").expect("HTTP headers");
    let status = head.lines().next().unwrap();
    if resume.is_some() {
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert_eq!(body, "name=jib and mainsail");
    } else {
        assert!(
            elapsed >= limit,
            "response after {elapsed:?}, limit {limit:?}"
        );
        assert_eq!(status, "HTTP/1.1 408 Request Timeout");
        let json: serde_json::Value = serde_json::from_str(body).expect("JSON timeout response");
        assert_eq!(json["message"], "The request body took too long to arrive.");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_that_stalls_is_waited_for() {
    check(1, Some(Duration::from_millis(10))).await;
    check(1, None).await;
    let long = Some(Duration::from_millis(1500));
    check(3, long).await;
    check(0, long).await;
}
