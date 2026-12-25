//! `redirect()`, `to_route()`, `back()` and the `Redirect` facade in a handler, and what their
//! `with()`, `withErrors()`, `withInput()` and `onlyInput()` leave in the session for the next page.
//!
//! The session is the generated app's own (the framework's `StartSession`), so the page that reads
//! the flash must be one it answers. Where the app keeps PHP's session through the bridge
//! ([`super::app::AppCtx::php_session`]), the flash goes there with the request's one save
//! (`session/write` with `close`), and a redirect that reads the session is a gap.

use super::{E, GapClass, Mode, T, Ty};
use crate::php::{self, Expr};

/// What a redirect leaves in the session for the next request.
#[derive(Debug, Clone, PartialEq)]
pub enum Flash {
    /// `->with($key, $value)`: the value as JSON.
    With { key: String, value: E },
    /// `->withErrors([$field => $messages])`: the default bag.
    Errors(Vec<(String, Vec<E>)>),
    /// `->withInput()`, or `->onlyInput(...$keys)`.
    Input(Option<Vec<String>>),
}

impl Flash {
    /// The expressions it evaluates.
    pub fn values(&self) -> Vec<&E> {
        match self {
            Flash::With { value, .. } => vec![value],
            Flash::Errors(fields) => fields.iter().flat_map(|(_, m)| m).collect(),
            Flash::Input(_) => Vec::new(),
        }
    }
}

/// `$destination` of a redirect to `url()->previous()`.
pub const BACK: &str = "redirect_back";

/// `$destination` of a redirect to the page a guest was sent away from, else to its argument.
pub const INTENDED: &str = "redirect_intended";

/// Session keys the framework or Laravel gives a meaning of their own.
const RESERVED: &[&str] = &["errors", "url"];

fn is_facade(class: &str) -> bool {
    class == "Redirect" || class.ends_with("\\Facades\\Redirect")
}

/// Whether an expression is a redirect: one of the helpers, the facade, or a call on one.
pub(super) fn is_redirect(e: &Expr) -> bool {
    match e {
        Expr::Call(name, _) => matches!(name.as_str(), "redirect" | "to_route" | "back"),
        Expr::StaticCall { class, .. } => is_facade(class),
        Expr::MethodCall { object, .. } => is_redirect(object),
        _ => false,
    }
}

impl T<'_, '_> {
    fn redirect_gap<X>(&mut self, line: u32, construct: &str, evidence: String) -> Option<X> {
        self.gap(line, GapClass::NotYet, construct, evidence);
        None
    }

    /// The response of a redirect with its `with..()` calls.
    pub(super) fn redirect_response(&mut self, line: u32, e: &Expr) -> Option<E> {
        let mut base = e;
        let mut calls = Vec::new();
        while let Expr::MethodCall {
            object,
            method,
            args,
            ..
        } = base
            && (method.starts_with("with") || method == "onlyInput")
        {
            calls.push((method.as_str(), args.as_slice()));
            base = object;
        }
        let (to, status) = self.redirect_to(line, base)?;
        let mut flash = Vec::new();
        for (method, args) in calls.into_iter().rev() {
            self.redirect_flash(line, method, args, &mut flash)?;
        }
        Some(E::Redirect {
            to: Box::new(to),
            status,
            flash,
        })
    }

