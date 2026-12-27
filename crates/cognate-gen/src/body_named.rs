//! What a body does with the models `Model::on($name)` gives it.
//!
//! PHP's model keeps the connection it was read or made on: its `save()`, `delete()`, `refresh()`
//! and relations use that one, not the current one. The generated model is a row and has no
//! connection, so one of those would read or write the current database without a word. Every use
//! of such a model is therefore either known to use no database ([`Uses::value`]) or a gap, before
//! the statement that has it runs. `save()` of a model `firstOrNew()` gave is written where the
//! find looked (`DraftSave::connection`).
//!
//! The variables are the body's, whatever the order of its statements: a name that holds such a
//! model anywhere does everywhere.

use std::collections::{BTreeMap, BTreeSet};

use super::app::column_of;
use super::{Ctx, Mode, T};
use crate::models::OwnConnection;
use crate::php::{Arg, AssignOp, BinOp, Expr, FunctionLike, Stmt, UnOp};
use crate::report::GapClass;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A query that hasn't run.
    Builder,
    One,
    /// A collection or a page.
    Many,
}

#[derive(Debug, Clone, PartialEq)]
struct Held {
    kind: Kind,
    /// The model's class; empty where it isn't known.
    class: String,
}

/// The variables of a body that hold what a query on a named connection gave.
#[derive(Debug, Clone, Default)]
pub(super) struct Named {
    vars: BTreeMap<String, Held>,
    /// The ones `firstOrNew()` may have given.
    drafts: BTreeSet<String>,
}

/// The builder's methods that run it and give one model, and several.
const ONE: &[&str] = &[
    "create",
    "createOrFirst",
    "find",
    "findOr",
    "findOrFail",
    "findOrNew",
    "first",
    "firstOr",
    "firstOrCreate",
    "firstOrFail",
    "firstOrNew",
    "firstWhere",
    "forceCreate",
    "make",
    "sole",
    "updateOrCreate",
];
const MANY: &[&str] = &[
    "all",
    "cursor",
    "cursorPaginate",
    "findMany",
    "get",
    "lazy",
    "paginate",
    "simplePaginate",
];
/// The ones that run it and give no model.
const VALUES: &[&str] = &[
    "avg",
    "count",
    "decrement",
    "delete",
    "doesntExist",
    "exists",
    "forceDelete",
    "increment",
    "insert",
    "max",
    "min",
    "pluck",
    "sum",
    "update",
    "upsert",
    "value",
];

/// A model's methods that use no database: the ones that give the model, and the others.
const SAME_ONE: &[&str] = &["fill", "forceFill", "makeHidden", "makeVisible"];
const OF_ONE: &[&str] = &[
    "attributesToArray",
    "getKey",
    "isClean",
    "isDirty",
    "toArray",
    "toJson",
    "trashed",
    "wasChanged",
];
/// A collection's (a page's): the ones that give the same models, one of them, and neither.
const SAME_MANY: &[&str] = &[
    "all",
    "collect",
    "each",
    "filter",
    "getCollection",
    "items",
    "keyBy",
    "makeHidden",
    "makeVisible",
    "reject",
    "reverse",
    "skip",
    "slice",
    "sortBy",
    "sortByDesc",
    "take",
    "unique",
    "values",
    "where",
];
const ONE_OF_MANY: &[&str] = &["first", "firstWhere", "last"];
const OF_MANY: &[&str] = &[
    "avg",
    "count",
    "currentPage",
    "every",
    "flatMap",
    "hasMorePages",
    "implode",
    "isEmpty",
    "isNotEmpty",
    "lastPage",
    "map",
    "mapWithKeys",
    "max",
    "min",
    "perPage",
    "pluck",
    "some",
    "sum",
    "toArray",
    "toJson",
    "total",
];

/// The functions that only ask whether their first argument is there.
const ASKS: &[&str] = &[
    "abort_if",
    "abort_unless",
    "blank",
    "count",
    "filled",
    "is_null",
];

