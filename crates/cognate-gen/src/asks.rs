//! What a route the app answers asks of the request's input, for the look at the request before
//! the route's code runs (docs/generate.md, "Routes left to PHP").
//!
//! The generated code stops at a value only PHP can judge: a list where it reads text, a date only
//! PHP's validator reads. With PHP connected the app reads the request the same way first, on a
//! copy, and gives PHP the requests the code would stop at. That works for a route whose code asks
//! for what [`Asks`] holds. Any other one that reads its input is PHP's.

use std::collections::{BTreeMap, BTreeSet};

use crate::body::walk::{Visit, each_call, each_call_in_stmts};
use crate::body::{Absent, AppE, AppS, E, HParam, InputRead, S, Ty};
use crate::ir::{App, Input, PhpRule};
use crate::late;
use crate::sifted::{Probe, Sift};

/// What a route's code asks of the request's input.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Asks {
    /// `$request->query('key')` read as text.
    pub queries: BTreeSet<String>,
    /// `$request->input('key')` read as text.
    pub texts: BTreeSet<String>,
    /// `$request->input('key')` as PHP has it.
    pub values: BTreeSet<String>,
    /// `$request->all()`.
    pub all: bool,
    /// `$request->validate([...])`.
    pub validated: Option<Asked>,
    /// `->paginate()`: the page's size, and whether the links carry the query.
    pub pages: BTreeSet<(Size, bool)>,
    /// The values its operations stop at.
    pub probes: BTreeSet<Probe>,
    /// Why they would stop there.
    pub settled: BTreeSet<String>,
}

/// The size of a page.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Size {
    Fixed(i64),
    /// `$request->integer('key', $default)`.
    Sent {
        key: String,
        default: i64,
    },
}

/// A validated input.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub module: String,
    pub name: String,
    /// How many values its `unique` rules leave out.
    pub ignored: usize,
    /// The reads of its fields that take one type alone.
    pub reads: Vec<AskedField>,
}

/// A read of a validated field (`E::InputField`).
#[derive(Debug, Clone, PartialEq)]
pub struct AskedField {
    pub key: String,
    pub ty: Ty,
    pub read: InputRead,
    pub or_null: bool,
}

struct Walk<'a> {
    app: &'a App,
    asks: Asks,
    reads: Vec<AskedField>,
    /// The app's functions walked.
    open: BTreeSet<String>,
    refused: Option<String>,
}

/// What each translated route asks, by `connector::route_id`, or why the look at the request can't
/// tell what its code stops at.
pub fn of(app: &App) -> BTreeMap<String, Result<Asks, String>> {
    let mut out = BTreeMap::new();
    late::visit_routes(app, |id, module, function, r, _| {
        let Some((_, t)) = late::translated_handler(app, module, function) else {
            return;
        };
        let mut walk = Walk {
            app,
            asks: Asks::default(),
            reads: Vec::new(),
            open: BTreeSet::new(),
            refused: None,
        };
        for m in late::translated_middleware(app, r) {
            walk.stmts(m.body.as_deref().unwrap_or_default());
        }
        for p in &t.params {
            match p {
                HParam::Valid { input, module, .. } => walk.validated(module, input, &[]),
                HParam::Params(params) => {
                    for (_, _, absent) in params {
                        if let Absent::NotHere(why) = absent {
                            walk.refuse(why);
                        }
                    }
                }
                _ => {}
            }
        }
        walk.stmts(&t.stmts);
        // The input is valid after the models are bound, or where the body validates it.
        let given = t.params.iter().any(|p| matches!(p, HParam::Valid { .. }));
        let valid = if given {
            Some(t.bindings())
        } else {
            t.stmts.iter().position(validates).map(|at| at + 1)
        };
        let sift = Sift::new(app.driver, &id, &t.params, &t.stmts);
        (walk.asks.probes, walk.asks.settled) =
            sift.probes(&t.stmts, valid, app.php_versions.minors.len() == 1);
        out.insert(id, walk.done());
    });
    out
}

/// Whether the body goes on after `s` only with a valid input.
fn validates(s: &S) -> bool {
    let value = match s {
        S::Let { value, .. } | S::Expr(value) => value,
        _ => return false,
    };
    matches!(value, E::App(a) if matches!(**a, AppE::Validated { .. } | AppE::ValidatedJson { .. }))
}

