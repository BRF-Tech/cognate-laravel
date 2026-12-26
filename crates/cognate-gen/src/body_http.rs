//! Laravel's `Http` client (generators v0.9): `Http::withHeaders([..])->withBody($body,
//! 'application/json')->post($url)` and its response's `successful()`, `status()`, `body()`,
//! `json()`, translated to `src/http_client.rs`, which sends with laravel-rust 0.1.5's client
//! (`laravel::http::client`) and, inside a differential replay, answers from the responses the
//! recording faked for that request (`X-Cognate-Replay-Http-Fakes`, docs/diff.md) and refuses any other
//! request as `Http::preventStrayRequests()` does.
//!
//! Laravel's semantics kept: a request returns its response whatever the status (no `throw()`),
//! `successful()` is a 2xx status, a connection that fails throws `ConnectionException`;
//! `withBody($content, $type)` sends the content as it is with that `Content-Type`, which
//! replaces one `withHeaders()` gave; `post($url, $data)` (and `put`, `patch`, `delete`) sends
//! `$data` as JSON (`json_encode` of the array).
//!
//! Since v0.10 (Laravel 13.45 `PendingRequest`, Guzzle 8 `Client::applyOptions`):
//! `asForm()` sends `$data` as `http_build_query($data, '', '&')` writes it with
//! `Content-Type: application/x-www-form-urlencoded`; `get($url, $query)` (and `head`) replaces
//! the URL's query with `http_build_query($query, '', '&', PHP_QUERY_RFC3986)` (a string as it
//! is); `timeout($seconds)` limits each attempt; `retry($times, $sleepMilliseconds, $when,
//! $throw)` runs `send()`'s loop over the `retry()` helper: a list of waits, a fixed wait, a
//! `when` callback on the exception (a `RequestException` for a failed response, the
//! `ConnectionException` otherwise) and whether the last failed response throws.

use super::{E, S, T, Ty};
use crate::php::{self, Expr, Stmt};
use crate::report::GapClass;

/// Laravel's HTTP client response (`Illuminate\Http\Client\Response`).
pub const RESPONSE: &str = "Illuminate\\Http\\Client\\Response";

/// What `Http::pool()` returns: the responses (or the exceptions) by the pool's keys.
pub const POOL: &str = "Illuminate\\Http\\Client\\Pool";

/// A request's key in `Http::pool()`: its place among the pool's unnamed requests, or the name
/// `$pool->as('name')` gave it.
#[derive(Debug, Clone, PartialEq)]
pub enum PoolKey {
    Index(i64),
    Name(String),
}

/// A request's option.
#[derive(Debug, Clone, PartialEq)]
pub enum HttpOpt {
    /// `withHeaders([..])`: (name, value, the value is optional); `filtered`: inside
    /// `array_filter()`, which drops the headers whose value PHP calls false.
    Headers {
        headers: Vec<(String, E, bool)>,
        filtered: bool,
    },
    /// `withBody($content, $type)`.
    Body { content: E, content_type: E },
    /// `withToken($token)`: `Authorization: Bearer ..`.
    Token(E),
    /// `acceptJson()`: `Accept: application/json`.
    AcceptJson,
    /// `asJson()`: `Content-Type: application/json` for the data a verb sends.
    AsJson,
    /// `asForm()`: the data a verb sends as a form (`http_build_query`).
    AsForm,
    /// `timeout($seconds)`: the value and whether it is a float.
    Timeout(E, bool),
    /// `retry(..)`.
    Retry(Box<RetryOpt>),
}

/// `retry($times, $sleepMilliseconds, $when, $throw)`.
#[derive(Debug, Clone, PartialEq)]
pub struct RetryOpt {
    /// `$times` as a number of attempts, or the list of waits (`retry([100, 200])`: three
    /// attempts).
    pub times: E,
    pub waits: Option<Vec<E>>,
    /// The wait between attempts, in milliseconds.
    pub sleep: E,
    /// `$when`: the callback's exception variable and its boolean body.
    pub when: Option<(String, E)>,
    /// `$throw`: the last failed response throws its `RequestException`.
    pub throw: bool,
}

