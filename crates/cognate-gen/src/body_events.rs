//! The app's events (generators v0.8): `X::dispatch(..)`, `event(new X(..))` and
//! `Event::dispatch(new X(..))` of one of the app's event classes run the listeners PHP's event
//! dispatcher holds for it, in its order, where the dispatch stands.
//!
//! Which listeners run is the app's run-time registration: listeners found by event discovery
//! (`app/Listeners`) and listeners its providers register with `Event::listen()` both end up in
//! the dispatcher, and one registered both ways runs twice. php-facts reads them from the booted
//! app (`laravel.events`, php/src/Audit/Facts/events.php); the generator never guesses them.
//!
//! A listener is a call of one of the app's functions (`src/app_code.rs`): its `handle(X $event)`
//! translated with the event's properties as its parameters (`$event->orderId` reads one), since
//! an event is a value its constructor fills from its promoted parameters. What PHP would do
//! another way is a gap: a queued listener (`ShouldQueue`: pushed to the queue), a closure
//! listener, a wildcard listener, a listener that may stop the others (`return false`), an event
//! that is broadcast or waits for the commit, and an event whose constructor computes.

use super::{AppS, S, T};
use crate::facts::{EventListener, Facts};
use crate::names;
use crate::php::{self, Expr, Stmt};
use crate::report::GapClass;

/// Laravel's `Dispatchable` trait for events.
const DISPATCHABLE: &str = "Illuminate\\Foundation\\Events\\Dispatchable";

/// Interfaces that change when or where the dispatcher sends an event.
const NOT_NOW: &[&str] = &[
    "ShouldBroadcast",
    "ShouldBroadcastNow",
    "ShouldDispatchAfterCommit",
    "ShouldQueue",
];

/// The interfaces a class has: its own, its parents' and those they extend. And the first parent
/// whose source isn't the app's.
fn interfaces(facts: &Facts, class: &str) -> (Vec<String>, Option<String>) {
    let mut unread = None;
    let mut names: Vec<String> = Vec::new();
    for name in std::iter::once(class.to_owned()).chain(facts.ancestors(class)) {
        match facts
            .class(&name)
            .as_ref()
            .and_then(|(_, p)| p.class(&name))
        {
            Some(c) => names.extend(c.implements.iter().cloned()),
            None => unread = Some(name),
        }
    }
    let mut i = 0;
    while i < names.len() {
        let name = names[i].trim_start_matches('\\').to_owned();
        i += 1;
        if let Some(c) = facts
            .class(&name)
            .as_ref()
            .and_then(|(_, p)| p.class(&name))
        {
            let more: Vec<String> = c
                .parents
                .iter()
                .filter(|p| !names.contains(p))
                .cloned()
                .collect();
            names.extend(more);
        }
    }
    (names, unread)
}

/// Whether `pattern` (`orders.*`) matches `name` as `Str::is` does.
pub(super) fn str_is(pattern: &str, name: &str) -> bool {
    if pattern == name {
        return true;
    }
    let mut re = String::from("^");
    for ch in pattern.chars() {
        match ch {
            '*' => re.push_str(".*"),
            c => re.push_str(&regex::escape(&c.to_string())),
        }
    }
    re.push('$');
    regex::Regex::new(&re).is_ok_and(|r| r.is_match(name))
}