/// The variables of `body` that hold models a query on a named connection gives.
pub(super) fn of(ctx: &Ctx<'_>, body: &[Stmt]) -> Named {
    let mut named = Named::default();
    let mut asked = false;
    for s in body {
        crate::php::visit_stmt(s, &mut |e| asked |= source(ctx, e).is_some());
    }
    if !asked {
        return named;
    }
    loop {
        let before = (named.vars.clone(), named.drafts.clone());
        for s in body {
            named.holds(ctx, s);
        }
        if before == (named.vars.clone(), named.drafts.clone()) {
            return named;
        }
    }
}

/// `Model::on(..)`: the model's class. Not one whose `getConnectionName()` answers whatever `on()`
/// is given (`ir::Model::pinned`).
fn source(ctx: &Ctx<'_>, e: &Expr) -> Option<String> {
    let Expr::StaticCall { class, method, .. } = e else {
        return None;
    };
    if method != "on" {
        return None;
    }
    let Some(app) = ctx.app else {
        return Some(String::new());
    };
    match crate::models::own_connection(app.facts, class) {
        Some(OwnConnection::Method(_) | OwnConnection::Unread(_)) => None,
        _ if ctx.structs.contains_key(class) => Some(class.clone()),
        _ => Some(String::new()),
    }
}

impl Named {
    fn bind(&mut self, name: &str, held: Held) {
        match self.vars.get_mut(name) {
            None => {
                self.vars.insert(name.to_owned(), held);
            }
            // Two models, or a model and a query: nothing is known of either.
            Some(h) if *h != held => h.class.clear(),
            Some(_) => {}
        }
    }

    /// The variables a statement gives such models to.
    fn holds(&mut self, ctx: &Ctx<'_>, s: &Stmt) {
        if let Stmt::Foreach {
            subject,
            value: Expr::Var(name),
            ..
        } = s
            && let Some(h) = self.held(ctx, subject)
        {
            let class = h.class;
            self.bind(
                name,
                Held {
                    kind: Kind::One,
                    class,
                },
            );
        }
        for inner in blocks(s) {
            for s in inner {
                self.holds(ctx, s);
            }
        }
        let mut found = Vec::new();
        let mut closures: Vec<&FunctionLike> = Vec::new();
        crate::php::visit_stmt(s, &mut |e| match e {
            Expr::Assign { target, value, .. } => {
                if let Expr::Var(name) = &**target
                    && let Some(h) = self.held(ctx, value)
                {
                    found.push((name.clone(), h, self.drafted(value)));
                }
            }
            Expr::MethodCall { object, args, .. } => {
                if let Some(h) = self.held(ctx, object)
                    && h.kind != Kind::Builder
                {
                    for a in args {
                        if let Expr::Closure(f) = &a.value
                            && let Some(p) = f.params.first()
                        {
                            let held = Held {
                                kind: Kind::One,
                                class: h.class.clone(),
                            };
                            found.push((p.name.clone(), held, false));
                        }
                    }
                }
            }
            _ => {}
        });
        each_closure(s, &mut closures);
        for (name, held, draft) in found {
            self.bind(&name, held);
            if draft {
                self.drafts.insert(name);
            }
        }
        for f in closures {
            for s in &f.body {
                self.holds(ctx, s);
            }
        }
    }

    fn drafted(&self, e: &Expr) -> bool {
        match e {
            Expr::MethodCall { method, .. } => method == "firstOrNew",
            Expr::Var(v) => self.drafts.contains(v),
            _ => false,
        }
    }