    /// Where a redirect goes, and its status.
    fn redirect_to(&mut self, line: u32, e: &Expr) -> Option<(E, u16)> {
        let (method, args, how) = match e {
            Expr::Call(name, args) if name == "to_route" => ("route", args, "to_route()"),
            Expr::Call(name, args) if name == "back" => ("back", args, "back()"),
            Expr::Call(_, args) if args.is_empty() => {
                let evidence = self.describe(e);
                return self.redirect_gap(line, "redirect() without a destination", evidence);
            }
            Expr::Call(_, args) => ("to", args, "redirect()"),
            Expr::StaticCall { method, args, .. } => (method.as_str(), args, "redirect()->to()"),
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } if matches!(&**object, Expr::Call(n, a) if n == "redirect" && a.is_empty()) => {
                (method.as_str(), args, "redirect()->to()")
            }
            Expr::MethodCall { method, .. } => {
                return self.redirect_gap(
                    line,
                    &format!("->{method}() on a redirect"),
                    String::new(),
                );
            }
            _ => return None,
        };
        match method {
            "to" | "away" => {
                let (Some(dest), 1..=2) = (Expr::positional(args, 0), args.len()) else {
                    return self.redirect_gap(
                        line,
                        &format!("{how} with headers or named arguments"),
                        String::new(),
                    );
                };
                let status = match args.len() {
                    1 => 302,
                    _ => self.status(line, Expr::positional(args, 1))?,
                };
                let to = self.destination(line, dest)?;
                // `away()` (Laravel 13 `Redirector::away`) answers with the path as given; `to()`
                // makes it absolute (`UrlGenerator::to`).
                Some(match method {
                    "away" => (E::Func("redirect_away".to_owned(), vec![to]), status),
                    _ => (to, status),
                })
            }
            "route" => Some((self.redirect_route(line, args)?, 302)),
            "back" => {
                let status = match (args.len(), Expr::positional(args, 0)) {
                    (0, _) => 302,
                    (1, Some(status)) => self.status(line, Some(status))?,
                    _ => {
                        return self.redirect_gap(
                            line,
                            "back() with headers, a fallback or named arguments",
                            String::new(),
                        );
                    }
                };
                self.redirect_session(line, "back()")?;
                Some((E::Func(BACK.to_owned(), Vec::new()), status))
            }
            "intended" => {
                if args.len() > 2 || args.iter().any(|a| a.spread || a.name.is_some()) {
                    return self.redirect_gap(
                        line,
                        "redirect()->intended() with headers or named arguments",
                        String::new(),
                    );
                }
                let fallback = match args.first() {
                    Some(a) => self.destination(line, &a.value)?,
                    None => E::Str("/".to_owned()),
                };
                let status = match args.get(1) {
                    Some(a) => self.status(line, Some(&a.value))?,
                    None => 302,
                };
                self.redirect_session(line, "redirect()->intended()")?;
                Some((E::Func(INTENDED.to_owned(), vec![fallback]), status))
            }
            other => self.redirect_gap(line, &format!("redirect()->{other}()"), String::new()),
        }
    }

    /// A redirect destination: text, literal or computed.
    fn destination(&mut self, line: u32, dest: &Expr) -> Option<E> {
        let (to, ty) = self.expr(line, dest)?;
        if ty != Ty::Str {
            return self.redirect_gap(
                line,
                "redirect to a destination that isn't text",
                String::new(),
            );
        }
        Some(to)
    }

    /// The path of `redirect()->route($name, $parameters)`.
    fn redirect_route(&mut self, line: u32, args: &[php::Arg]) -> Option<E> {
        let (Some(Expr::Str(name)), 1..=2) = (Expr::positional(args, 0), args.len()) else {
            return self.redirect_gap(
                line,
                "redirect to a named route with parameters",
                String::new(),
            );
        };
        let Some(uri) = self.ctx.route_names.get(name).cloned() else {
            return self.redirect_gap(
                line,
                "redirect to an unknown route name",
                format!("`{name}`"),
            );
        };
        match Expr::positional(args, 1) {
            Some(params) => self.route_path(line, name, &uri, params),
            None if args.len() == 1 && !uri.contains('{') => Some(E::Str(uri)),
            None => self.redirect_gap(
                line,
                "redirect to a named route with parameters",
                format!("`{name}`"),
            ),
        }
    }

    /// Marks a redirect that reads the session, which must be the generated app's own.
    fn redirect_session(&mut self, line: u32, what: &str) -> Option<()> {
        self.redirect_leaves(line, what)?;
        if self.ctx.app.is_some_and(|app| app.php_session) {
            return self.redirect_gap(
                line,
                &format!("{what} with the PHP app's session"),
                "the web routes keep PHP's session through the bridge".to_owned(),
            );
        }
        Some(())
    }

    /// Marks a redirect that leaves something in the session.
    fn redirect_leaves(&mut self, line: u32, what: &str) -> Option<()> {
        if self.ctx.mode != Mode::Handler {
            return self.redirect_gap(
                line,
                &format!("{what} outside a route handler"),
                String::new(),
            );
        }
        if let Some(app) = self.ctx.app {
            app.redirect_session.set(true);
        }
        self.needs_request = true;
        Some(())
    }

    /// One `with..()` call on a redirect.
    fn redirect_flash(
        &mut self,
        line: u32,
        method: &str,
        args: &[php::Arg],
        out: &mut Vec<Flash>,
    ) -> Option<()> {
        let what = format!("->{method}() on a redirect");
        if args.iter().any(|a| a.spread || a.name.is_some()) {
            return self.redirect_gap(
                line,
                &format!("{what} with named or spread arguments"),
                String::new(),
            );
        }
        let first = args.first().map(|a| &a.value);
        match (method, args.len(), first) {
            ("with", 1, Some(Expr::Array(items))) => {
                for item in items {
                    let (Some(Expr::Str(key)), false) = (&item.key, item.spread) else {
                        return self.redirect_gap(
                            line,
                            &format!("{what} with a computed key"),
                            String::new(),
                        );
                    };
                    out.push(self.flash_with(line, key, &item.value)?);
                }
            }
            ("with", 1..=2, Some(Expr::Str(key))) => {
                let value = args.get(1).map_or(&Expr::Null, |a| &a.value);
                out.push(self.flash_with(line, key, value)?);
            }
            ("with", ..) => {
                return self.redirect_gap(
                    line,
                    &format!("{what} with a computed key"),
                    String::new(),
                );
            }
            ("withInput", 0, _) => {
                self.uses.input = true;
                out.push(Flash::Input(None));
            }
            ("onlyInput", 1.., _) => {
                let mut keys = Vec::new();
                for a in args {
                    match &a.value {
                        Expr::Str(k) if !k.is_empty() && !k.contains(['.', '*']) => {
                            keys.push(k.clone());
                        }
                        _ => {
                            return self.redirect_gap(
                                line,
                                &format!("{what} with a computed or dotted key"),
                                String::new(),
                            );
                        }
                    }
                }
                self.uses.input = true;
                out.push(Flash::Input(Some(keys)));
            }
            ("withErrors", 1, Some(errors)) => {
                let fields = self.flash_errors(line, &what, errors)?;
                out.push(Flash::Errors(fields));
            }
            _ => return self.redirect_gap(line, &what, String::new()),
        }
        self.redirect_leaves(line, &what)
    }

    fn flash_with(&mut self, line: u32, key: &str, value: &Expr) -> Option<Flash> {
        let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
        if key.is_empty()
            || key.starts_with('_')
            || !key.bytes().all(plain)
            || RESERVED.contains(&key)
            // A login's own: PHP's side of a shared session refuses them (`SessionFlash::allow`).
            || key.starts_with("login_")
            || key.starts_with("password_hash_")
        {
            return self.redirect_gap(
                line,
                "->with() on a redirect with this key",
                format!("`{key}`"),
            );
        }
        let (v, ty) = self.expr(line, value)?;
        let inner = match &ty {
            Ty::Opt(t) => &**t,
            t => t,
        };
        if !matches!(
            inner,
            Ty::Str | Ty::Int | Ty::Float | Ty::Bool | Ty::Null | Ty::Json
        ) {
            return self.redirect_gap(
                line,
                "->with() on a redirect with an object",
                format!("`{key}`"),
            );
        }
        Some(Flash::With {
            key: key.to_owned(),
            value: self.json(v, &ty),
        })
    }

    /// `withErrors($provider)`: an array of messages by field, or one message.
    fn flash_errors(
        &mut self,
        line: u32,
        what: &str,
        errors: &Expr,
    ) -> Option<Vec<(String, Vec<E>)>> {
        let texts = |t: &mut Self, value: &Expr| {
            let (v, ty) = t.expr(line, value)?;
            if ty != Ty::Str {
                return t.redirect_gap(
                    line,
                    &format!("{what} with a message that isn't text"),
                    String::new(),
                );
            }
            Some(v)
        };
        let Expr::Array(items) = errors else {
            return Some(vec![("0".to_owned(), vec![texts(self, errors)?])]);
        };
        let mut out: Vec<(String, Vec<E>)> = Vec::new();
        for item in items {
            let key = match (&item.key, item.spread) {
                (None, false) => out.len().to_string(),
                (Some(Expr::Str(k)), false) if k.parse::<i64>().is_err() => k.clone(),
                _ => {
                    return self.redirect_gap(
                        line,
                        &format!("{what} with a computed key"),
                        String::new(),
                    );
                }
            };
            if out.iter().any(|(k, _)| *k == key)
                || (item.key.is_none() && items.iter().any(|i| i.key.is_some()))
            {
                return self.redirect_gap(line, &format!("{what} with these keys"), String::new());
            }
            let messages = match &item.value {
                Expr::Array(list) => {
                    let mut messages = Vec::new();
                    for m in list {
                        if m.key.is_some() || m.spread {
                            return self.redirect_gap(
                                line,
                                &format!("{what} with a computed key"),
                                String::new(),
                            );
                        }
                        messages.push(texts(self, &m.value)?);
                    }
                    messages
                }
                value => vec![texts(self, value)?],
            };
            out.push((key, messages));
        }
        Some(out)
    }
}