/// An expression of Laravel's HTTP client.
#[derive(Debug, Clone, PartialEq)]
pub enum HttpE {
    /// A request sent: the verb, the URL, the options in order, the data a verb sends
    /// (`post($url, $data)`) and the query `get($url, $query)` gives (an array, or text when
    /// `query_text`).
    Send {
        method: &'static str,
        url: E,
        options: Vec<HttpOpt>,
        data: Option<E>,
        query: Option<Box<(E, bool)>>,
    },
    /// A header value that is a PHP value, inside `array_filter()`: text, a number, `true`, or
    /// none (`crate::http_client::json_header`).
    JsonHeader(Box<E>),
    /// A response's method: `successful`, `ok`, `failed`, `client_error`, `server_error`,
    /// `status`, `body`, `json`, `header`.
    Response {
        response: String,
        method: &'static str,
        arg: Option<E>,
    },
    /// `Http::pool(fn (Pool $pool) => [..])`: the requests, sent together, with their keys.
    Pool(Vec<(PoolKey, HttpE)>),
    /// `$responses[key]->method()` on what `Http::pool()` returned.
    Pooled {
        pool: String,
        key: PoolKey,
        method: &'static str,
        arg: Option<E>,
    },
}

fn is_http_facade(class: &str) -> bool {
    matches!(
        class.trim_start_matches('\\'),
        "Illuminate\\Support\\Facades\\Http" | "Http"
    )
}

fn verb(method: &str) -> Option<&'static str> {
    Some(match method {
        "get" => "GET",
        "post" => "POST",
        "put" => "PUT",
        "patch" => "PATCH",
        "delete" => "DELETE",
        "head" => "HEAD",
        _ => return None,
    })
}

/// The steps of `Http::a(..)->b(..)->post(..)`, from the facade on, or `None` when the chain
/// doesn't start at the `Http` facade.
fn chain(e: &Expr) -> Option<Vec<(&str, &[php::Arg])>> {
    match e {
        Expr::StaticCall {
            class,
            method,
            args,
        } if is_http_facade(class) => Some(vec![(method.as_str(), args.as_slice())]),
        Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } => {
            let mut steps = chain(object)?;
            steps.push((method.as_str(), args.as_slice()));
            Some(steps)
        }
        _ => None,
    }
}

/// The steps of `$pool->a(..)->b(..)->get(..)` from the pool variable on.
fn pool_chain<'e>(e: &'e Expr, pool: &str) -> Option<Vec<(&'e str, &'e [php::Arg])>> {
    match e {
        Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } => {
            let mut steps = match &**object {
                Expr::Var(v) if v == pool => Vec::new(),
                other => pool_chain(other, pool)?,
            };
            steps.push((method.as_str(), args.as_slice()));
            Some(steps)
        }
        _ => None,
    }
}

fn response_method(method: &str) -> Option<(&'static str, Ty, usize)> {
    Some(match method {
        "successful" => ("successful", Ty::Bool, 0),
        "ok" => ("ok", Ty::Bool, 0),
        "failed" => ("failed", Ty::Bool, 0),
        "clientError" => ("client_error", Ty::Bool, 0),
        "serverError" => ("server_error", Ty::Bool, 0),
        "status" => ("status", Ty::Int, 0),
        "body" => ("body", Ty::Str, 0),
        "json" => ("json", Ty::Json, 0),
        "header" => ("header", Ty::Str, 1),
        _ => return None,
    })
}