    /// What an expression gives, where it is of a named connection.
    fn held(&self, ctx: &Ctx<'_>, e: &Expr) -> Option<Held> {
        match e {
            Expr::Var(v) => self.vars.get(v).cloned(),
            Expr::StaticCall { .. } => Some(Held {
                kind: Kind::Builder,
                class: source(ctx, e)?,
            }),
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => {
                let of = self.held(ctx, object)?;
                let m = method.as_str();
                let kind = match of.kind {
                    Kind::Builder if ONE.contains(&m) => Kind::One,
                    Kind::Builder if MANY.contains(&m) => Kind::Many,
                    Kind::Builder if VALUES.contains(&m) => return None,
                    Kind::Builder => Kind::Builder,
                    Kind::One if SAME_ONE.contains(&m) => Kind::One,
                    Kind::Many if SAME_MANY.contains(&m) => Kind::Many,
                    Kind::Many if ONE_OF_MANY.contains(&m) => Kind::One,
                    // `map(fn ($m) => $m)` gives the models again.
                    Kind::Many if self.gives(ctx, args) => Kind::Many,
                    _ => return None,
                };
                Some(Held {
                    kind,
                    class: of.class,
                })
            }
            Expr::Assign { value, .. } => self.held(ctx, value),
            Expr::Binary(BinOp::Coalesce, a, b) => self.held(ctx, a).or_else(|| self.held(ctx, b)),
            Expr::Ternary {
                cond,
                then,
                otherwise,
            } => (self.held(ctx, then.as_deref().unwrap_or(cond)))
                .or_else(|| self.held(ctx, otherwise)),
            Expr::Match { arms, .. } => arms.iter().find_map(|a| self.held(ctx, &a.value)),
            _ => None,
        }
    }

    /// Whether a closure among the arguments may return one of the models.
    fn gives(&self, ctx: &Ctx<'_>, args: &[Arg]) -> bool {
        args.iter().any(|a| {
            let Expr::Closure(f) = &a.value else {
                return false;
            };
            let mut gives = false;
            each_return(&f.body, &mut |e| gives |= self.held(ctx, e).is_some());
            gives
        })
    }
}

fn blocks(s: &Stmt) -> Vec<&[Stmt]> {
    match s {
        Stmt::If {
            branches,
            otherwise,
            ..
        } => branches
            .iter()
            .map(|(_, b)| b.as_slice())
            .chain(otherwise.as_deref())
            .collect(),
        Stmt::Foreach { body, .. } | Stmt::While { body, .. } => vec![body.as_slice()],
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => std::iter::once(body.as_slice())
            .chain(catches.iter().map(|c| c.body.as_slice()))
            .chain(finally.as_deref())
            .collect(),
        _ => Vec::new(),
    }
}

fn each_return<'a>(body: &'a [Stmt], f: &mut dyn FnMut(&'a Expr)) {
    for s in body {
        if let Stmt::Return(_, Some(e)) = s {
            f(e);
        }
        for inner in blocks(s) {
            each_return(inner, f);
        }
    }
}

/// The closures of a statement's own expressions, not the ones inside them.
fn each_closure<'a>(s: &'a Stmt, out: &mut Vec<&'a FunctionLike>) {
    fn walk<'a>(e: &'a Expr, out: &mut Vec<&'a FunctionLike>) {
        if let Expr::Closure(f) = e {
            out.push(f);
            return;
        }
        crate::php::for_each_child(e, &mut |c| walk(c, out));
    }
    for e in own_exprs(s) {
        walk(e, out);
    }
}

/// A statement's expressions, without the ones of the statements in it.
fn own_exprs(s: &Stmt) -> Vec<&Expr> {
    match s {
        Stmt::Expr(_, e) | Stmt::Return(_, Some(e)) | Stmt::While { cond: e, .. } => vec![e],
        Stmt::If { branches, .. } => branches.iter().map(|(c, _)| c).collect(),
        Stmt::Foreach { subject, .. } => vec![subject],
        Stmt::Echo(_, list) | Stmt::Unset(_, list) => list.iter().collect(),
        _ => Vec::new(),
    }
}

/// The uses of the models in one statement.
struct Uses<'c, 'a> {
    ctx: &'c Ctx<'a>,
    named: &'c Named,
    refused: Vec<String>,
}

impl Uses<'_, '_> {
    fn refuse(&mut self, e: &Expr, what: &str) {
        let name = match e {
            Expr::Var(v) => format!("${v}"),
            _ => match self.named.held(self.ctx, e) {
                Some(h) if !h.class.is_empty() => crate::names::basename(&h.class).to_owned(),
                _ => "a model".to_owned(),
            },
        };
        let text = format!("`{name}{what}`");
        if !self.refused.contains(&text) {
            self.refused.push(text);
        }
    }

