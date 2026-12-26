//! `->paginate()` and `->simplePaginate()`: the page's models in the variable itself and what the paginator knows besides
//! them (the total, the page, the size, the path, the query) in a second one, as JSON
//! (`page.rs` / `page.go` read it). What the paginator hasn't here is a gap: the variable's type is
//! [`Ty::Page`], which no other rule takes (laravel-framework 12.78 and 13.46,
//! `Pagination/LengthAwarePaginator.php`, `Database/Eloquent/Builder.php`).

use super::app::{AppE, QEnd};
use super::{E, GapClass, S, T, Ty};
use crate::hooks;
use crate::php::{self, Expr, Stmt};

/// The variable an answered paginator is bound to when the handler names none.
const HOISTED: &str = "cognate_paginator";

/// The variable of what the paginator in `$var` knows.
fn state_of(var: &str) -> String {
    format!("cognate_{}_page", crate::names::ident(var))
}

/// The methods that change a paginator and give it back.
const FLUENT: &[&str] = &["withQueryString", "appends", "onEachSide"];

/// A `->paginate(..)` or `->simplePaginate(..)` chain: the call, and the paginator methods after it, in order.
struct Chain<'a> {
    call: &'a Expr,
    after: Vec<(&'a str, &'a [php::Arg])>,
}

fn chain(e: &Expr) -> Option<Chain<'_>> {
    let mut after = Vec::new();
    let mut at = e;
    loop {
        match at {
            Expr::MethodCall { method, .. } | Expr::StaticCall { method, .. }
                if matches!(method.as_str(), "paginate" | "simplePaginate") =>
            {
                after.reverse();
                return Some(Chain { call: at, after });
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if FLUENT.contains(&method.as_str()) => {
                after.push((method.as_str(), args.as_slice()));
                at = object;
            }
            _ => return None,
        }
    }
}

/// The statement that answers a paginator it builds itself (`return Post::paginate();`,
/// `response()->json(..)`, a view's data), with the paginator in a variable before it.
pub(super) fn hoist(f: &php::FunctionLike) -> Option<php::FunctionLike> {
    let Some(Stmt::Return(line, Some(e))) = f.body.last() else {
        return None;
    };
    let mut whole = 0;
    let mut calls = 0;
    let mut found = None;
    php::visit_expr(e, &mut |x| match x {
        Expr::Closure(_) => calls = 2,
        x => {
            if let Some(c) = chain(x) {
                if std::ptr::eq(c.call, x) {
                    calls += 1;
                }
                if c.after.len() >= whole {
                    whole = c.after.len();
                    found = Some(x.clone());
                }
            }
        }
    });
    let value = found.filter(|_| calls == 1)?;
    let mut out = f.clone();
    let Some(Stmt::Return(_, Some(e))) = out.body.last_mut() else {
        return None;
    };
    let mut done = false;
    php::rewrite_expr(e, &mut |x| {
        if !done && *x == value {
            *x = Expr::Var(HOISTED.to_owned());
            done = true;
        }
    });
    if !done {
        return None;
    }
    let at = out.body.len() - 1;
    out.body.insert(
        at,
        Stmt::Expr(
            *line,
            Expr::Assign {
                op: php::AssignOp::Assign,
                target: Box::new(Expr::Var(HOISTED.to_owned())),
                value: Box::new(value),
            },
        ),
    );
    Some(out)
}

/// Whether an answer is a view: its data are values the view reads, not JSON.
pub(super) fn is_view(e: &Expr) -> bool {
    match e {
        Expr::Call(name, _) => name == "view",
        Expr::StaticCall { class, .. } => class.ends_with("\\View") || class == "View",
        Expr::MethodCall { object, method, .. } => method == "view" || is_view(object),
        _ => false,
    }
}

/// `$query->paginate(..)` as the same query ended with `$end()`.
fn ended(call: &Expr, end: &str) -> Expr {
    match call {
        Expr::MethodCall { object, .. } => Expr::MethodCall {
            object: object.clone(),
            method: end.to_owned(),
            args: Vec::new(),
            nullsafe: false,
        },
        Expr::StaticCall { class, .. } => Expr::MethodCall {
            object: Box::new(Expr::StaticCall {
                class: class.clone(),
                method: "query".to_owned(),
                args: Vec::new(),
            }),
            method: end.to_owned(),
            args: Vec::new(),
            nullsafe: false,
        },
        e => e.clone(),
    }
}

