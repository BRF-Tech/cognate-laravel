//! Latency of bridge calls and forwarded requests against a running PHP app (the example's, or
//! yours): p50, p90, p99 and mean, sequential, with the connection pool on or off.
//!
//! ```sh
//! APP_KEY=base64:... cargo run --release -p cognate --example bridge_bench -- \
//!     --url unix:///run/php/app.sock --calls 2000 --pool on \
//!     --call diagnostics.ping --forward /panel/whoami --direct /panel/whoami
//! ```
//!
//! - `--call service.method` calls a method that takes `{"message": "bench"}` (the example's
//!   `diagnostics.ping`).
//! - `--forward /path` forwards a GET through `http_forward` (the path must be under
//!   `COGNATE_BRIDGE_FORWARD` here and `cognate-bridge.forward.prefixes` in PHP).
//! - `--direct /path` sends the same GET straight to PHP's route, without the bridge, to see what
//!   forwarding adds.
//! - `--resolve name,by,value` resolves a PHP context (such as `tenant,domain,acme.localhost`),
//!   prints its ID and the names of its data, and runs `--forward` in it.
//! - `--batch N` (with `--call`) measures N calls made one after the other, N calls in flight at
//!   once, N calls in one batch (`POST batch`), and one call that does the N calls' work in PHP
//!   (`diagnostics.pingMany`: what no batch can beat), `--calls / N` times each.
//!
//! The key only signs requests; it isn't printed.

use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use std::sync::Arc;

use cognate::{BridgeConfig, ForwardClient, HttpBridge, PhpBridge};
use serde_json::json;

struct Options {
    url: String,
    calls: usize,
    pool: bool,
    call: Option<String>,
    forward: Option<String>,
    direct: Option<String>,
    resolve: Option<String>,
    batch: Option<usize>,
}

fn options() -> Options {
    let mut options = Options {
        url: String::new(),
        calls: 1000,
        pool: true,
        call: None,
        forward: None,
        direct: None,
        resolve: None,
        batch: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().expect("a flag needs a value");
        match arg.as_str() {
            "--url" => options.url = value(),
            "--calls" => options.calls = value().parse().expect("--calls is a number"),
            "--pool" => options.pool = value() == "on",
            "--call" => options.call = Some(value()),
            "--forward" => options.forward = Some(value()),
            "--direct" => options.direct = Some(value()),
            "--resolve" => options.resolve = Some(value()),
            "--batch" => options.batch = Some(value().parse().expect("--batch is a number")),
            other => panic!("unknown argument {other}"),
        }
    }
    assert!(!options.url.is_empty(), "--url is required");
    options
}

