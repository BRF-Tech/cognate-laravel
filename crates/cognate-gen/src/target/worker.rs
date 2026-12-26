//! A command's output, the `File` facade, the paths helpers, a job's attempts
//! (`body_worker.rs`) and Laravel's `Http` client (`body_http.rs`) as laravel-rust 0.1.5 code,
//! over the runtimes `src/console_php.rs` and `src/http_client.rs`.

use std::fmt::Write as _;

use super::{expr, top};
use crate::body::E;
use crate::body::http::{HttpE, HttpOpt};
use crate::body::worker::{WorkerE, WorkerS};
use crate::names::{self, string_literal as lit};

/// `src/console_php.rs`.
pub fn console_php(app: &crate::ir::App) -> String {
    format!(
        "{}\n{}\n/// The progress bar's line breaks as the PHP app's `vendor/symfony/console` draws them:\n/// before every redraw past step 0 (`true`, Symfony Console 8.1) or before every redraw but\n/// the first (`false`: 7.4 and 8.2, and an app without `vendor/`).\nconst PROGRESS_NEWLINE_BY_STEP: bool = {};\n",
        super::HEADER,
        include_str!("../../templates/laravel-rust/console_php.rs"),
        app.progress_newline_by_step
    )
}

/// `src/php_hash.rs`.
pub fn php_hash() -> String {
    format!(
        "{}\n{}",
        super::HEADER,
        include_str!("../../templates/laravel-rust/php_hash.rs")
    )
}

/// `src/http_client.rs`, with the `User-Agent` the app's Guzzle sends.
pub fn http_client(app: &crate::ir::App) -> String {
    format!(
        "{}\n{}\n/// Guzzle's default `User-Agent`, from the PHP app's Guzzle (`Client::defaultUserAgent()`).\nconst GUZZLE_USER_AGENT: &str = \"GuzzleHttp/{}\";\n",
        super::HEADER,
        include_str!("../../templates/laravel-rust/http_client.rs"),
        app.guzzle_major
    )
}

/// A text argument, borrowed.
fn text(e: &E) -> String {
    match e {
        E::Str(s) => lit(s),
        other => format!("&{}", expr(other)),
    }
}

pub fn stmt(s: &mut String, w: &WorkerS, depth: usize) {
    let ind = "    ".repeat(depth);
    match w {
        WorkerS::Line { style, text: t } => {
            let style = match style {
                Some(st) => format!("Some({})", lit(st)),
                None => "None".to_owned(),
            };
            let _ = writeln!(s, "{ind}out.line({style}, {});", text(t));
        }
        WorkerS::NewLine(n) => {
            let _ = writeln!(s, "{ind}out.new_line({});", top(n));
        }
        WorkerS::Table { headers, rows } => {
            let hs: Vec<String> = headers.iter().map(top).collect();
            let _ = writeln!(s, "{ind}out.table(&[{}], &{})?;", hs.join(", "), expr(rows));
        }
        WorkerS::ProgressNew { var, max } => {
            let _ = writeln!(
                s,
                "{ind}let mut {var} = crate::console_php::ProgressBar::new(out, {});",
                top(max)
            );
        }
        WorkerS::ProgressAdvance { var, step } => {
            let _ = writeln!(s, "{ind}{var}.advance({});", top(step));
        }
        WorkerS::ProgressStart { var, max } => {
            let max = match max {
                Some(m) => format!("Some({})", top(m)),
                None => "None".to_owned(),
            };
            let _ = writeln!(s, "{ind}{var}.start({max});");
        }
        WorkerS::ProgressFinish { var } => {
            let _ = writeln!(s, "{ind}{var}.finish();");
        }
        WorkerS::Fs { op, args } => {
            let a: Vec<String> = args.iter().map(text).collect();
            let _ = writeln!(s, "{ind}crate::console_php::{op}({})?;", a.join(", "));
        }
        WorkerS::Continue => {
            let _ = writeln!(s, "{ind}continue;");
        }
        WorkerS::Break => {
            let _ = writeln!(s, "{ind}break;");
        }
        WorkerS::CallCommand {
            name,
            silent,
            target,
            ..
        } => match target {
            Some((module, args)) => {
                let mut a: Vec<String> = args.iter().map(top).collect();
                a.push(if *silent {
                    "&mut crate::console_php::Out::Silent".to_owned()
                } else {
                    "&mut *out".to_owned()
                });
                let _ = writeln!(
                    s,
                    "{ind}crate::console::{module}::run({}).await?;",
                    a.join(", ")
                );
            }
            // Not resolved (the post-pass makes such a command untranslated).
            None => {
                let _ = writeln!(
                    s,
                    "{ind}return Err({});",
                    super::not_translated(&format!(
                        "the command {name} isn't translated (see cognate/report.json)"
                    ))
                );
            }
        },
    }
}

