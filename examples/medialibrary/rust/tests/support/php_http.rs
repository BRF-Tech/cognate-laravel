//! A small HTTP/1.1 client for the PHP app's own pages (log in, log out), over TCP or a Unix
//! socket, like a browser would reach them.

use std::collections::BTreeMap;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper_util::rt::TokioIo;

pub struct PhpResponse {
    pub status: u16,
    pub body: String,
    /// `name=value` of each `Set-Cookie`, as the browser would send it back.
    pub cookies: BTreeMap<String, String>,
}

/// Where the PHP app listens: `http://127.0.0.1:8000` or `unix:///path.sock`.
pub async fn send(
    url: &str,
    method: &str,
    path: &str,
    body: Option<String>,
    cookies: &BTreeMap<String, String>,
) -> PhpResponse {
    let cookie_header = cookies
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("; ");
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "localhost")
        .header("accept", "application/json");
    if !cookie_header.is_empty() {
        request = request.header("cookie", cookie_header);
    }
    if body.is_some() {
        request = request.header("content-type", "application/x-www-form-urlencoded");
    }
    let request = request
        .body(Full::new(Bytes::from(body.unwrap_or_default())))
        .unwrap();

    let response = if let Some(path) = url.strip_prefix("unix://") {
        let stream = tokio::net::UnixStream::connect(path)
            .await
            .expect("connect to the PHP socket");
        exchange(TokioIo::new(stream), request).await
    } else {
        let address = url.trim_start_matches("http://").trim_end_matches('/');
        let stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("connect to the PHP server");
        exchange(TokioIo::new(stream), request).await
    };

    let (parts, body) = response.into_parts();
    let mut cookies = BTreeMap::new();
    for value in parts.headers.get_all("set-cookie") {
        let pair = value
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap_or_default();
        if let Some((name, value)) = pair.split_once('=') {
            cookies.insert(name.trim().to_owned(), value.trim().to_owned());
        }
    }
    let body = body.collect().await.unwrap().to_bytes();

    PhpResponse {
        status: parts.status.as_u16(),
        body: String::from_utf8_lossy(&body).into_owned(),
        cookies,
    }
}

async fn exchange<T>(io: T, request: Request<Full<Bytes>>) -> hyper::Response<hyper::body::Incoming>
where
    T: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (mut sender, connection) = hyper::client::conn::http1::handshake(io).await.unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    sender.send_request(request).await.unwrap()
}

/// Logs in through the PHP app's login form and returns the browser's cookies afterwards.
pub async fn login(url: &str, email: &str, password: &str) -> BTreeMap<String, String> {
    login_with(url, email, password, false).await
}

/// [`login`], with "remember me" ticked or not.
pub async fn login_with(
    url: &str,
    email: &str,
    password: &str,
    remember: bool,
) -> BTreeMap<String, String> {
    let form = send(url, "GET", "/login", None, &BTreeMap::new()).await;
    assert_eq!(form.status, 200, "GET /login: {}", form.body);
    let token = form
        .body
        .split("name=\"_token\" value=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("the form has a CSRF token")
        .to_owned();

    let body = format!(
        "_token={}&email={}&password={}&remember={}",
        encode(&token),
        encode(email),
        encode(password),
        u8::from(remember)
    );
    let mut cookies = form.cookies;
    let logged_in = send(url, "POST", "/login", Some(body), &cookies).await;
    assert_eq!(logged_in.status, 200, "POST /login: {}", logged_in.body);
    cookies.extend(logged_in.cookies);

    cookies
}

fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}
