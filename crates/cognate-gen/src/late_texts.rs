//! The texts an app function's parameter may be, where every caller gives one that is known: the
//! name of a setting a function reads with `config($name)`.

use std::collections::BTreeMap;

use super::{Island, bodies};
use crate::body::app::AppE;
use crate::body::walk::{Visit, each_call_in_stmts};
use crate::body::{AppFn, E, S, Ty};
use crate::ir::App;
use crate::service_stops::{Services, Texts};

/// The islands of the app's functions that read a parameter, with its texts.
pub(super) fn of_islands(
    app: &App,
    services: &Services<'_>,
) -> Vec<(Island, BTreeMap<String, Texts>)> {
    let mut out = Vec::new();
    for f in &app.app_fns {
        let body = f.body.as_deref().unwrap_or_default();
        each_call_in_stmts(body, &mut |v| {
            let (binds, island) = match v {
                Visit::Expr(E::Island { binds, value, back }) => {
                    (binds, Island::Value(value.clone(), *back))
                }
                Visit::Stmt(S::Island { binds, muts, block }) => {
                    (binds, Island::Block(block.clone(), muts.clone()))
                }
                _ => return,
            };
            let texts = binds.iter().filter(|b| !b.mutable).filter_map(|b| {
                let texts = value(app, services, Some(f), &b.value, 0)?;
                Some((b.name.clone(), texts))
            });
            out.push((island, texts.collect()));
        });
    }
    // One of a handler, a middleware or a job may be the same as a function's.
    for stmts in bodies(app).into_iter().filter(|b| !of_function(app, b)) {
        for step in crate::body::steps(stmts) {
            if let super::Step::Island(island) = step {
                out.push((island, BTreeMap::new()));
            }
        }
    }
    out
}

fn of_function(app: &App, body: &[S]) -> bool {
    let own = |f: &AppFn| std::ptr::eq(f.body.as_deref().unwrap_or_default(), body);
    !body.is_empty() && app.app_fns.iter().any(own)
}

/// The texts `e` may be in the body of `f`.
fn value(
    app: &App,
    services: &Services<'_>,
    f: Option<&AppFn>,
    e: &E,
    depth: usize,
) -> Option<Texts> {
    match e {
        E::Str(s) => Some(Texts::from([s.clone()])),
        E::Island { value, .. } => services.island_texts(value),
        E::Var(name, Ty::Str) if depth < 8 => {
            let f = f?;
            let at = f.params.iter().position(|p| p.name == *name)?;
            if is_set(f, name) {
                return None;
            }
            let mut all = Some(Texts::new());
            let mut callers: Vec<(Option<&AppFn>, &[S])> = Vec::new();
            for g in &app.app_fns {
                callers.push((Some(g), g.body.as_deref().unwrap_or_default()));
            }
            let others = bodies(app).into_iter().filter(|b| !of_function(app, b));
            callers.extend(others.map(|b| (None, b)));
            for (caller, body) in callers {
                each_call_in_stmts(body, &mut |v| {
                    let Visit::Expr(E::App(a)) = v else {
                        return;
                    };
                    let AppE::Call {
                        function,
                        args,
                        request,
                        ..
                    } = &**a
                    else {
                        return;
                    };
                    if *function != f.rust {
                        return;
                    }
                    let at = at - usize::from(request.is_some_and(|r| r < at));
                    let given = args.get(at);
                    let given = given.and_then(|x| value(app, services, caller, x, depth + 1));
                    all = all.take().zip(given).map(|(mut all, given)| {
                        all.extend(given);
                        all
                    });
                });
            }
            all.filter(|all| !all.is_empty())
        }
        _ => None,
    }
}

/// Whether the body of `f` may give the parameter `name` another value: it names it otherwise
/// than to read it.
fn is_set(f: &AppFn, name: &str) -> bool {
    let body = format!("{:?}", f.body);
    let count = |text: String| body.matches(&text).count();
    count(format!("{name:?}"))
        != count(format!("Var({name:?}")) + count(format!("IslandBind {{ name: {name:?}"))
}