pub fn expr_of(w: &WorkerE) -> String {
    match w {
        WorkerE::Path(helper, arg) => match arg {
            Some(a) => format!("crate::console_php::{helper}({})", text(a)),
            None => format!("crate::console_php::{helper}(\"\")"),
        },
        WorkerE::Fs { op, args, fallible } => {
            let a: Vec<String> = args.iter().map(text).collect();
            format!(
                "crate::console_php::{op}({}){}",
                a.join(", "),
                if *fallible { "?" } else { "" }
            )
        }
        WorkerE::FileInfo(file, accessor) => {
            let var = match &**file {
                E::Var(v, _) => names::ident(v),
                other => expr(other),
            };
            format!("{var}.{accessor}()")
        }
        WorkerE::Count(list) => format!("({}.len() as i64)", expr(list)),
        WorkerE::Attempts => "i64::from(attempt.number())".to_owned(),
        WorkerE::TextToInt(v) => format!("crate::console_php::text_to_int(&{})", expr(v)),
        WorkerE::TimeShift {
            at,
            seconds,
            factor,
        } => format!(
            "{}.checked_add(laravel::time::SignedDuration::from_secs({} * {factor}_i64)).map_err(|_| crate::clock::out_of_range())?",
            expr(at),
            expr(seconds)
        ),
        WorkerE::HashHmac { data, key } => format!(
            "crate::php_hash::hash_hmac_sha256({}, {})?",
            top(data),
            top(key)
        ),
        WorkerE::IntListAt {
            list,
            index,
            default,
        } => {
            let items: Vec<String> = list.iter().map(|n| format!("{n}_i64")).collect();
            let pick = format!(
                "usize::try_from({}).ok().and_then(|cognate_i| [{}].get(cognate_i).copied())",
                top(index),
                items.join(", ")
            );
            match default {
                Some(d) if crate::body::lazy::costless(d) => {
                    format!("{pick}.unwrap_or({})", top(d))
                }
                Some(d) => format!(
                    "match {pick} {{ Some(value) => value, None => {} }}",
                    top(d)
                ),
                None => format!(
                    "{pick}.ok_or_else(|| crate::errors::Exception::app(crate::errors::ERROR, \"Undefined array key\", Vec::new()))?"
                ),
            }
        }
    }
}

pub fn http(h: &HttpE) -> String {
    match h {
        HttpE::Send { .. } => format!("{}.send().await?", pending(h)),
        HttpE::Pool(requests) => {
            let items: Vec<String> = requests
                .iter()
                .map(|(k, r)| format!("({}, {})", pool_key(k), pending(r)))
                .collect();
            format!("crate::http_client::pool(vec![{}]).await", items.join(", "))
        }
        HttpE::Pooled {
            pool,
            key,
            method,
            arg,
        } => {
            let r = format!(
                "{}.response(&{}, {})?",
                names::ident(pool),
                pool_key(key),
                lit(method)
            );
            match arg {
                Some(a) => format!("{r}.{method}({})", text(a)),
                None => format!("{r}.{method}()"),
            }
        }
        other => http_rest(other),
    }
}

fn pool_key(k: &crate::body::http::PoolKey) -> String {
    match k {
        crate::body::http::PoolKey::Index(n) => format!("crate::http_client::Key::Index({n})"),
        crate::body::http::PoolKey::Name(s) => {
            format!("crate::http_client::Key::Name({})", lit(s))
        }
    }
}

/// A request being built, before it is sent.
fn pending(h: &HttpE) -> String {
    match h {
        HttpE::Send {
            method,
            url,
            options,
            data,
            query,
        } => {
            let mut s = format!(
                "crate::http_client::Pending::new({}, {})",
                lit(method),
                expr(url)
            );
            for o in options {
                match o {
                    HttpOpt::Headers { headers, filtered } => {
                        for (name, value, optional) in headers {
                            let v = match (value, optional) {
                                (E::Null, _) => "None::<String>".to_owned(),
                                (v, true) => top(v),
                                (v, false) => format!("Some({})", top(v)),
                            };
                            let _ = write!(s, ".header({}, {v}, {filtered})", lit(name));
                        }
                    }
                    HttpOpt::Body {
                        content,
                        content_type,
                    } => {
                        let _ = write!(s, ".body({}, {})", top(content), top(content_type));
                    }
                    HttpOpt::Token(t) => {
                        let _ = write!(s, ".token({})", top(t));
                    }
                    HttpOpt::AcceptJson => s.push_str(".accept_json()"),
                    HttpOpt::AsJson => s.push_str(".as_json()"),
                    HttpOpt::AsForm => s.push_str(".as_form()"),
                    HttpOpt::Timeout(v, float) => {
                        if *float {
                            let _ = write!(s, ".timeout({})", top(v));
                        } else {
                            let _ = write!(s, ".timeout(({}) as f64)", top(v));
                        }
                    }
                    HttpOpt::Retry(r) => {
                        let waits = match &r.waits {
                            Some(w) => format!(
                                "Some(vec![{}])",
                                w.iter().map(top).collect::<Vec<_>>().join(", ")
                            ),
                            None => "None".to_owned(),
                        };
                        let when = match &r.when {
                            Some((var, body)) => format!(
                                "Some(crate::http_client::When::new(|cognate_e: &crate::errors::Exception| {{ #[allow(unused_variables)] let {} = cognate_e.clone(); {} }}))",
                                names::ident(var),
                                top(body)
                            ),
                            None => "None".to_owned(),
                        };
                        let _ = write!(
                            s,
                            ".retry({}, {waits}, {}, {when}, {})",
                            top(&r.times),
                            top(&r.sleep),
                            r.throw
                        );
                    }
                }
            }
            match query.as_deref() {
                Some((q, true)) => {
                    let _ = write!(s, ".query_text({})", top(q));
                }
                Some((q, false)) => {
                    let _ = write!(s, ".query({})?", super::json(q));
                }
                None => {}
            }
            if let Some(d) = data {
                let _ = write!(s, ".data({})?", super::json(d));
            }
            s
        }
        other => http_rest(other),
    }
}

fn http_rest(h: &HttpE) -> String {
    match h {
        HttpE::JsonHeader(v) => format!("crate::http_client::json_header({})", top(v)),
        HttpE::Response {
            response,
            method,
            arg,
        } => {
            let r = names::ident(response);
            match arg {
                Some(a) => format!("{r}.{method}({})", text(a)),
                None => format!("{r}.{method}()"),
            }
        }
        HttpE::Send { .. } | HttpE::Pool(_) | HttpE::Pooled { .. } => http(h),
    }
}