impl T<'_, '_> {
    /// Laravel's `Http` client in an expression, or `None` to leave it to the other rules.
    pub(super) fn http_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        // `Http::pool(..)`.
        if let Expr::StaticCall {
            class,
            method,
            args,
        } = e
            && is_http_facade(class)
            && method == "pool"
        {
            return Some(self.http_pool(line, args));
        }
        // `$responses[key]->method()` on a pool's results.
        if let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
            && let Expr::Index(target, Some(key)) = &**object
            && let Expr::Var(v) = &**target
            && matches!(self.vars.get(v), Some(Ty::Obj(c, _)) if c == POOL)
        {
            let key = match &**key {
                Expr::Int(n) => PoolKey::Index(*n),
                Expr::Str(s) => match s.parse::<i64>() {
                    Ok(n) if n.to_string() == *s => PoolKey::Index(n),
                    _ => PoolKey::Name(s.clone()),
                },
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "Http::pool() result read with a computed key",
                        String::new(),
                    );
                    return Some(None);
                }
            };
            let Some((m, ty, arity)) = response_method(method) else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "method of an HTTP client response",
                    format!("`->{method}()`"),
                );
                return Some(None);
            };
            if args.len() != arity {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "HTTP client response method with optional arguments",
                    format!("`->{method}()`"),
                );
                return Some(None);
            }
            let arg = match args.first() {
                Some(a) => match self.http_text(line, &a.value, "header name") {
                    Some(x) => Some(x),
                    None => return Some(None),
                },
                None => None,
            };
            return Some(Some((
                E::Http(Box::new(HttpE::Pooled {
                    pool: v.clone(),
                    key,
                    method: m,
                    arg,
                })),
                ty,
            )));
        }
        // A response's method.
        if let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
            && let Expr::Var(v) = &**object
            && matches!(self.vars.get(v), Some(Ty::Obj(c, _)) if c == RESPONSE)
        {
            let Some((m, ty, arity)) = response_method(method) else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "method of an HTTP client response",
                    format!("`->{method}()`"),
                );
                return Some(None);
            };
            if args.len() != arity {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "HTTP client response method with optional arguments",
                    format!("`->{method}()`"),
                );
                return Some(None);
            }
            let arg = match args.first() {
                Some(a) => match self.http_text(line, &a.value, "header name") {
                    Some(x) => Some(x),
                    None => return Some(None),
                },
                None => None,
            };
            return Some(Some((
                E::Http(Box::new(HttpE::Response {
                    response: v.clone(),
                    method: m,
                    arg,
                })),
                ty,
            )));
        }
        let steps = chain(e)?;
        let (last, last_args) = steps.last().copied()?;
        let Some(method) = verb(last) else {
            self.gap(
                line,
                GapClass::NotYet,
                "Http client call that doesn't end in a request",
                format!("`->{last}()`: only a chain that sends (`get`, `post`, `put`, `patch`, `delete`, `head`) is translated"),
            );
            return Some(None);
        };
        Some(self.http_send(line, method, &steps[..steps.len() - 1], last_args))
    }

    fn http_text(&mut self, line: u32, e: &Expr, what: &str) -> Option<E> {
        let (v, ty) = self.expr(line, e)?;
        match ty {
            Ty::Str => Some(v),
            Ty::Int => Some(E::ToText(Box::new(v))),
            // A PHP value that holds a string (`json_encode()`'s `string|false`): anything else
            // is a `TypeError`.
            Ty::Json => Some(E::App(Box::new(super::AppE::Php {
                op: "strict_text",
                args: vec![v],
            }))),
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("HTTP client {what} that isn't text"),
                    format!("a `{ty:?}` value"),
                );
                None
            }
        }
    }

    fn http_send(
        &mut self,
        line: u32,
        method: &'static str,
        steps: &[(&str, &[php::Arg])],
        args: &[php::Arg],
    ) -> Option<(E, Ty)> {
        let mut options = Vec::new();
        for (name, a) in steps {
            let opt = match (*name, a.len()) {
                ("withHeaders", 1) => self.http_headers(line, &a[0].value)?,
                ("withBody", 2) => HttpOpt::Body {
                    content: self.http_text(line, &a[0].value, "body")?,
                    content_type: self.http_text(line, &a[1].value, "content type")?,
                },
                ("withBody", 1) => HttpOpt::Body {
                    content: self.http_text(line, &a[0].value, "body")?,
                    content_type: E::Str("application/json".to_owned()),
                },
                ("withToken", 1) => HttpOpt::Token(self.http_text(line, &a[0].value, "token")?),
                ("acceptJson", 0) => HttpOpt::AcceptJson,
                ("asJson", 0) => HttpOpt::AsJson,
                ("asForm", 0) => HttpOpt::AsForm,
                ("timeout", 1) => {
                    let (v, ty) = self.expr(line, &a[0].value)?;
                    match ty {
                        Ty::Int => HttpOpt::Timeout(v, false),
                        Ty::Float => HttpOpt::Timeout(v, true),
                        other => {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "Http::timeout() of a value that isn't a number",
                                format!("a `{other:?}` value"),
                            );
                            return None;
                        }
                    }
                }
                ("retry", 1..=4) => HttpOpt::Retry(Box::new(self.http_retry(line, a)?)),
                (other, n) => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("Http::{other}()"),
                        format!("{n} argument(s): this request option isn't translated yet"),
                    );
                    return None;
                }
            };
            options.push(opt);
        }
        for (name, a) in steps {
            if *name != "retry" && a.iter().any(|x| x.name.is_some() || x.spread) {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "Http request option with named or spread arguments",
                    format!("`->{name}()`"),
                );
                return None;
            }
        }
        if args.iter().any(|a| a.name.is_some() || a.spread) || args.is_empty() || args.len() > 2 {
            self.gap(
                line,
                GapClass::NotYet,
                "Http request with named, spread or missing arguments",
                String::new(),
            );
            return None;
        }
        let url = self.http_text(line, &args[0].value, "URL")?;
        // `get($url, $query)` / `head($url, $query)`: Guzzle's `query` option replaces the URL's
        // query (an array with `PHP_QUERY_RFC3986`, text as it is); `null` keeps the URL.
        let mut query = None;
        if matches!(method, "GET" | "HEAD")
            && let Some(a) = args.get(1)
        {
            let (v, ty) = self.expr(line, &a.value)?;
            match ty {
                Ty::Null => {}
                Ty::Json => query = Some(Box::new((v, false))),
                Ty::Str => query = Some(Box::new((v, true))),
                other => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "Http::get() with a query that isn't an array or text",
                        format!("a `{other:?}` value"),
                    );
                    return None;
                }
            }
        }
        let data = match args.get(1) {
            None => None,
            Some(_) if matches!(method, "GET" | "HEAD") => None,
            Some(a) => {
                let (v, ty) = self.expr(line, &a.value)?;
                if ty != Ty::Json {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "Http request data that isn't an array",
                        format!("a `{ty:?}` value"),
                    );
                    return None;
                }
                Some(v)
            }
        };
        if let Some(app) = self.ctx.app {
            app.http_client.set(true);
        } else {
            self.gap(
                line,
                GapClass::NotYet,
                "Http client outside the app-level rules",
                String::new(),
            );
            return None;
        }
        Some((
            E::Http(Box::new(HttpE::Send {
                method,
                url,
                options,
                data,
                query,
            })),
            Ty::Obj(RESPONSE.to_owned(), super::ObjTy::HttpResponse),
        ))
    }

    /// `Http::pool(fn (Pool $pool) => [$pool->get(..), $pool->as('name')->post(..), ..])`: the
    /// requests in the order the closure makes them, keyed as `Pool` keys them (the next integer,
    /// or the name), sent together (Laravel 13.45 `PendingRequest::pool`, every request at once).
    /// A failed connection is a value in the results, not thrown.
    fn http_pool(&mut self, line: u32, args: &[php::Arg]) -> Option<(E, Ty)> {
        let gap = |t: &mut Self, what: &str| {
            t.gap(
                line,
                GapClass::NotYet,
                &format!("Http::pool() {what}"),
                String::new(),
            );
        };
        if args.len() != 1 || args[0].name.is_some() || args[0].spread {
            gap(self, "with a concurrency or named arguments");
            return None;
        }
        let Expr::Closure(f) = &args[0].value else {
            gap(self, "with a callback that isn't a closure");
            return None;
        };
        let (Some(p), [php::Stmt::Return(_, Some(Expr::Array(items)))]) =
            (f.params.first(), f.body.as_slice())
        else {
            gap(self, "with a callback that isn't one `return` of an array");
            return None;
        };
        let mut requests = Vec::new();
        let mut next = 0_i64;
        for item in items {
            if item.key.is_some() || item.spread {
                gap(
                    self,
                    "with keys in the callback's array (the pool keys its requests)",
                );
                return None;
            }
            let Some(mut steps) = pool_chain(&item.value, &p.name) else {
                gap(self, "with an item that isn't a request on the pool");
                return None;
            };
            let key = match steps.first() {
                Some(("as", a)) if a.len() == 1 && a[0].plain() => match &a[0].value {
                    Expr::Str(s) => {
                        let s = s.clone();
                        steps.remove(0);
                        match s.parse::<i64>() {
                            Ok(n) if n.to_string() == s => PoolKey::Index(n),
                            _ => PoolKey::Name(s),
                        }
                    }
                    _ => {
                        gap(self, "with a computed `as()` name");
                        return None;
                    }
                },
                _ => {
                    let k = PoolKey::Index(next);
                    next += 1;
                    k
                }
            };
            if let PoolKey::Index(n) = &key
                && *n >= next
            {
                next = n + 1;
            }
            let Some((last, last_args)) = steps.last().copied() else {
                gap(self, "with an item that doesn't send");
                return None;
            };
            let Some(method) = verb(last) else {
                gap(self, "with an item that doesn't end in a request");
                return None;
            };
            let (send, _) = self.http_send(line, method, &steps[..steps.len() - 1], last_args)?;
            let E::Http(h) = send else {
                return None;
            };
            requests.retain(|(k, _)| *k != key);
            requests.push((key, *h));
        }
        Some((
            E::Http(Box::new(HttpE::Pool(requests))),
            Ty::Obj(POOL.to_owned(), super::ObjTy::HttpPooled),
        ))
    }

    /// `retry($times, $sleepMilliseconds = 0, $when = null, $throw = true)`, by position or name.
    fn http_retry(&mut self, line: u32, args: &[php::Arg]) -> Option<RetryOpt> {
        const NAMES: [&str; 4] = ["times", "sleepMilliseconds", "when", "throw"];
        let mut given: [Option<&Expr>; 4] = [None; 4];
        for (i, a) in args.iter().enumerate() {
            let slot = match &a.name {
                Some(n) => NAMES.iter().position(|x| x == n),
                None if !a.spread => Some(i),
                None => None,
            };
            let Some(slot) = slot.filter(|s| *s < 4) else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "Http::retry() with an argument it doesn't name",
                    String::new(),
                );
                return None;
            };
            given[slot] = Some(&a.value);
        }
        let gap = |t: &mut Self, what: &str| {
            t.gap(
                line,
                GapClass::NotYet,
                &format!("Http::retry() {what}"),
                String::new(),
            );
        };
        let (times, waits) = match given[0] {
            Some(Expr::Array(items)) => {
                let mut waits = Vec::new();
                for i in items {
                    if i.key.is_some() || i.spread {
                        gap(self, "with a list of waits that has keys");
                        return None;
                    }
                    let (v, ty) = self.expr(line, &i.value)?;
                    if ty != Ty::Int {
                        gap(self, "with a wait that isn't an integer");
                        return None;
                    }
                    waits.push(v);
                }
                (E::Int(waits.len() as i64 + 1), Some(waits))
            }
            Some(x) => {
                let (v, ty) = self.expr(line, x)?;
                if ty != Ty::Int {
                    gap(self, "with a number of tries that isn't an integer");
                    return None;
                }
                (v, None)
            }
            None => {
                gap(self, "without its number of tries");
                return None;
            }
        };
        let sleep = match given[1] {
            None => E::Int(0),
            Some(x) => {
                let (v, ty) = self.expr(line, x)?;
                if ty != Ty::Int {
                    gap(
                        self,
                        "with a wait that isn't an integer (a closure computes it per attempt)",
                    );
                    return None;
                }
                v
            }
        };
        let when = match given[2] {
            None | Some(Expr::Null) => None,
            Some(Expr::Closure(f)) => Some(self.http_when(line, f)?),
            Some(_) => {
                gap(self, "with a `when` callback that isn't a closure");
                return None;
            }
        };
        let throw = match given[3] {
            None | Some(Expr::Bool(true)) => true,
            Some(Expr::Bool(false)) => false,
            Some(_) => {
                gap(self, "with a computed `throw`");
                return None;
            }
        };
        Some(RetryOpt {
            times,
            waits,
            sleep,
            when,
            throw,
        })
    }

    /// `retry()`'s `$when`: a closure whose body is one `return` of a boolean over its first
    /// parameter, the exception (`$e instanceof ConnectionException`). Its other parameters (the
    /// pending request, the method) and the variables around it aren't read.
    fn http_when(&mut self, line: u32, f: &php::FunctionLike) -> Option<(String, E)> {
        let body = match f.body.as_slice() {
            [Stmt::Return(_, Some(e))] => e,
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "Http::retry() `when` callback that isn't one `return`",
                    String::new(),
                );
                return None;
            }
        };
        let Some(p) = f.params.first() else {
            self.gap(
                line,
                GapClass::NotYet,
                "Http::retry() `when` callback without a parameter",
                String::new(),
            );
            return None;
        };
        let mut other = None;
        php::visit_expr(body, &mut |x| {
            if let Expr::Var(v) = x
                && *v != p.name
            {
                other.get_or_insert_with(|| v.clone());
            }
        });
        if let Some(v) = other {
            self.gap(
                line,
                GapClass::NotYet,
                "Http::retry() `when` callback that reads another variable",
                format!("`${v}`"),
            );
            return None;
        }
        let saved = self
            .vars
            .insert(p.name.clone(), Ty::Exc("Throwable".to_owned()));
        let out = self.expr(line, body);
        match saved {
            Some(t) => {
                self.vars.insert(p.name.clone(), t);
            }
            None => {
                self.vars.remove(&p.name);
            }
        }
        let (v, ty) = out?;
        if ty != Ty::Bool {
            self.gap(
                line,
                GapClass::NotYet,
                "Http::retry() `when` callback that doesn't return a boolean",
                format!("a `{ty:?}` value"),
            );
            return None;
        }
        Some((p.name.clone(), v))
    }

    /// `withHeaders(['Name' => $value, ..])`, or the same array in `array_filter()`.
    fn http_headers(&mut self, line: u32, e: &Expr) -> Option<HttpOpt> {
        let (items, filtered) = match e {
            Expr::Array(items) => (items, false),
            Expr::Call(f, a)
                if f == "array_filter" && a.len() == 1 && matches!(&a[0].value, Expr::Array(_)) =>
            {
                let Expr::Array(items) = &a[0].value else {
                    return None;
                };
                (items, true)
            }
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "Http::withHeaders() with a computed array",
                    String::new(),
                );
                return None;
            }
        };
        let mut headers = Vec::new();
        for i in items {
            let (Some(Expr::Str(name)), false) = (&i.key, i.spread) else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "HTTP header without a literal name",
                    String::new(),
                );
                return None;
            };
            let (v, ty) = self.expr(line, &i.value)?;
            let (v, optional) = match ty {
                Ty::Str => (v, false),
                Ty::Int => (E::ToText(Box::new(v)), false),
                Ty::Opt(t) if *t == Ty::Str && filtered => (v, true),
                Ty::Null if filtered => (E::Null, true),
                // A PHP value (a ternary of text and null): what `array_filter()` keeps of it.
                Ty::Json if filtered => (E::Http(Box::new(HttpE::JsonHeader(Box::new(v)))), true),
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "HTTP header value that isn't text",
                        format!(
                            "`{name}`: a `{ty:?}` value (a null header needs `array_filter()`)"
                        ),
                    );
                    return None;
                }
            };
            headers.push((name.clone(), v, optional));
        }
        Some(HttpOpt::Headers { headers, filtered })
    }

    /// `Http::post(..);` as a statement: the request is sent, its response dropped.
    pub(super) fn http_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(line, e) = s else {
            return None;
        };
        chain(e)?;
        let out = self.http_expr(*line, e)?;
        Some(out.map(|(v, _)| vec![S::Expr(v)]))
    }
}