impl T<'_, '_> {
    /// A dispatch of one of the app's events as a statement, or `None` when `s` isn't one.
    pub(super) fn event_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(line, e) = s else {
            return None;
        };
        let line = *line;
        let app = self.ctx.app?;
        let (class, args) = match e {
            Expr::StaticCall {
                class,
                method,
                args,
            } if method == "dispatch" => {
                let class = class.trim_start_matches('\\');
                if class == "Illuminate\\Support\\Facades\\Event" {
                    match args.as_slice() {
                        [a] if a.name.is_none() && !a.spread => match &a.value {
                            Expr::New { class, args } => (class.clone(), args.clone()),
                            _ => return None,
                        },
                        _ => return None,
                    }
                } else {
                    (class.to_owned(), args.clone())
                }
            }
            Expr::Call(name, a) if name == "event" && a.len() == 1 => match &a[0].value {
                Expr::New { class, args } => (class.clone(), args.clone()),
                _ => return None,
            },
            _ => return None,
        };
        let class = class.trim_start_matches('\\').to_owned();
        let (file, parsed) = app.facts.class(&class)?;
        let c = parsed.class(&class)?.clone();
        let dispatchable = c
            .traits
            .iter()
            .any(|t| t.trim_start_matches('\\') == DISPATCHABLE);
        let via_static = matches!(e, Expr::StaticCall { class: k, .. } if k.trim_start_matches('\\') != "Illuminate\\Support\\Facades\\Event");
        if via_static && !dispatchable {
            return None;
        }
        let base = names::basename(&class).to_owned();
        // Default-deny (`attributes::unread_in_chain`).
        let unread =
            crate::attributes::unread_in_chain(app.facts, &class, crate::attributes::ALLOWED);
        if !unread.is_empty() {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("event `{base}` with an attribute the generator doesn't read"),
                crate::attributes::evidence(&unread.join(", ")),
            );
            return Some(None);
        }
        let Some(events) = app.facts.events.as_ref() else {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("event `{base}` dispatched"),
                "php-facts without the app's event listeners (`laravel.events`, events.php): which listeners PHP runs is the app's run-time registration".to_owned(),
            );
            return Some(None);
        };
        if let Some(w) = events.wildcards.iter().find(|w| str_is(w, &class)) {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("event `{base}` with a wildcard listener"),
                format!("`Event::listen('{w}', ..)`: wildcard listeners aren't translated yet"),
            );
            return Some(None);
        }
        let (interfaces, unread) = interfaces(app.facts, &class);
        if let Some(parent) = unread {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("event `{base}` of a parent class that isn't in the app's code"),
                format!("`{parent}` may broadcast it or hold it until the transaction commits"),
            );
            return Some(None);
        }
        if let Some(i) = interfaces
            .iter()
            .find(|i| NOT_NOW.contains(&names::basename(i)))
        {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("event `{base}` that implements `{}`", names::basename(i)),
                "the dispatcher broadcasts it or holds it until the transaction commits; not translated yet".to_owned(),
            );
            return Some(None);
        }
        // The event's properties: its constructor's promoted parameters.
        let params = match c.method("__construct") {
            None => Vec::new(),
            Some(ctor) => {
                if !ctor.body.is_empty() || ctor.params.iter().any(|p| p.promoted.is_none()) {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!(
                            "event `{base}` whose constructor does more than promote its parameters"
                        ),
                        format!("{file}:{}", ctor.line),
                    );
                    return Some(None);
                }
                ctor.params.clone()
            }
        };
        if args.iter().any(|a| a.spread) || args.len() > params.len() {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("event `{base}` built with spread or extra arguments"),
                String::new(),
            );
            return Some(None);
        }
        // The event is built once: its values, in the order of its parameters.
        let mut out = Vec::new();
        let mut values: Vec<String> = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let arg = args
                .iter()
                .find(|a| a.name.as_deref() == Some(p.name.as_str()))
                .or_else(|| args.get(i).filter(|a| a.name.is_none()))
                .map(|a| &a.value)
                .or(p.default.as_ref());
            let Some(arg) = arg else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("event `{base}` built without an argument"),
                    format!("`${}`", p.name),
                );
                return Some(None);
            };
            let hint = p.hint.as_deref().unwrap_or("");
            let Some(want) = self.hint_ty(hint, p.nullable) else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("event `{base}` with a property of an unsupported type"),
                    format!("`{hint} ${}`", p.name),
                );
                return Some(None);
            };
            let Some((v, ty)) = self.expr(line, arg) else {
                return Some(None);
            };
            let Some(v) = self.coerce(line, v, &ty, &want) else {
                return Some(None);
            };
            let var = format!("cognate_event_{line}_{i}");
            self.vars.insert(var.clone(), want);
            out.push(S::Let {
                name: names::ident(&var),
                value: v,
                mutable: false,
            });
            values.push(var);
        }
        let empty = Vec::new();
        let listeners = events.listeners.get(&class).unwrap_or(&empty).clone();
        for l in &listeners {
            let (lclass, method) = match l {
                EventListener::Class {
                    queued: true,
                    class: lc,
                    ..
                } => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("queued listener `{}` of `{base}`", names::basename(lc)),
                        "a `ShouldQueue` listener is pushed to the queue (`CallQueuedListener`); not translated yet".to_owned(),
                    );
                    return Some(None);
                }
                EventListener::Class { class, method, .. } => (class.clone(), method.clone()),
                EventListener::Closure(at) => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("closure listener of `{base}`"),
                        at.clone(),
                    );
                    return Some(None);
                }
                EventListener::Unknown(what) => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("listener of `{base}` php-facts couldn't name"),
                        what.clone(),
                    );
                    return Some(None);
                }
            };
            if !self.listener_override(line, &class, &params, &lclass, &method) {
                return Some(None);
            }
            let args: Vec<php::Arg> = values
                .iter()
                .map(|v| php::Arg {
                    name: None,
                    value: Expr::Var(v.clone()),
                    spread: false,
                })
                .collect();
            let Some((call, _)) = self.call_app(line, &lclass, &method, &args, None) else {
                return Some(None);
            };
            out.push(S::App(Box::new(AppS::Effect(call))));
        }
        Some(Some(out))
    }

    /// Registers the listener's method, rewritten to take the event's properties as its
    /// parameters (`$event->x` reads `$x`), for `call_app` to translate. `false` (with a gap) when
    /// the listener isn't one that can be.
    fn listener_override(
        &mut self,
        line: u32,
        event: &str,
        props: &[php::Param],
        listener: &str,
        method: &str,
    ) -> bool {
        let Some(app) = self.ctx.app else {
            return false;
        };
        let lbase = names::basename(listener).to_owned();
        let Some((file, parsed)) = app.facts.class(listener) else {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("listener `{lbase}` that isn't in the app's code"),
                format!("`{listener}`"),
            );
            return false;
        };
        let Some(c) = parsed.class(listener) else {
            return false;
        };
        // Default-deny (`attributes::unread_in_chain`): the container builds the listener, and
        // an attribute the generator doesn't read may change what it does.
        let unread =
            crate::attributes::unread_in_chain(app.facts, listener, crate::attributes::ALLOWED);
        if !unread.is_empty() {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("listener `{lbase}` with an attribute the generator doesn't read"),
                crate::attributes::evidence(&unread.join(", ")),
            );
            return false;
        }
        let Some(m) = c.method(method) else {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("listener `{lbase}` without `{method}()`"),
                file.clone(),
            );
            return false;
        };
        if !matches!(m.returns.as_deref(), None | Some("void")) {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("listener `{lbase}::{method}()` that returns a value"),
                "a listener that returns `false` stops the ones after it; not translated yet"
                    .to_owned(),
            );
            return false;
        }
        let [p] = m.params.as_slice() else {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("listener `{lbase}::{method}()` that doesn't take one event"),
                String::new(),
            );
            return false;
        };
        let hint = p.hint.as_deref().unwrap_or("").trim_start_matches('\\');
        if !hint.is_empty() && hint != event {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("listener `{lbase}::{method}()` typed with another class"),
                format!("`{hint}`"),
            );
            return false;
        }
        let ev = p.name.clone();
        let rename = |prop: &str| format!("cognate_{ev}_{prop}");
        // Every use of the event reads one of its properties.
        let mut whole = false;
        let mut body = m.body.clone();
        for s in &mut body {
            php::rewrite_stmt(s, &mut |x| {
                if let Expr::Prop { object, name, .. } = x
                    && matches!(&**object, Expr::Var(v) if *v == ev)
                    && props.iter().any(|p| &p.name == name)
                {
                    *x = Expr::Var(rename(name));
                } else if let Expr::Closure(c) = x
                    && c.uses.contains(&ev)
                {
                    c.uses.retain(|u| *u != ev);
                    c.uses.extend(props.iter().map(|q| rename(&q.name)));
                }
            });
            php::visit_stmt(s, &mut |x| {
                if matches!(x, Expr::Var(v) if *v == ev) {
                    whole = true;
                }
            });
        }
        if whole {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("listener `{lbase}::{method}()` that uses the event other than reading its properties"),
                format!("{file}:{}", m.line),
            );
            return false;
        }
        let mut rewritten = m.clone();
        rewritten.body = body;
        rewritten.params = props
            .iter()
            .map(|q| php::Param {
                name: rename(&q.name),
                hint: q.hint.clone(),
                union: q.union,
                nullable: q.nullable,
                default: None,
                variadic: false,
                by_ref: false,
                promoted: None,
                readonly: false,
                doc: q.doc.clone(),
                attributes: Vec::new(),
            })
            .collect();
        let key = format!("{listener}::{method}");
        let mut overrides = app.overrides.borrow_mut();
        if let Some((_, _, prev)) = overrides.get(&key)
            && *prev != rewritten
        {
            drop(overrides);
            self.gap(
                line,
                GapClass::NotYet,
                &format!("listener `{lbase}::{method}()` of more than one event"),
                String::new(),
            );
            return false;
        }
        overrides.insert(key, (file, c.clone(), rewritten));
        true
    }
}
