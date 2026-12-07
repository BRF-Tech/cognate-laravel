//! The review list (`cognate/review.json`, the report's `review`): every question the generator
//! can't answer from the code, with what it found.
//!
//! The generator's flow for anything it must not guess: **prove → generate; can't prove → a
//! review entry → a human approves it, or the code owner changes the PHP so the generator can
//! prove it.** Each entry has:
//!
//! - `found`: what the generator read, each with `file:line`, and `why` it isn't a proof;
//! - `proposed`: the decision a human may approve, in the `cognate.decisions/1` format (the file's
//!   `decisions` object can be given to `--decisions` as it is, once approved);
//! - `owner_fix`: what to change in the PHP so the next run proves it by itself.
//!
//! Until one of the two happens the generated code keeps its fail-closed form (an input's
//! `authorize` returns `false`), and the question stays in `needs_decision`. Every
//! `needs_decision` the generator writes goes through here; today they are the inputs whose
//! authorization isn't derivable (`derive.rs`).

use std::collections::{BTreeMap, BTreeSet};

use crate::decisions::{Binds, FORMAT};
use crate::derive::Finding;
use crate::report::{Derived, Review};

/// The `by` of every proposed decision.
pub const BY: &str = "generator proposal (to review)";

/// An input's authorization, proved: every route that reaches it runs an app middleware that
/// authenticates (`derive.rs`).
pub fn derive_input(
    unit: &str,
    on_route: &[(String, Vec<String>)],
    findings: &BTreeMap<String, Finding>,
) -> Option<Derived> {
    if on_route.is_empty() {
        return None;
    }
    let mut chosen = BTreeSet::new();
    for (_, middleware) in on_route {
        let proved: Vec<&String> = middleware
            .iter()
            .filter(|m| matches!(findings.get(*m), Some(Finding::Proved(_))))
            .collect();
        if proved.is_empty() {
            return None;
        }
        chosen.extend(proved.into_iter().cloned());
    }
    let evidence = chosen
        .iter()
        .filter_map(|c| match findings.get(c) {
            Some(Finding::Proved(e)) => Some(e.clone()),
            _ => None,
        })
        .collect();
    Some(Derived {
        unit: unit.to_owned(),
        answer: "middleware".to_owned(),
        middleware: chosen.into_iter().collect(),
        evidence,
    })
}

/// The review entry for an input whose authorization isn't proved (or whose decision went
/// stale).
pub fn authorization_item(
    unit: &str,
    routes: &[String],
    on_route: &[(String, Vec<String>)],
    findings: &BTreeMap<String, Finding>,
    binds: &Binds,
    stale: Option<String>,
) -> Review {
    let mut found = Vec::new();
    let mut fixes = BTreeSet::new();
    let mut with_guards = BTreeSet::new();
    let mut every_route_guarded = !on_route.is_empty();
    for (route, middleware) in on_route {
        if middleware.is_empty() {
            found.push(format!(
                "`{route}` runs no middleware of the app and no `auth`"
            ));
            fixes.insert(format!(
                "Put an authenticating middleware on `{route}`: Laravel's `auth`, or one of the app's that refuses with 401/403 and records the caller."
            ));
            every_route_guarded = false;
            continue;
        }
        let mut guarded_here = false;
        for m in middleware {
            let Some(f) = findings.get(m) else { continue };
            found.push(format!("`{route}`: {}", f.describe()));
            match f {
                Finding::Proved(_) => {
                    guarded_here = true;
                    with_guards.insert(m.clone());
                }
                Finding::NotProved { guards, fix, .. } => {
                    if !guards.is_empty() {
                        guarded_here = true;
                        with_guards.insert(m.clone());
                    }
                    fixes.insert(format!("`{m}`: {fix}"));
                }
            }
        }
        every_route_guarded &= guarded_here;
    }
    let why = match &stale {
        Some(s) => s.clone(),
        None if every_route_guarded => "every route runs a middleware with 401/403 checks, but not every one is proved to authenticate (see `found`)".to_owned(),
        None => "a route reaches the input without a middleware that checks who the caller is".to_owned(),
    };
    // The proposal: the middleware that check (a human confirms they authenticate), or a
    // logged-in user. Never `anyone`.
    let (answer, middleware, note) = if every_route_guarded {
        (
            "middleware",
            with_guards.iter().cloned().collect::<Vec<_>>(),
            "these middleware refuse with 401/403 on the routes that reach the input; approve if they authenticate the caller",
        )
    } else {
        (
            "authenticated",
            Vec::new(),
            "no middleware checks the caller on every route: a logged-in user is the safe default to approve or change",
        )
    };
    let mut binds = binds.clone();
    binds
        .middleware
        .retain(|m| middleware.iter().any(|c| c == &m.class));
    let proposed = serde_json::json!({
        "id": "",
        "unit": unit,
        "answer": answer,
        "middleware": middleware,
        "by": BY,
        "at": "",
        "binds": binds,
        "note": note,
    });
    Review {
        unit: unit.to_owned(),
        kind: "authorization".to_owned(),
        question: format!(
            "Who may submit `{}`? Reached by {}.",
            unit.trim_start_matches("input:"),
            routes.join(", ")
        ),
        found,
        why,
        proposed,
        options: Vec::new(),
        owner_fix: fixes.into_iter().collect(),
    }
}

/// Numbers the proposals and dates them like the facts they come from.
pub fn finish(items: &mut [Review], at: &str) {
    for (i, item) in items.iter_mut().enumerate() {
        if item.proposed.is_null() {
            continue;
        }
        item.proposed["id"] = serde_json::Value::from(format!("R-{}", i + 1));
        item.proposed["at"] = serde_json::Value::from(at);
    }
}

/// `cognate/review.json`: the entries, and their proposals as a decisions file.
pub fn file(items: &[Review]) -> String {
    let decisions: Vec<&serde_json::Value> = items
        .iter()
        .map(|i| &i.proposed)
        .filter(|p| !p.is_null())
        .collect();
    let v = serde_json::json!({
        "format": "cognate.review/1",
        "how": "Each entry is a question the generator can't answer from the code. Either approve its proposal (copy it into a cognate.decisions/1 file, with your name in `by`, and pass that file to --decisions), or change the PHP as `owner_fix` says and generate again. Until then the generated code refuses.",
        "items": items,
        "decisions": { "format": FORMAT, "decisions": decisions },
    });
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}