/// `page_view` of a paginator's parts, `items` being its models as the view reads them.
pub(super) fn view_value(state: E, items: E, rows: E) -> E {
    E::App(Box::new(AppE::Php {
        op: "page_view",
        args: vec![state, items, rows],
    }))
}

impl T<'_, '_> {
    fn page_gap<X>(&mut self, line: u32, construct: &str, evidence: String) -> Option<X> {
        self.gap(line, GapClass::NotYet, construct, evidence);
        None
    }

    /// `$x = <query>->paginate(..);`. `None` when the statement isn't one.
    pub(super) fn page_stmt(&mut self, line: u32, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(
            _,
            Expr::Assign {
                op: php::AssignOp::Assign,
                target,
                value,
            },
        ) = s
        else {
            return None;
        };
        let Expr::Var(name) = &**target else {
            return None;
        };
        let chain = chain(value)?;
        Some(self.page(line, name, &chain))
    }

    fn page(&mut self, line: u32, name: &str, chain: &Chain<'_>) -> Option<Vec<S>> {
        let state = state_of(name);
        if self.vars.contains_key(name) || self.vars.contains_key(&state) {
            return self.page_gap(
                line,
                "a paginator in a variable that already has a value",
                format!("`${name}`"),
            );
        }
        let (args, simple) = match chain.call {
            Expr::MethodCall { args, method, .. } | Expr::StaticCall { args, method, .. } => {
                (args.as_slice(), method == "simplePaginate")
            }
            _ => return None,
        };
        let per_page = match args {
            [] => E::Int(0),
            [a] if a.name.is_none() && !a.spread => match self.expr(line, &a.value)? {
                (v, Ty::Int) => v,
                (_, ty) => {
                    return self.page_gap(
                        line,
                        "paginate() with a size that isn't an int",
                        format!("{ty:?}"),
                    );
                }
            },
            _ => {
                return self.page_gap(
                    line,
                    "paginate() with columns, a page name, a page or a total",
                    String::new(),
                );
            }
        };
        let (count, _) = self.expr(line, &ended(chain.call, "count"))?;
        let (rows, ty) = self.expr(line, &ended(chain.call, "get"))?;
        let (E::App(mut count), E::App(mut rows), Ty::Models(model)) = (count, rows, ty) else {
            return self.page_gap(
                line,
                "paginate() on something other than a query",
                String::new(),
            );
        };
        let (AppE::Query(total), AppE::Query(page)) = (&mut *count, &mut *rows) else {
            return self.page_gap(
                line,
                "paginate() on something other than a query",
                String::new(),
            );
        };
        if total.end != QEnd::Count
            || page.end != QEnd::Get
            || page.limit.is_some()
            || page.lock.is_some()
        {
            return self.page_gap(
                line,
                "paginate() on a limited or locked query",
                String::new(),
            );
        }
        // `$perPage ?: $model->getPerPage()`.
        let class = page.class.clone();
        if let Some((file, parsed)) = self.ctx.app.and_then(|a| a.facts.class(&class))
            && parsed.class(&class).is_some_and(|c| {
                !c.extends
                    .as_deref()
                    .is_some_and(|b| b.starts_with("Illuminate\\"))
                    || c.properties.iter().any(|p| p.name == "perPage")
                    || c.method("getPerPage").is_some()
            })
        {
            return self.page_gap(
                line,
                "paginate() on a model whose page size may be its own",
                format!("`{class}` in {file}"),
            );
        }
        // Neither `null` nor zero.
        if !matches!(per_page, E::Int(1..))
            && let Some(app) = self.ctx.app
            && let Some(why) = [
                hooks::Member::Method("getPerPage"),
                hooks::Member::Property("perPage"),
            ]
            .into_iter()
            .find_map(|m| hooks::find(app.facts, &class, m, hooks::MODEL).elsewhere(m))
        {
            return self.page_gap(
                line,
                "paginate() on a model whose page size may be its own",
                why,
            );
        }
        // `getCountForPagination()` leaves the order out.
        total.order.clear();
        total.with.clear();
        total.with_rust.clear();
        let known = E::Var(state.clone(), Ty::Json);
        page.end = QEnd::Page(Box::new(known), simple);

        let mut sides = 3;
        let mut query = false;
        for (method, args) in &chain.after {
            match (*method, *args) {
                ("withQueryString", []) => query = true,
                ("onEachSide", [a]) if a.plain() && matches!(a.value, Expr::Int(0..=1000)) => {
                    if let Expr::Int(n) = a.value {
                        sides = n;
                    }
                }
                _ => {
                    return self.page_gap(
                        line,
                        &format!("->{method}() of this kind on a paginator"),
                        String::new(),
                    );
                }
            }
        }
        let previous = self.page_label(line, "previous", "&laquo; Previous")?;
        let next = self.page_label(line, "next", "Next &raquo;")?;
        self.needs_request = true;
        self.ctx.app?.pages.set(true);
        let value = E::App(Box::new(AppE::PageState {
            total: Box::new(if simple { E::Int(-1) } else { E::App(count) }),
            per_page: Box::new(per_page),
            sides,
            query,
            previous: Box::new(previous),
            next: Box::new(next),
        }));
        let rows = E::App(rows);
        self.assigned(name, &rows);
        self.uncounted.remove(name);
        if simple {
            self.uncounted.insert(name.to_owned());
        }
        self.vars.insert(name.to_owned(), Ty::Page(model));
        self.vars.insert(state.clone(), Ty::Json);
        Some(vec![
            S::Let {
                name: state,
                value,
                mutable: simple,
            },
            S::Let {
                name: name.to_owned(),
                value: rows,
                mutable: false,
            },
        ])
    }