    fn is_column(&self, class: &str, name: &str) -> bool {
        let model = (self.ctx.structs.get(class)).and_then(|m| self.ctx.app?.model(m));
        model.is_some_and(|m| m.fields.iter().any(|f| column_of(f) == name))
    }

    fn stmt(&mut self, s: &Stmt, returns: Returns) {
        match s {
            // A model `firstOrNew()` gave, saved for the first time: `draft_save`. Of any other
            // one the statement's own turn says it (`keeps_connections`).
            Stmt::Expr(
                _,
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    ..
                },
            ) if args.is_empty()
                && matches!(method.as_str(), "save" | "saveQuietly")
                && matches!(&**object, Expr::Var(v) if self.named.drafts.contains(v)) => {}
            Stmt::Expr(_, e) => self.value(e, true),
            Stmt::Return(_, Some(e)) => match returns {
                Returns::Response => self.shown(e),
                Returns::Given => self.value(e, true),
                Returns::Lost => self.value(e, false),
            },
            _ => {
                for e in own_exprs(s) {
                    self.value(e, true);
                }
            }
        }
        for inner in blocks(s) {
            for s in inner {
                self.stmt(s, returns);
            }
        }
    }

    /// A value the response shows: the models' columns and the relations their query loaded.
    fn shown(&mut self, e: &Expr) {
        match e {
            Expr::Array(items) => {
                for i in items {
                    if let Some(k) = &i.key {
                        self.value(k, false);
                    }
                    if i.spread {
                        self.value(&i.value, false);
                    } else {
                        self.shown(&i.value);
                    }
                }
            }
            _ => self.value(e, true),
        }
    }

    /// An expression, `free` where one of the models may stand: nothing there uses a database.
    fn value(&mut self, e: &Expr, free: bool) {
        let held = self.named.held(self.ctx, e);
        if !free && held.is_some() {
            self.refuse(e, " passed on");
        }
        match e {
            Expr::Prop { object, name, .. } => {
                if let Some(h) = self.named.held(self.ctx, object) {
                    let plain = h.kind == Kind::One
                        && (matches!(name.as_str(), "exists" | "wasRecentlyCreated")
                            || self.is_column(&h.class, name));
                    if !plain {
                        self.refuse(object, &format!("->{name}"));
                    }
                }
                self.value(object, true);
            }
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => self.call(object, method, args),
            Expr::Assign { op, target, value } => {
                let into = matches!(&**target, Expr::Var(_))
                    && matches!(op, AssignOp::Assign | AssignOp::Coalesce);
                self.value(target, true);
                self.value(value, into);
            }
            Expr::Ternary {
                cond,
                then,
                otherwise,
            } => {
                self.value(cond, true);
                if let Some(then) = then {
                    self.value(then, free);
                }
                self.value(otherwise, free);
            }
            Expr::Match { subject, arms } => {
                self.value(subject, matches!(&**subject, Expr::Bool(_)));
                for a in arms {
                    for c in a.conditions.iter().flatten() {
                        self.value(c, false);
                    }
                    self.value(&a.value, free);
                }
            }
            Expr::Binary(BinOp::Coalesce, a, b) => {
                self.value(a, free);
                self.value(b, free);
            }
            Expr::Binary(op, a, b) => {
                let null = |x: &Expr| matches!(x, Expr::Null);
                let asks = match op {
                    BinOp::And | BinOp::Or | BinOp::Xor | BinOp::Instanceof => true,
                    BinOp::Eq | BinOp::NotEq | BinOp::Identical | BinOp::NotIdentical => {
                        null(a) || null(b)
                    }
                    _ => false,
                };
                self.value(a, asks);
                self.value(b, asks);
            }
            Expr::Unary(op, x) => self.value(x, matches!(op, UnOp::Not | UnOp::CastBool)),
            Expr::Isset(list) => {
                for x in list {
                    self.value(x, true);
                }
            }
            Expr::Empty(x) => self.value(x, true),
            Expr::Call(name, args) => {
                let asks = ASKS.contains(&name.as_str());
                for (i, a) in args.iter().enumerate() {
                    if name == "compact"
                        && let Expr::Str(v) = &a.value
                        && self.named.vars.contains_key(v)
                    {
                        self.refuse(&Expr::Var(v.clone()), " passed on");
                    }
                    self.value(&a.value, asks && i == 0);
                }
            }
            Expr::Closure(f) => self.closure(f, Returns::Lost),
            _ => {
                let mut children = Vec::new();
                crate::php::for_each_child(e, &mut |c| children.push(c));
                for c in children {
                    self.value(c, false);
                }
            }
        }
    }

    fn closure(&mut self, f: &FunctionLike, returns: Returns) {
        for s in &f.body {
            self.stmt(s, returns);
        }
    }

    fn call(&mut self, object: &Expr, method: &str, args: &[Arg]) {
        let held = self.named.held(self.ctx, object);
        self.value(object, true);
        let json = method == "json"
            && matches!(object, Expr::Call(f, a) if f == "response" && a.is_empty());
        let tenant = method == "initialize"
            && matches!(object, Expr::Call(f, a) if f == "tenancy" && a.is_empty());
        let mut returns = Returns::Lost;
        if let Some(h) = &held {
            // A column's name where the collection asks each model for one: another name may be a
            // relation, which PHP reads then.
            let columns = args.iter().all(|a| match &a.value {
                Expr::Str(c) => self.is_column(&h.class, c),
                _ => true,
            });
            let known = match h.kind {
                Kind::Builder => true,
                Kind::One => SAME_ONE.contains(&method) || OF_ONE.contains(&method),
                Kind::Many => {
                    returns = Returns::Given;
                    (SAME_MANY.contains(&method)
                        || ONE_OF_MANY.contains(&method)
                        || OF_MANY.contains(&method))
                        && (columns || matches!(method, "implode" | "where" | "firstWhere"))
                        && !(matches!(method, "implode" | "where" | "firstWhere")
                            && !matches!(args.first().map(|a| &a.value), Some(Expr::Str(c)) if self.is_column(&h.class, c)))
                }
            };
            if !known {
                self.refuse(object, &format!("->{method}()"));
            }
        }
        for (i, a) in args.iter().enumerate() {
            match &a.value {
                Expr::Closure(f) => self.closure(f, returns),
                v if json && i == 0 => self.shown(v),
                v => self.value(v, tenant),
            }
        }
    }
}