fn report(name: &str, mut samples: Vec<Duration>) {
    samples.sort();
    let at = |quantile: f64| {
        let index = ((samples.len() as f64 - 1.0) * quantile).round() as usize;
        samples[index].as_secs_f64() * 1000.0
    };
    let mean = samples.iter().map(Duration::as_secs_f64).sum::<f64>() / samples.len() as f64;
    println!(
        "{name}: n={} p50={:.3}ms p90={:.3}ms p99={:.3}ms mean={:.3}ms",
        samples.len(),
        at(0.5),
        at(0.9),
        at(0.99),
        mean * 1000.0
    );
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let options = options();
    let app_key = std::env::var("APP_KEY").expect("APP_KEY signs the requests");
    let mut config = BridgeConfig::new(&options.url);
    config.pool = options.pool;
    config.timeout = Duration::from_secs(25);
    if let Some(path) = &options.forward {
        config = config.forwarding([path.as_str()]);
    }
    let bridge = Arc::new(HttpBridge::new(config, &app_key).expect("a valid URL and key"));
    let pool = if options.pool { "pool" } else { "no pool" };
    let mut contexts = cognate::ForwardContexts::default();
    if let Some(resolve) = &options.resolve {
        let parts: Vec<&str> = resolve.splitn(3, ',').collect();
        let [name, by, value] = parts[..] else {
            panic!("--resolve name,by,value");
        };
        let started = Instant::now();
        match bridge
            .resolve_context(name, by, value)
            .await
            .expect("resolving succeeds")
        {
            Some(context) => {
                let keys: Vec<&String> = context.data.keys().collect();
                println!(
                    "resolve {name} by {by}: id={} data keys={keys:?} schema={:?} in {:.3}ms",
                    context.id,
                    context.schema(),
                    started.elapsed().as_secs_f64() * 1000.0
                );
                contexts.0.insert(context.name, context.id);
            }
            None => println!("resolve {name} by {by}: no match"),
        }
    }
    let warm_up = options.calls.min(50);

    if let (Some(call), Some(batch)) = (&options.call, options.batch) {
        let (service, method) = call.split_once('.').expect("--call service.method");
        let rounds = (options.calls / batch).max(10);
        let (mut sequential, mut concurrent, mut batched, mut one) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for round in 0..rounds + 5 {
            let started = Instant::now();
            for _ in 0..batch {
                bridge
                    .call(service, method, json!({ "message": "bench" }))
                    .await
                    .expect("the call succeeds");
            }
            let sequential_time = started.elapsed();

            let started = Instant::now();
            let mut set = tokio::task::JoinSet::new();
            for _ in 0..batch {
                let bridge = Arc::clone(&bridge);
                let (service, method) = (service.to_owned(), method.to_owned());
                set.spawn(async move {
                    bridge
                        .call(&service, &method, json!({ "message": "bench" }))
                        .await
                        .expect("the call succeeds");
                });
            }
            while let Some(done) = set.join_next().await {
                done.expect("the task ends");
            }
            let concurrent_time = started.elapsed();

            let started = Instant::now();
            let outcomes = bridge
                .call_batch(
                    (0..batch)
                        .map(|_| {
                            cognate::BatchCall::new(service, method, json!({ "message": "bench" }))
                        })
                        .collect(),
                    cognate::CallOptions::new(),
                )
                .await
                .expect("the batch succeeds");
            assert!(outcomes.iter().all(Result::is_ok));
            let batch_time = started.elapsed();

            let started = Instant::now();
            let result = bridge
                .call(
                    service,
                    "pingMany",
                    json!({ "messages": vec!["bench"; batch] }),
                )
                .await
                .expect("the batched call succeeds");
            assert_eq!(result.as_array().map(Vec::len), Some(batch));
            let one_time = started.elapsed();

            if round >= 5 {
                sequential.push(sequential_time);
                concurrent.push(concurrent_time);
                batched.push(batch_time);
                one.push(one_time);
            }
        }
        report(
            &format!("{batch} calls one after the other ({pool})"),
            sequential,
        );
        report(&format!("{batch} calls at once ({pool})"), concurrent);
        report(&format!("{batch} calls in one batch ({pool})"), batched);
        report(&format!("1 call doing {batch} calls' work ({pool})"), one);
        return;
    }

    if let Some(call) = &options.call {
        let (service, method) = call.split_once('.').expect("--call service.method");
        let mut samples = Vec::with_capacity(options.calls);
        for index in 0..options.calls + warm_up {
            let started = Instant::now();
            bridge
                .call(service, method, json!({ "message": "bench" }))
                .await
                .expect("the call succeeds");
            if index >= warm_up {
                samples.push(started.elapsed());
            }
        }
        report(&format!("call {call} ({pool})"), samples);
    }

    if let Some(path) = &options.forward {
        let mut samples = Vec::with_capacity(options.calls);
        for index in 0..options.calls + warm_up {
            let mut request = http::Request::get(path.as_str())
                .body(cognate::forward::body(Full::new(Bytes::new())))
                .unwrap();
            request.extensions_mut().insert(contexts.clone());
            request.extensions_mut().insert(ForwardClient {
                ip: "127.0.0.1".parse().unwrap(),
                secure: false,
                host: "localhost".to_owned(),
            });
            let started = Instant::now();
            let response = bridge.forward(request).await.expect("the forward succeeds");
            let status = response.status();
            response
                .into_body()
                .collect()
                .await
                .expect("the body arrives");
            assert!(status.is_success(), "forward answered {status}");
            if index >= warm_up {
                samples.push(started.elapsed());
            }
        }
        report(&format!("forward GET {path} ({pool})"), samples);
    }

    if let Some(path) = &options.direct {
        let samples = direct(&options, path, warm_up).await;
        report(&format!("direct GET {path} ({pool})"), samples);
    }
}

/// The same GET, straight to PHP's route over the same transport, through a plain hyper client.
async fn direct(options: &Options, path: &str, warm_up: usize) -> Vec<Duration> {
    use hyper_util::client::legacy::Client;
    use hyper_util::rt::TokioExecutor;

    let mut samples = Vec::with_capacity(options.calls);
    if let Some(socket) = options.url.strip_prefix("unix://") {
        #[cfg(unix)]
        {
            let connect = || async {
                let stream = tokio::net::UnixStream::connect(socket).await.unwrap();
                let (sender, connection) = hyper::client::conn::http1::handshake::<_, Full<Bytes>>(
                    hyper_util::rt::TokioIo::new(stream),
                )
                .await
                .unwrap();
                tokio::spawn(connection);
                sender
            };
            let mut kept = if options.pool {
                Some(connect().await)
            } else {
                None
            };
            for index in 0..options.calls + warm_up {
                let started = Instant::now();
                let mut fresh = None;
                let sender = match kept.as_mut() {
                    Some(sender) => sender,
                    None => fresh.insert(connect().await),
                };
                let response = sender
                    .send_request(
                        http::Request::get(path)
                            .header("host", "localhost")
                            .body(Full::new(Bytes::new()))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                response.into_body().collect().await.unwrap();
                if index >= warm_up {
                    samples.push(started.elapsed());
                }
            }
        }
        #[cfg(not(unix))]
        let _ = socket;
        return samples;
    }

    let mut builder = Client::builder(TokioExecutor::new());
    if !options.pool {
        builder.pool_max_idle_per_host(0);
    }
    let client = builder.build_http::<Full<Bytes>>();
    let uri = format!("{}{path}", options.url.trim_end_matches('/'));
    for index in 0..options.calls + warm_up {
        let started = Instant::now();
        let response = client
            .request(
                http::Request::get(uri.as_str())
                    .body(Full::new(Bytes::new()))
                    .unwrap(),
            )
            .await
            .unwrap();
        response.into_body().collect().await.unwrap();
        if index >= warm_up {
            samples.push(started.elapsed());
        }
    }
    samples
}