    /// `__('pagination.previous')`: the app's own line when it may have one, else Laravel's, which
    /// every locale falls back to.
    fn page_label(&mut self, line: u32, key: &str, english: &str) -> Option<E> {
        let app = self.ctx.app?;
        let facts = app.facts;
        let framework = facts.app_dir.join(crate::lang::FRAMEWORK_LANG).is_dir();
        let own = ["lang", "resources/lang"].iter().any(|dir| {
            std::fs::read_dir(facts.app_dir.join(dir)).is_ok_and(|entries| {
                entries.flatten().any(|entry| {
                    let path = entry.path();
                    path.join("pagination.php").is_file()
                        || path.extension().is_some_and(|x| x == "json")
                            && std::fs::read_to_string(&path)
                                .is_ok_and(|text| text.contains("pagination."))
                })
            })
        });
        if framework {
            let key = Expr::Str(format!("pagination.{key}"));
            let arg = php::Arg {
                name: None,
                value: key,
                spread: false,
            };
            let (v, ty) = self.trans(line, "__", &[arg])?;
            return (ty == Ty::Str).then_some(v);
        }
        let fallback = self.ctx.lang.map(|l| l.fallback.default.as_str());
        if own || !matches!(fallback, None | Some("en")) {
            return self.page_gap(
                line,
                "a paginator's links in the app's own words",
                "vendor/ isn't there to read Laravel's lines from".to_owned(),
            );
        }
        Some(E::Str(english.to_owned()))
    }

    /// The paginator in `$var`: what it knows, and its models.
    pub(super) fn page_parts(&self, var: &str) -> Option<(E, E, String)> {
        let Some(Ty::Page(model)) = self.vars.get(var) else {
            return None;
        };
        Some((
            E::Var(state_of(var), Ty::Json),
            E::Var(crate::names::ident(var), Ty::Models(model.clone())),
            model.clone(),
        ))
    }

    /// A paginator's own JSON (`LengthAwarePaginator::toArray()`), where the answer shows it.
    pub(super) fn page_json(&self, v: &E) -> Option<E> {
        let E::Var(name, Ty::Page(model)) = v else {
            return None;
        };
        if !self.shows_pages {
            self.json_extras.borrow_mut().push((
                "a paginator used as a value",
                "only its JSON in an answer is translated".to_owned(),
            ));
        }
        Some(self.page_value("page_array", name, model))
    }

    /// What a view has of the paginator in `$name`: `items` with what the paginator knows
    /// (`page_view` in page.rs and `PageView` in page.go).
    ///
    /// Here its parts: what it knows, its models and their type.
    pub(super) fn page_view(&self, v: &E) -> Option<(E, E, String)> {
        let E::Var(name, Ty::Page(model)) = v else {
            return None;
        };
        Some((
            E::Var(state_of(name), Ty::Json),
            E::Var(name.to_owned(), Ty::Models(model.to_owned())),
            model.to_owned(),
        ))
    }

    fn page_value(&self, op: &'static str, name: &str, model: &str) -> E {
        let ty = Ty::Models(model.to_owned());
        let rows = self.json(E::Var(name.to_owned(), ty.clone()), &ty);
        E::App(Box::new(AppE::Php {
            op,
            args: vec![
                E::Var(state_of(name), Ty::Json),
                rows,
                E::Var(name.to_owned(), ty),
            ],
        }))
    }
}