/// Where a `return` goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Returns {
    /// To the client.
    Response,
    /// To a collection of the models, which [`Named::held`] follows.
    Given,
    /// To code that isn't followed.
    Lost,
}

impl T<'_, '_> {
    /// Refuses a statement that uses a model of a named connection where the generated code would
    /// use the current one.
    pub(super) fn keeps_connections(&mut self, s: &Stmt) -> Option<()> {
        if self.named.vars.is_empty() {
            // A query that isn't given to a variable: `Model::on('x')->first()->delete()`.
            let mut asked = false;
            crate::php::visit_stmt(s, &mut |e| asked |= source(self.ctx, e).is_some());
            if !asked {
                return Some(());
            }
        }
        let mut uses = Uses {
            ctx: self.ctx,
            named: &self.named,
            refused: Vec::new(),
        };
        let returns = if self.ctx.mode == Mode::Handler {
            Returns::Response
        } else {
            Returns::Lost
        };
        uses.stmt(s, returns);
        if let Stmt::Expr(_, Expr::MethodCall { object, method, .. }) = s
            && matches!(method.as_str(), "save" | "saveQuietly")
            && let Expr::Var(v) = &**object
            && self.named.drafts.contains(v)
            && !self.drafts.contains_key(v)
        {
            uses.refuse(object, &format!("->{method}()"));
        }
        if uses.refused.is_empty() {
            return Some(());
        }
        let evidence = format!("{}: PHP does it there", uses.refused.join(", "));
        self.gap(
            s.line(),
            GapClass::NotYet,
            "use of a model read on a named connection",
            evidence,
        );
        None
    }
}