/// The size `e` gives a page.
fn size(e: &E) -> Option<Size> {
    match e {
        E::Int(size) => Some(Size::Fixed(*size)),
        E::App(a) => match &**a {
            AppE::Php {
                op: "input_integer",
                args,
            } => match args.as_slice() {
                [E::App(read), E::Int(default)] => match &**read {
                    AppE::InputValue(key) => Some(Size::Sent {
                        key: key.clone(),
                        default: *default,
                    }),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// Whether the value a `unique` rule leaves out is an integer's text.
fn whole(e: &E) -> bool {
    let (mut int, mut other) = (false, false);
    each_call(e, &mut |v| {
        if let Visit::Expr(E::Field(_, _, ty) | E::Var(_, ty)) = v {
            match ty {
                Ty::Int => int = true,
                Ty::Model(_) => {}
                _ => other = true,
            }
        }
    });
    int && !other
}

fn query_key(e: &E) -> Option<&str> {
    match e {
        E::App(a) => match &**a {
            AppE::QueryParam(key) => Some(key),
            _ => None,
        },
        _ => None,
    }
}

impl Walk<'_> {
    fn refuse(&mut self, why: &str) {
        if self.refused.is_none() {
            self.refused = Some(why.to_owned());
        }
    }

    fn stmts(&mut self, stmts: &[S]) {
        let mut calls = Vec::new();
        // `query_cast` reads a list too, and `filter_bool` any value: what they hold is met right
        // after them.
        let mut cast: Option<String> = None;
        let mut scalar: Option<String> = None;
        each_call_in_stmts(stmts, &mut |v| match v {
            Visit::Call { function, .. } => calls.push(function.to_owned()),
            Visit::Stmt(S::App(a)) => {
                if matches!(&**a, AppS::MergeInput(_)) {
                    self.refuse("`$request->merge()`, after which the code reads another input");
                }
            }
            Visit::Read(E::InputField(_, key, ty, read, or_null)) => {
                let field = AskedField {
                    key: key.clone(),
                    ty: ty.clone(),
                    read: *read,
                    or_null: *or_null,
                };
                if !self.reads.contains(&field) {
                    self.reads.push(field);
                }
            }
            Visit::Expr(E::Input(key)) => {
                if scalar.take().is_some_and(|k| k == *key) {
                    self.asks.values.insert(key.clone());
                } else {
                    self.asks.texts.insert(key.clone());
                }
            }
            Visit::Expr(E::App(a)) => match &**a {
                AppE::QueryParam(key) => {
                    if cast.take().is_none_or(|k| k != *key) {
                        self.asks.queries.insert(key.clone());
                    }
                }
                AppE::InputValue(key) => {
                    self.asks.values.insert(key.clone());
                }
                AppE::Php { op, args } => match (*op, args.as_slice()) {
                    ("query_cast", [read, ..]) => cast = query_key(read).map(str::to_owned),
                    ("filter_bool", [E::Input(key)]) => scalar = Some(key.clone()),
                    ("request_all", _) => self.asks.all = true,
                    _ => {}
                },
                AppE::PageState {
                    per_page, query, ..
                } => match size(per_page) {
                    Some(size) => {
                        self.asks.pages.insert((size, *query));
                    }
                    None => self.refuse("a page whose size the code computes"),
                },
                AppE::Validated { path, ignored } | AppE::ValidatedJson { path, ignored, .. } => {
                    let mut names = path.rsplit("::");
                    let name = names.next().unwrap_or_default();
                    let module = names.next().unwrap_or_default();
                    self.validated(module, name, ignored);
                }
                _ => {}
            },
            _ => {}
        });
        let app = self.app;
        for name in calls {
            if let Some(f) = app.app_fns.iter().find(|f| f.rust == name)
                && self.open.insert(name)
                && let Ok(body) = &f.body
            {
                self.stmts(body);
            }
        }
    }

    fn validated(&mut self, module: &str, name: &str, ignored: &[E]) {
        let app = self.app;
        let found: Option<&Input> = app
            .inputs
            .iter()
            .filter(|m| m.module == module)
            .flat_map(|m| &m.inputs)
            .find(|i| i.name == name);
        let Some(input) = found else {
            self.refuse("a validated input whose rules aren't known");
            return;
        };
        if let Some(why) = &input.rules.unread {
            self.refuse(why);
        }
        let asks_password = input.rules.fields.iter().flat_map(|f| &f.rules).any(|r| {
            let (PhpRule::Text(rule) | PhpRule::Ignoring { rule, .. }) = r else {
                return false;
            };
            rule.starts_with("current_password")
        });
        if asks_password {
            self.refuse("the rule `current_password`, which checks a stored hash");
        }
        if !ignored.iter().all(whole) {
            self.refuse("a `unique` rule that leaves out a row by a text");
        }
        match &self.asks.validated {
            Some(known) if known.module == module && known.name == name => {}
            Some(_) => self.refuse("more than one `validate()`"),
            None => {
                self.asks.validated = Some(Asked {
                    module: module.to_owned(),
                    name: name.to_owned(),
                    ignored: ignored.len(),
                    reads: Vec::new(),
                });
            }
        }
    }

    fn done(mut self) -> Result<Asks, String> {
        if let Some(why) = self.refused {
            return Err(why);
        }
        // PHP's value as it is stops for a file alone, and a form with one is PHP's anyway.
        self.reads
            .retain(|r| r.read != InputRead::Raw && r.ty != Ty::Json);
        match &mut self.asks.validated {
            Some(asked) => asked.reads = self.reads,
            None if !self.reads.is_empty() => {
                return Err("a validated value of an input the code was given".to_owned());
            }
            None => {}
        }
        Ok(self.asks)
    }
}
