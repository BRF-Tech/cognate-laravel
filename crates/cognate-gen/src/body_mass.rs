//! Mass assignment from an array the body holds: `Model::create($data)`, `$model->update($data)`
//! with `$data` from `validate()`, with keys added (`$data['k'] = ..`, `array_merge($data, [..])`,
//! `[...$data, 'k' => ..]`) or taken out (`unset($data['k'])`).
//!
//! The keys the array may have are known where it is built: a validated array has the keys of its
//! rules that the request sent, in the rules' order. The write is then the one of a literal array
//! with those keys, where a key the request may leave out is written only when it was sent
//! ([`Sent`]). An array whose keys aren't known answers 501, as before.

use std::collections::BTreeSet;

use super::app::AppE;
use super::login::{ALLOWS, AUTHORIZE};
use super::{Ctx, E, InputRead, S, T, Ty};
use crate::ir;
use crate::names;
use crate::php::{self, ArrayItem, AssignOp, BinOp, Expr, Stmt};
use crate::report::GapClass;

/// A column or field with the condition under which the request gave its value.
pub type Sent = Vec<(String, E)>;

/// The keys that stand after the ones listed when the condition is false: PHP's array gives a key
/// the request left out the last place when the body sets it, and its own place otherwise.
pub type Moved = Vec<(String, Vec<String>, E)>;

// Calls the rules below write into a body's expressions. No PHP function has these names.

/// `sent($data['k'])`: a key the request may leave out, read where it was sent and its column
/// can't be null.
const SENT_CALL: &str = "cognate sent";
/// `has($data, 'k')`: whether the request sent it.
const HAS_CALL: &str = "cognate has";
/// `either($condition, $a, $b)`.
const EITHER_CALL: &str = "cognate either";
/// `changed('k', [..])`: what `update()` sets too when it changes `k`.
const CHANGED_CALL: &str = "cognate changed";
/// `only([..])` and `except([..])` of a validated input's `safe()`: the array, then the keys.
pub(crate) const ONLY: &str = "validated only";
pub(crate) const EXCEPT: &str = "validated except";
/// They read what the body has already.
pub(super) const INTERNAL: [&str; 3] = [SENT_CALL, HAS_CALL, EITHER_CALL];

/// The variable of a key a branch may set, and the one that holds whether the array has it.
const KEY_VAR: &str = "cognate_set_";
const HAS_VAR: &str = "cognate_has_";

/// One key of an array of attributes.
#[derive(Debug, Clone)]
struct Attr {
    key: String,
    value: Expr,
    /// Whether the array has it, when it may not.
    sent: Option<Expr>,
}

#[derive(Debug, Clone, Default)]
struct Attrs {
    keys: Vec<Attr>,
    /// The keys set after they were known, the ones before them and whether they were there.
    moved: Vec<(String, Vec<String>, Expr)>,
}

impl Attrs {
    fn get(&self, key: &str) -> Option<&Attr> {
        self.keys.iter().find(|a| a.key == key)
    }

    /// `$array[$key] = $value`.
    fn put(&mut self, new: Attr) {
        let before: Vec<String> = self.keys.iter().map(|a| a.key.clone()).collect();
        match self.keys.iter_mut().find(|a| a.key == new.key) {
            Some(a) => {
                if let Some(was) = a.sent.clone() {
                    self.moved.push((new.key.clone(), before, was));
                }
                *a = new;
            }
            None => self.keys.push(new),
        }
    }

    fn unset(&mut self, key: &str) {
        self.keys.retain(|a| a.key != key);
        self.moved.retain(|(k, _, _)| k != key);
    }
}

/// A key a branch sets or takes out.
#[derive(Debug, Clone)]
pub struct Cell {
    var: String,
    key: String,
    /// The variables of its value and of whether the array has it.
    value: String,
    has: String,
    /// The value's type (`Ty::Opt`), from the first one it gets.
    ty: Option<Ty>,
}

/// An array of attributes a variable holds.
#[derive(Debug, Clone)]
pub struct Mass {
    attrs: Attrs,
    /// The block that built it.
    scope: u32,
    /// Whether it isn't the array its variable was given any more.
    changed: bool,
}

const WRITES: [&str; 8] = [
    "create",
    "createQuietly",
    "fill",
    "forceCreate",
    "forceFill",
    "update",
    "updateQuietly",
    "make",
];

/// Methods of a model that show what it holds; its other ones write it, load a relation or start a
/// query.
const SHOWS: [&str; 14] = [
    "append",
    "attributesToArray",
    "except",
    "getAttribute",
    "getAttributes",
    "getChanges",
    "getOriginal",
    "makeHidden",
    "makeVisible",
    "only",
    "replicate",
    "setVisible",
    "toArray",
    "toJson",
];

/// Methods that answer the model they are called on, with the attributes it already has: what is done
/// with their value is done with the model. As a statement of its own such a call shows nothing.
const ITSELF: [&str; 12] = [
    "load",
    "loadAvg",
    "loadCount",
    "loadExists",
    "loadMax",
    "loadMin",
    "loadMissing",
    "loadMorph",
    "loadMorphCount",
    "loadSum",
    "setRelation",
    "unsetRelation",
];

/// The columns that aren't text, and whether no statement so far writes a model.
type By<'a> = (&'a BTreeSet<String>, bool);

/// `Gate::authorize()`, `allows()` or `$user->can()`, as `body_login.rs` leaves them.
fn asks_gate(e: &Expr) -> bool {
    match e {
        Expr::Call(f, _) => f == ALLOWS || f == AUTHORIZE,
        Expr::MethodCall { object, method, .. } => {
            matches!(&**object, Expr::Var(_))
                && matches!(method.as_str(), "can" | "cannot" | "cant")
        }
        _ => false,
    }
}

/// `$request->validate([..])`: its rules read a model's key (`Rule::unique()->ignore($post)`).
fn validates(e: &Expr) -> bool {
    matches!(e, Expr::MethodCall { object, method, .. }
        if method == "validate" && matches!(&**object, Expr::Var(v) if v == "request"))
}

/// Whether a statement may write a model or change what it holds.
fn writes(s: &Stmt) -> bool {
    let mut hit = false;
    php::visit_stmt(s, &mut |e| {
        hit |= match e {
            Expr::Assign { target, .. } => !matches!(&**target, Expr::Var(_)),
            Expr::MethodCall { method, .. } | Expr::StaticCall { method, .. } => {
                WRITES.contains(&method.as_str())
                    || [
                        "save",
                        "saveQuietly",
                        "push",
                        "increment",
                        "decrement",
                        "touch",
                        "setAttribute",
                        "firstOrCreate",
                        "updateOrCreate",
                    ]
                    .contains(&method.as_str())
            }
            _ => false,
        }
    });
    hit
}

/// The variables a body gives to an answer, a view or another function as they are, or reads one of
/// `numbers` (columns that aren't text) of. A route's parameter takes only a model's key, and a
/// question to the gate or a validation before the first write is about what the row holds.
pub(super) fn shown(body: &[Stmt], numbers: &BTreeSet<String>) -> BTreeSet<String> {
    fn walk(e: &Expr, (numbers, unwritten): By<'_>, out: &mut BTreeSet<String>) {
        let by = (numbers, unwritten);
        match e {
            e if unwritten && (asks_gate(e) || validates(e)) => {}
            Expr::Var(v) => {
                out.insert(v.clone());
            }
            Expr::Assign { op, target, value } => {
                walk(value, by, out);
                if *op != AssignOp::Assign || !matches!(&**target, Expr::Var(_)) {
                    match &**target {
                        Expr::Prop { object, .. } if matches!(&**object, Expr::Var(_)) => {}
                        t => walk(t, by, out),
                    }
                }
            }
            Expr::Prop { object, name, .. }
                if matches!(&**object, Expr::Var(_)) && !numbers.contains(name) => {}
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => {
                if !matches!(&**object, Expr::Var(_))
                    || SHOWS.contains(&method.as_str())
                    || ITSELF.contains(&method.as_str())
                {
                    walk(object, by, out);
                }
                if method != "route" {
                    args.iter().for_each(|a| walk(&a.value, by, out));
                }
            }
            Expr::Call(f, _) if f == "route" || f == "to_route" => {}
            Expr::Closure(c) => {
                let alone = alone(&c.body);
                for s in &c.body {
                    php::for_each_expr_in_stmt(s, &mut |e| top(e, &alone, by, out));
                }
            }
            _ => php::for_each_child(e, &mut |c| walk(c, by, out)),
        }
    }
    /// A statement's expression: the value of a call in `alone` goes nowhere.
    fn top(e: &Expr, alone: &[*const Expr], by: By<'_>, out: &mut BTreeSet<String>) {
        match e {
            Expr::MethodCall { args, .. } if alone.contains(&std::ptr::from_ref(e)) => {
                args.iter().for_each(|a| walk(&a.value, by, out));
            }
            e => walk(e, by, out),
        }
    }
    let written = body.iter().position(writes).unwrap_or(body.len());
    let mut out = BTreeSet::new();
    let alone = alone(body);
    for (i, s) in body.iter().enumerate() {
        php::for_each_expr_in_stmt(s, &mut |e| top(e, &alone, (numbers, i < written), &mut out));
    }
    out
}

/// The statements of a body, nested ones too, that are only a call of one of [`ITSELF`] on a variable
/// (`$post->load('author');`).
fn alone(body: &[Stmt]) -> Vec<*const Expr> {
    fn walk(body: &[Stmt], out: &mut Vec<*const Expr>) {
        for s in body {
            match s {
                Stmt::Expr(_, e) => {
                    if let Expr::MethodCall { object, method, .. } = e
                        && matches!(&**object, Expr::Var(_))
                        && ITSELF.contains(&method.as_str())
                    {
                        out.push(std::ptr::from_ref(e));
                    }
                }
                Stmt::If {
                    branches,
                    otherwise,
                    ..
                } => {
                    branches.iter().for_each(|(_, b)| walk(b, out));
                    otherwise.iter().for_each(|b| walk(b, out));
                }
                Stmt::Foreach { body, .. } | Stmt::While { body, .. } => walk(body, out),
                Stmt::Try {
                    body,
                    catches,
                    finally,
                    ..
                } => {
                    walk(body, out);
                    catches.iter().for_each(|c| walk(&c.body, out));
                    finally.iter().for_each(|b| walk(b, out));
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(body, &mut out);
    out
}

/// Whether a statement shows the model it writes: `$post->update($data);` doesn't where the body
/// doesn't show `$post`.
pub(super) fn shows_write(s: &Stmt, shown: &BTreeSet<String>) -> bool {
    let Stmt::Expr(_, e) = s else {
        return true;
    };
    let mut at = match e {
        Expr::Assign { target, value, .. } => match &**target {
            // A closure's value is made by the statements inside it.
            Expr::Var(v) if !matches!(&**value, Expr::Closure(_)) => return shown.contains(v),
            Expr::Prop { object, .. } => object,
            _ => return true,
        },
        e => e,
    };
    loop {
        at = match at {
            Expr::Var(v) => return shown.contains(v),
            Expr::StaticCall { .. } => return false,
            Expr::MethodCall { object, .. } => object,
            _ => return true,
        };
    }
}

/// The variables whose array a body gives to a model's write, directly or through another array.
pub(super) fn mass_vars(body: &[Stmt]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut assigned: Vec<(String, Expr)> = Vec::new();
    for s in body {
        php::visit_stmt(s, &mut |e| match e {
            Expr::Assign {
                op: AssignOp::Assign,
                target,
                value,
            } => {
                if let Expr::Var(v) = &**target {
                    assigned.push((v.clone(), (**value).clone()));
                }
            }
            Expr::StaticCall { method, args, .. } if WRITES.contains(&method.as_str()) => {
                if let Some(a) = Expr::positional(args, 0) {
                    arrays_in(a, &mut out);
                }
            }
            Expr::StaticCall { method, args, .. } | Expr::MethodCall { method, args, .. }
                if method == "firstOrCreate" || method == "updateOrCreate" =>
            {
                if let Some(a) = Expr::positional(args, 1) {
                    arrays_in(a, &mut out);
                }
            }
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } if WRITES.contains(&method.as_str()) => {
                // `$this->service->create($data)` is the app's own method, and a variable has no
                // `create()` of Eloquent's unless it holds a query.
                let app = match &**object {
                    Expr::Prop { object, .. } => {
                        matches!(&**object, Expr::Var(v) if v == "this")
                    }
                    Expr::Var(_) => method.starts_with("create") || method == "make",
                    _ => false,
                };
                if !app && let Some(a) = Expr::positional(args, 0) {
                    arrays_in(a, &mut out);
                }
            }
            _ => {}
        });
    }
    loop {
        let before = out.len();
        for (v, value) in &assigned {
            if out.contains(v) && merges(value) {
                arrays_in(value, &mut out);
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// An expression that builds an array from others.
fn merges(e: &Expr) -> bool {
    match e {
        Expr::Array(_) => true,
        Expr::Call(f, _) if f == "array_merge" => true,
        Expr::Binary(BinOp::Add, l, r) => merges(l) || merges(r),
        e => picked(e).is_some(),
    }
}

/// Some keys of an array of attributes.
struct Picked<'a> {
    of: &'a Expr,
    names: Vec<&'a str>,
    /// `except()`: every key but these.
    except: bool,
    /// The keys come in the order they are named, not in the array's.
    named: bool,
}

/// `$request->safe()->only([..])` and `except([..])` ([`ONLY`], [`EXCEPT`]), `Arr::only()` and
/// `Arr::except()`, with the keys written out.
fn picked(e: &Expr) -> Option<Picked<'_>> {
    let (args, except, named) = match e {
        Expr::Call(f, args) if f == ONLY => (args, false, true),
        Expr::Call(f, args) if f == EXCEPT => (args, true, false),
        Expr::StaticCall {
            class,
            method,
            args,
        } if class.trim_start_matches('\\') == "Illuminate\\Support\\Arr"
            && (method == "only" || method == "except") =>
        {
            (args, method == "except", false)
        }
        _ => return None,
    };
    let of = Expr::positional(args, 0)?;
    let mut names = Vec::new();
    for a in &args[1..] {
        match &a.value {
            Expr::Array(items) => {
                for i in items {
                    if i.key.is_some() || i.spread {
                        return None;
                    }
                    names.push(i.value.as_str()?);
                }
            }
            v => names.push(v.as_str()?),
        }
    }
    // `a.b` reaches into the value of `a`.
    (!names.iter().any(|n| n.contains(['.', '*']))).then_some(Picked {
        of,
        names,
        except,
        named,
    })
}

/// The variables an array expression takes its keys from.
fn arrays_in(e: &Expr, out: &mut BTreeSet<String>) {
    match e {
        Expr::Var(v) => {
            out.insert(v.clone());
        }
        Expr::Array(items) => {
            for i in items.iter().filter(|i| i.spread) {
                arrays_in(&i.value, out);
            }
        }
        Expr::Call(f, args) if f == "array_merge" => {
            for a in args {
                arrays_in(&a.value, out);
            }
        }
        Expr::Binary(BinOp::Add, l, r) => {
            arrays_in(l, out);
            arrays_in(r, out);
        }
        e => {
            if let Some(p) = picked(e) {
                arrays_in(p.of, out);
            }
        }
    }
}

/// The array of a write that isn't a literal one: only those statements are rewritten.
fn held_array(e: &Expr) -> bool {
    !matches!(e, Expr::Array(items) if !items.iter().any(|i| i.spread))
}

/// The body with the statements around a mass assignment as one write, in PHP's order:
///
/// * `Model::create($request->validate([..]))`: the validation first, in a variable;
/// * `$model->fill($data)->save()` and `$model->fill($data); $model->save();`: what
///   `$model->update($data)` does (Laravel 13 `Model::update`), with
///   `if ($model->isDirty('k')) { $model->other = null; }` between the two;
/// * `$model = new Model($data); $model->owner_id = ..; $model->save();`: a create.
fn rewritten(body: &[Stmt], classes: &dyn Fn(&str) -> bool) -> Vec<Stmt> {
    let mut made = BTreeSet::new();
    for s in body {
        php::visit_stmt(s, &mut |e| {
            if let Expr::Assign { target, value, .. } = e
                && let Expr::Var(v) = &**target
                && !super::login::reads_user(value)
                && !matches!(&**value, Expr::StaticCall { .. })
                && !matches!(&**value, Expr::MethodCall { method, .. } if method.starts_with("find") || method == "first" || method == "firstOrFail")
            {
                made.insert(v.clone());
            }
        });
    }
    block(body, classes, &made, &mut 0)
}

/// [`rewritten`], or `None` for a body it leaves as it is.
pub(super) fn rewritten_body(f: &php::FunctionLike, ctx: &Ctx<'_>) -> Option<php::FunctionLike> {
    let body = rewritten(&f.body, &|c| ctx.structs.contains_key(c));
    (body != f.body).then(|| php::FunctionLike { body, ..f.clone() })
}

fn block(
    body: &[Stmt],
    classes: &dyn Fn(&str) -> bool,
    made: &BTreeSet<String>,
    seq: &mut u32,
) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::new();
    let mut i = 0;
    while i < body.len() {
        if let Some((s, used)) = new_model(&body[i..], classes) {
            out.push(s);
            i += used;
            continue;
        }
        let mut used = 1;
        let mut s = body[i].clone();
        if let Some((line, var, given)) = filled(&s)
            && !made.contains(&var)
        {
            let changed = if given.1 {
                Vec::new()
            } else {
                when_changed(&body[i + 1..], &var)
            };
            let save = i + 1 + changed.len();
            if given.1 || body.get(save).is_some_and(|n| saves(n, &var)) {
                used = if given.1 { 1 } else { 2 + changed.len() };
                let mut update = call(Expr::Var(var), "update", given.0);
                if let Expr::MethodCall { args, .. } = &mut update {
                    args.extend(changed.into_iter().map(positional));
                }
                s = Stmt::Expr(line, update);
            }
        }
        match &mut s {
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                for (_, b) in branches {
                    *b = block(b, classes, made, seq);
                }
                if let Some(b) = otherwise {
                    *b = block(b, classes, made, seq);
                }
            }
            Stmt::Foreach { body, .. } | Stmt::While { body, .. } => {
                *body = block(body, classes, made, seq);
            }
            Stmt::Try {
                body,
                catches,
                finally,
                ..
            } => {
                *body = block(body, classes, made, seq);
                for c in catches {
                    c.body = block(&c.body, classes, made, seq);
                }
                if let Some(b) = finally {
                    *b = block(b, classes, made, seq);
                }
            }
            Stmt::Expr(line, e) | Stmt::Return(line, Some(e)) => {
                if let Some(input) = lifted(e, seq) {
                    out.push(Stmt::Expr(*line, input));
                }
            }
            _ => {}
        }
        out.push(s);
        i += used;
    }
    out
}

fn call(object: Expr, method: &str, arg: Expr) -> Expr {
    Expr::MethodCall {
        object: Box::new(object),
        method: method.to_owned(),
        args: vec![positional(arg)],
        nullsafe: false,
    }
}

fn positional(value: Expr) -> php::Arg {
    php::Arg {
        name: None,
        value,
        spread: false,
    }
}

/// The statements `if ($var->isDirty('k')) { $var->column = null; }` that `stmts` starts with, each
/// as `changed('k', ['column' => null])`: columns set to literals, and no question about a column
/// one of them set.
fn when_changed(stmts: &[Stmt], var: &str) -> Vec<Expr> {
    let is = |e: &Expr| matches!(e, Expr::Var(v) if v == var);
    let mut out = Vec::new();
    let mut set = BTreeSet::new();
    for s in stmts {
        let Stmt::If {
            branches,
            otherwise: None,
            ..
        } = s
        else {
            break;
        };
        let [
            (
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    nullsafe: false,
                },
                then,
            ),
        ] = branches.as_slice()
        else {
            break;
        };
        let Some(Expr::Str(key)) = Expr::positional(args, 0) else {
            break;
        };
        if method != "isDirty" || args.len() != 1 || !is(object) || set.contains(key) {
            break;
        }
        let items: Option<Vec<ArrayItem>> = then
            .iter()
            .map(|s| {
                let Stmt::Expr(
                    _,
                    Expr::Assign {
                        op: AssignOp::Assign,
                        target,
                        value,
                    },
                ) = s
                else {
                    return None;
                };
                let Expr::Prop {
                    object,
                    name,
                    nullsafe: false,
                } = &**target
                else {
                    return None;
                };
                let literal = matches!(
                    &**value,
                    Expr::Null | Expr::Bool(_) | Expr::Int(_) | Expr::Str(_)
                );
                (is(object) && literal && set.insert(name.clone())).then(|| ArrayItem {
                    key: Some(Expr::Str(name.clone())),
                    value: (**value).clone(),
                    spread: false,
                })
            })
            .collect();
        match items {
            Some(items) if !items.is_empty() => out.push(internal(
                CHANGED_CALL,
                vec![Expr::Str(key.clone()), Expr::Array(items)],
            )),
            _ => break,
        }
    }
    out
}

/// The column asked about and what is set when it changed, of a `changed('k', [..])`.
pub(super) fn changed_sets(e: &Expr) -> Option<(&str, &[ArrayItem])> {
    let Expr::Call(f, args) = e else {
        return None;
    };
    match args.as_slice() {
        [
            php::Arg {
                value: Expr::Str(key),
                ..
            },
            php::Arg {
                value: Expr::Array(items),
                ..
            },
        ] if f == CHANGED_CALL => Some((key, items)),
        _ => None,
    }
}

/// `$var->save();`
fn saves(s: &Stmt, var: &str) -> bool {
    matches!(s, Stmt::Expr(_, Expr::MethodCall { object, method, args, nullsafe: false })
        if method == "save" && args.is_empty() && matches!(&**object, Expr::Var(v) if v == var))
}

/// `$var->fill($array);` (false) or `$var->fill($array)->save();` (true).
fn filled(s: &Stmt) -> Option<(u32, String, (Expr, bool))> {
    let Stmt::Expr(line, e) = s else {
        return None;
    };
    let of = |e: &Expr| match e {
        Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } if method == "fill" => match (&**object, Expr::positional(args, 0)) {
            (Expr::Var(v), Some(a)) if args.len() == 1 => Some((v.clone(), a.clone())),
            _ => None,
        },
        _ => None,
    };
    if let Some((v, a)) = of(e) {
        return Some((*line, v, (a, false)));
    }
    match e {
        Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } if method == "save" && args.is_empty() => {
            let (v, a) = of(object)?;
            Some((*line, v, (a, true)))
        }
        _ => None,
    }
}

/// `$var = new Model($array);`, its attributes set and `$var->save();` as one create, with the
/// number of statements it takes.
fn new_model(body: &[Stmt], classes: &dyn Fn(&str) -> bool) -> Option<(Stmt, usize)> {
    let Stmt::Expr(
        line,
        Expr::Assign {
            op: AssignOp::Assign,
            target,
            value,
        },
    ) = body.first()?
    else {
        return None;
    };
    let (Expr::Var(var), Expr::New { class, args }) = (&**target, &**value) else {
        return None;
    };
    if !classes(class) || args.len() > 1 {
        return None;
    }
    let mut given = match args.first() {
        Some(_) => Some(Expr::positional(args, 0)?.clone()),
        None => None,
    };
    let mut set = Vec::new();
    for (i, s) in body.iter().enumerate().skip(1) {
        if saves(s, var) {
            // `new Model;` has no attributes but the ones set.
            let given = match given {
                Some(given) if held_array(&given) => given,
                None if !set.is_empty() => Expr::Array(Vec::new()),
                _ => return None,
            };
            return Some((
                Stmt::Expr(
                    *line,
                    Expr::Assign {
                        op: AssignOp::Assign,
                        target: target.clone(),
                        value: Box::new(Expr::StaticCall {
                            class: class.clone(),
                            method: "create".to_owned(),
                            args: vec![positional(given), positional(Expr::Array(set))],
                        }),
                    },
                ),
                i + 1,
            ));
        }
        if let Some((_, v, (a, false))) = filled(s)
            && v == *var
            && given.is_none()
            && set.is_empty()
        {
            given = Some(a);
            continue;
        }
        let Stmt::Expr(
            _,
            Expr::Assign {
                op: AssignOp::Assign,
                target,
                value,
            },
        ) = s
        else {
            return None;
        };
        let Expr::Prop { object, name, .. } = &**target else {
            return None;
        };
        let mut reads = false;
        php::visit_expr(value, &mut |e| {
            reads |= matches!(e, Expr::Var(v) if v == var)
        });
        if reads || !matches!(&**object, Expr::Var(v) if v == var) {
            return None;
        }
        // Set twice, an attribute keeps its first place and its last value.
        if set
            .iter()
            .any(|i: &ArrayItem| i.key.as_ref().and_then(Expr::as_str) == Some(name))
        {
            return None;
        }
        set.push(ArrayItem {
            key: Some(Expr::Str(name.clone())),
            value: (**value).clone(),
            spread: false,
        });
    }
    None
}

/// Takes `$request->validate([..])` (or a form request's `validated()`) out of the write it is the
/// array of, when nothing PHP runs before it can answer: the assignment to put first.
fn lifted(e: &mut Expr, seq: &mut u32) -> Option<Expr> {
    let is_input = |e: &Expr| {
        matches!(e, Expr::MethodCall { object, method, args, nullsafe: false }
            if matches!(&**object, Expr::Var(_)) && (method == "validate" || (method == "validated" && args.is_empty()))
                && !matches!(&**object, Expr::Var(v) if v == "this"))
    };
    fn quiet(e: &Expr) -> bool {
        match e {
            Expr::Var(_) => true,
            Expr::Prop { object, .. } => quiet(object),
            Expr::MethodCall { object, args, .. } => args.is_empty() && quiet(object),
            _ => false,
        }
    }
    match e {
        Expr::Assign {
            op: AssignOp::Assign,
            target,
            value,
        } if matches!(&**target, Expr::Var(_)) => lifted(value, seq),
        Expr::StaticCall { method, args, .. } | Expr::MethodCall { method, args, .. }
            if WRITES.contains(&method.as_str())
                && args.len() == 1
                && args[0].name.is_none()
                && is_input(&args[0].value) =>
        {
            if let Expr::MethodCall { object, .. } = e
                && !quiet(object)
            {
                return None;
            }
            let (Expr::StaticCall { args, .. } | Expr::MethodCall { args, .. }) = e else {
                return None;
            };
            *seq += 1;
            let var = Expr::Var(format!("cognateInput{seq}"));
            let value = std::mem::replace(&mut args[0].value, var.clone());
            Some(Expr::Assign {
                op: AssignOp::Assign,
                target: Box::new(var),
                value: Box::new(value),
            })
        }
        // `return response()->json(Model::create(..), 201)`.
        Expr::MethodCall {
            method,
            args,
            object,
            ..
        } if method == "json"
            && matches!(&**object, Expr::Call(f, a) if f == "response" && a.is_empty()) =>
        {
            lifted(&mut args.first_mut()?.value, seq)
        }
        _ => None,
    }
}

fn index(var: &str, key: &str) -> Expr {
    Expr::Index(
        Box::new(Expr::Var(var.to_owned())),
        Some(Box::new(Expr::Str(key.to_owned()))),
    )
}

/// The variable of the keys a request sent for `$var`.
/// `array_merge($out, $more)`.
fn merge(out: &mut Attrs, more: Attrs) -> Option<()> {
    let before: Vec<String> = out.keys.iter().map(|a| a.key.clone()).collect();
    if !more.moved.is_empty() && more.keys.iter().any(|a| before.contains(&a.key)) {
        return None;
    }
    for mut a in more.keys {
        if let (Some(there), Some(was)) = (&a.sent, out.get(&a.key)) {
            // Both may be missing: whether the array has it is a condition of its own.
            if was.sent.is_some() {
                return None;
            }
            a.value = internal(
                EITHER_CALL,
                vec![there.clone(), a.value.clone(), was.value.clone()],
            );
            a.sent = None;
        }
        out.put(a);
    }
    for (key, after, there) in more.moved {
        out.moved
            .push((key, before.iter().cloned().chain(after).collect(), there));
    }
    Some(())
}

fn sent_var(var: &str) -> String {
    format!("cognate_sent_{}", names::ident(var))
}

fn internal(name: &str, args: Vec<Expr>) -> Expr {
    Expr::Call(name.to_owned(), args.into_iter().map(positional).collect())
}

/// `$value` for a column that can't be null.
fn never_null(value: Expr) -> Expr {
    match value {
        Expr::Call(f, mut args) if f == EITHER_CALL => {
            for a in args.iter_mut().skip(1) {
                let v = std::mem::replace(&mut a.value, Expr::Null);
                a.value = never_null(v);
            }
            Expr::Call(f, args)
        }
        v @ (Expr::Str(_) | Expr::Int(_) | Expr::Float(_) | Expr::Bool(_)) => v,
        v => internal(SENT_CALL, vec![v]),
    }
}

/// `$var['key'] = ..` with a key that is a text.
fn key_set(s: &Stmt) -> Option<(u32, &str, &str, &Expr)> {
    let Stmt::Expr(
        line,
        Expr::Assign {
            op: AssignOp::Assign,
            target,
            value,
        },
    ) = s
    else {
        return None;
    };
    let Expr::Index(arr, Some(k)) = &**target else {
        return None;
    };
    match (&**arr, &**k) {
        (Expr::Var(var), Expr::Str(key)) => Some((*line, var, key, value)),
        _ => None,
    }
}

/// `unset($var['key']);`
fn key_unset(s: &Stmt) -> Option<(u32, &str, &str)> {
    let Stmt::Unset(line, targets) = s else {
        return None;
    };
    let [Expr::Index(arr, Some(k))] = targets.as_slice() else {
        return None;
    };
    match (&**arr, &**k) {
        (Expr::Var(var), Expr::Str(key)) => Some((*line, var, key)),
        _ => None,
    }
}

/// The keys the branches of an `if` set (true) or take out, in the order they are written.
fn branch_keys<'s>(s: &'s Stmt, out: &mut Vec<(&'s str, &'s str, bool)>) {
    if let Some((_, var, key, _)) = key_set(s) {
        out.push((var, key, true));
    }
    if let Some((_, var, key)) = key_unset(s) {
        out.push((var, key, false));
    }
    if let Stmt::If {
        branches,
        otherwise,
        ..
    } = s
    {
        for s in branches
            .iter()
            .flat_map(|(_, b)| b)
            .chain(otherwise.iter().flatten())
        {
            branch_keys(s, out);
        }
    }
}

/// Whether two branches add the same keys in another order: PHP's array then has them so.
fn orders_differ(found: &[(&str, &str, bool)]) -> bool {
    let sets: Vec<(&str, &str)> = found
        .iter()
        .filter(|(_, _, set)| *set)
        .map(|(v, k, _)| (*v, *k))
        .collect();
    sets.iter().enumerate().any(|(i, a)| {
        sets[i + 1..].iter().enumerate().any(|(j, b)| {
            a != b
                && a.0 == b.0
                && sets[i + 1 + j..].contains(a)
                && sets[..=i].iter().filter(|x| *x == a).count() == 1
        })
    })
}

impl T<'_, '_> {
    /// The columns of the app's models that aren't text, but their keys: a request's value of one
    /// may be text in PHP until the row is read again.
    pub(super) fn number_columns(&self) -> BTreeSet<String> {
        let Some(app) = self.ctx.app else {
            return BTreeSet::new();
        };
        app.models
            .values()
            .flat_map(|m| &m.fields)
            .filter(|f| !matches!(f.ty, ir::FieldType::Text | ir::FieldType::Uuid) && !f.key)
            .map(|f| super::app::column_of(f).to_owned())
            .filter(|c| c != "id")
            .collect()
    }

    fn mass_scope(&self) -> u32 {
        self.scopes.last().copied().unwrap_or(0)
    }

    /// The array `$var` holds, where the block that built it is still open.
    fn mass_of(&self, var: &str) -> Option<&Mass> {
        self.mass
            .get(var)
            .filter(|m| m.scope == 0 || self.scopes.contains(&m.scope))
    }

    /// `$var = $request->validate([..])` was translated: the keys its array may have. The
    /// statement it returns keeps which of them the request sent.
    pub(super) fn mass_input(&mut self, var: &str, input: &str) -> Option<S> {
        self.mass.remove(var);
        if !self.mass_vars.contains(var) {
            return None;
        }
        let keys = self.app()?.input_keys.borrow().get(input).cloned()?;
        let mut attrs = Attrs::default();
        let mut maybe = false;
        for k in &keys {
            if let Some((head, _)) = k.split_once('.') {
                // The rules of an array's items: its own key is in the list too.
                if keys.iter().any(|x| x == head) {
                    continue;
                }
                return None;
            }
            let sent = !matches!(self.input_fields.get(k), Some(t) if !matches!(t, Ty::Opt(_)));
            maybe |= sent;
            attrs.keys.push(Attr {
                key: k.clone(),
                value: index(var, k),
                sent: sent.then(|| {
                    internal(
                        HAS_CALL,
                        vec![Expr::Var(var.to_owned()), Expr::Str(k.clone())],
                    )
                }),
            });
        }
        self.mass.insert(
            var.to_owned(),
            Mass {
                attrs,
                scope: self.mass_scope(),
                changed: false,
            },
        );
        if !maybe {
            return None;
        }
        let name = sent_var(var);
        self.vars.insert(name.clone(), Ty::Json);
        Some(S::Let {
            name,
            value: E::App(Box::new(AppE::Php {
                op: "valid_all",
                args: vec![E::Var(var.to_owned(), Ty::Input(input.to_owned()))],
            })),
            mutable: false,
        })
    }

    /// The keys and values of an array expression; `None`: they aren't known.
    fn attrs_of(&self, e: &Expr) -> Option<Attrs> {
        match e {
            Expr::Var(v) => Some(self.mass_of(v)?.attrs.clone()),
            Expr::Array(items) => {
                let mut out = Attrs::default();
                for i in items {
                    if i.spread {
                        merge(&mut out, self.attrs_of(&i.value)?)?;
                        continue;
                    }
                    let Some(Expr::Str(k)) = &i.key else {
                        return None;
                    };
                    out.put(Attr {
                        key: k.clone(),
                        value: i.value.clone(),
                        sent: None,
                    });
                }
                Some(out)
            }
            Expr::Call(f, args) if f == "array_merge" => {
                let mut out = Attrs::default();
                for a in args {
                    if a.name.is_some() || a.spread {
                        return None;
                    }
                    merge(&mut out, self.attrs_of(&a.value)?)?;
                }
                Some(out)
            }
            // `$a + $b`: the left array's keys win.
            Expr::Binary(BinOp::Add, l, r) => {
                let mut out = self.attrs_of(l)?;
                let right = self.attrs_of(r)?;
                if !right.moved.is_empty() {
                    return None;
                }
                for a in right.keys {
                    match out.get(&a.key).cloned() {
                        Some(Attr { sent: None, .. }) => {}
                        Some(Attr {
                            sent: Some(there),
                            value,
                            key,
                        }) => {
                            if a.sent.is_some() {
                                return None;
                            }
                            out.put(Attr {
                                key,
                                value: internal(EITHER_CALL, vec![there, value, a.value]),
                                sent: None,
                            });
                        }
                        None => out.keys.push(a),
                    }
                }
                Some(out)
            }
            e => {
                let p = picked(e)?;
                let mut out = self.attrs_of(p.of)?;
                let keeps = |k: &str| p.names.contains(&k) != p.except;
                out.keys.retain(|a| keeps(&a.key));
                out.moved.retain(|(k, _, _)| keeps(k));
                for (_, before, _) in &mut out.moved {
                    before.retain(|k| keeps(k));
                }
                if p.named {
                    if !out.moved.is_empty() {
                        return None;
                    }
                    out.keys
                        .sort_by_key(|a| p.names.iter().position(|n| *n == a.key));
                }
                Some(out)
            }
        }
    }

    /// Whether the value can be read again where the array is used: a literal or a key of a
    /// validated array, which nothing changes.
    fn stays(&self, e: &Expr) -> bool {
        match e {
            Expr::Str(_) | Expr::Int(_) | Expr::Float(_) | Expr::Bool(_) | Expr::Null => true,
            Expr::Var(v) => v.starts_with(KEY_VAR),
            Expr::Index(a, Some(k)) => {
                matches!((&**a, &**k), (Expr::Var(v), Expr::Str(_)) if self.mass_input_var(v))
            }
            Expr::Call(f, args) if f == EITHER_CALL => {
                args.iter().skip(1).all(|a| self.stays(&a.value))
            }
            _ => false,
        }
    }

    fn mass_input_var(&self, v: &str) -> bool {
        matches!(self.vars.get(v), Some(Ty::Input(_)))
    }

    fn key_name(&mut self, key: &str) -> String {
        self.mass_seq += 1;
        let k: String = key
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        format!("{}_{}", self.mass_seq, k.to_ascii_lowercase())
    }

    /// The value computed now, in a variable of its own.
    fn keep(&mut self, line: u32, key: &str, value: &Expr, out: &mut Vec<S>) -> Option<Expr> {
        if self.stays(value) {
            return Some(value.clone());
        }
        if let Expr::Call(f, args) = value
            && f == EITHER_CALL
        {
            let mut parts = vec![args.first()?.value.clone()];
            for a in args.iter().skip(1) {
                parts.push(self.keep(line, key, &a.value, out)?);
            }
            return Some(internal(EITHER_CALL, parts));
        }
        let (v, ty) = self.expr(line, value)?;
        let name = format!("{KEY_VAR}{}", self.key_name(key));
        self.vars.insert(name.clone(), ty);
        out.push(S::Let {
            name: name.clone(),
            value: v,
            mutable: false,
        });
        Some(Expr::Var(name))
    }

    /// A statement that builds or changes an array of attributes.
    pub(super) fn mass_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        if self.mass_vars.is_empty() {
            return None;
        }
        if matches!(s, Stmt::If { .. }) {
            return self.mass_branches(s);
        }
        if let Some((line, var, key)) = key_unset(s) {
            self.mass_of(var)?;
            if let Some(c) = self.cell(var, key) {
                return Some(Some(vec![S::Assign {
                    name: c.has,
                    value: E::Bool(false),
                }]));
            }
            if !self.mass_here(line, var) {
                return Some(None);
            }
            let m = self.mass.get_mut(var)?;
            m.attrs.unset(key);
            m.changed = true;
            return Some(Some(Vec::new()));
        }
        if let Some((line, var, key, value)) = key_set(s) {
            self.mass_of(var)?;
            if let Some(c) = self.cell(var, key) {
                return Some(self.cell_set(line, c, value));
            }
            if !self.mass_here(line, var) {
                return Some(None);
            }
            let mut out = Vec::new();
            let Some(value) = self.keep(line, key, value, &mut out) else {
                return Some(None);
            };
            let m = self.mass.get_mut(var)?;
            m.changed = true;
            m.attrs.put(Attr {
                key: key.to_owned(),
                value,
                sent: None,
            });
            return Some(Some(out));
        }
        match s {
            Stmt::Expr(
                line,
                Expr::Assign {
                    op: AssignOp::Assign,
                    target,
                    value,
                },
            ) => match &**target {
                Expr::Var(var) if self.mass_vars.contains(var) && merges(value) => {
                    let mut attrs = self.attrs_of(value)?;
                    let mut out = Vec::new();
                    for a in &mut attrs.keys {
                        let Some(v) = self.keep(*line, &a.key, &a.value, &mut out) else {
                            return Some(None);
                        };
                        a.value = v;
                    }
                    self.mass.insert(
                        var.clone(),
                        Mass {
                            attrs,
                            scope: self.mass_scope(),
                            changed: true,
                        },
                    );
                    Some(Some(out))
                }
                Expr::Var(var) => {
                    self.mass.remove(var);
                    None
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn cell(&self, var: &str, key: &str) -> Option<Cell> {
        self.mass_cells
            .iter()
            .rev()
            .find(|c| c.var == var && c.key == key)
            .cloned()
    }

    /// `$var['key'] = $value` in a branch.
    fn cell_set(&mut self, line: u32, c: Cell, value: &Expr) -> Option<Vec<S>> {
        let (v, ty) = self.expr(line, value)?;
        let base = match &ty {
            Ty::Opt(t) => (**t).clone(),
            t => t.clone(),
        };
        let to = match &c.ty {
            Some(t) => t.clone(),
            None if matches!(base, Ty::Str | Ty::Int | Ty::Float | Ty::Bool) => {
                Ty::Opt(Box::new(base))
            }
            None => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "a key of an array of attributes changed in a branch",
                    format!("`${}['{}']` is given {ty:?}", c.var, c.key),
                );
                return None;
            }
        };
        let value = self.coerce(line, v, &ty, &to)?;
        for x in &mut self.mass_cells {
            if x.value == c.value {
                x.ty = Some(to.clone());
            }
        }
        self.vars.insert(c.value.clone(), to);
        Some(vec![
            S::Assign {
                name: c.value,
                value,
            },
            S::Assign {
                name: c.has,
                value: E::Bool(true),
            },
        ])
    }

    /// An `if` whose branches set or take out keys of an array of attributes: each of them is a
    /// variable from here on, with another that says whether the array has it.
    fn mass_branches(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let mut found = Vec::new();
        branch_keys(s, &mut found);
        found.retain(|(var, key, _)| {
            self.cell(var, key).is_none()
                && self
                    .mass_of(var)
                    .is_some_and(|m| m.scope == self.mass_scope())
        });
        let mut keys: Vec<(&str, &str)> = Vec::new();
        for (var, key, _) in &found {
            let set = found.iter().any(|(v, k, set)| v == var && k == key && *set);
            let there = self
                .mass_of(var)
                .is_some_and(|m| m.attrs.get(key).is_some());
            if !keys.contains(&(*var, *key)) && (set || there) {
                keys.push((*var, *key));
            }
        }
        if keys.is_empty() {
            return None;
        }
        let line = s.line();
        let both = |k: &(&str, &str)| {
            [true, false]
                .iter()
                .all(|x| found.contains(&(k.0, k.1, *x)))
        };
        if orders_differ(&found) || keys.iter().any(both) {
            self.gap(
                line,
                GapClass::NotYet,
                "a key of an array of attributes changed in a branch",
                "the order of the array's keys depends on the branch".to_owned(),
            );
            return Some(None);
        }
        let mut out = Vec::new();
        let first = self.mass_cells.len();
        for (var, key) in &keys {
            let name = self.key_name(key);
            let (value, has) = (format!("{KEY_VAR}{name}"), format!("{HAS_VAR}{name}"));
            let was = self.mass_of(var).and_then(|m| m.attrs.get(key)).cloned();
            let mut there = E::Bool(was.is_some());
            let mut ty = None;
            if let Some(a) = &was {
                if let Some(c) = &a.sent {
                    there = self.expr(line, c)?.0;
                }
                let Some((v, t)) = self.mass_value(line, &a.value) else {
                    return Some(None);
                };
                let to = match &t {
                    Ty::Opt(_) => t.clone(),
                    _ => Ty::Opt(Box::new(t.clone())),
                };
                let Some(v) = self.coerce(line, v, &t, &to) else {
                    return Some(None);
                };
                out.push(S::Let {
                    name: value.clone(),
                    value: v,
                    mutable: found.contains(&(var, key, true)),
                });
                self.vars.insert(value.clone(), to.clone());
                ty = Some(to);
            }
            out.push(S::Let {
                name: has.clone(),
                value: there,
                mutable: true,
            });
            self.vars.insert(has.clone(), Ty::Bool);
            self.mass_cells.push(Cell {
                var: (*var).to_owned(),
                key: (*key).to_owned(),
                value: value.clone(),
                has: has.clone(),
                ty,
            });
            let new = Attr {
                key: (*key).to_owned(),
                value: Expr::Var(value),
                sent: Some(Expr::Var(has)),
            };
            let m = self.mass.get_mut(*var)?;
            m.changed = true;
            if found.contains(&(var, key, true)) {
                m.attrs.put(new);
            } else if let Some(a) = m.attrs.keys.iter_mut().find(|a| a.key == *key) {
                *a = new;
            }
        }
        let body = self.stmt(s);
        let cells = self.mass_cells.split_off(first);
        for c in cells {
            let Some(ty) = c.ty else {
                // Its value wasn't translated: the gap is made there.
                continue;
            };
            if !self.vars.contains_key(&c.value)
                || !out
                    .iter()
                    .any(|s| matches!(s, S::Let { name, .. } if *name == c.value))
            {
                out.push(S::Let {
                    name: c.value.clone(),
                    value: E::App(Box::new(AppE::NoneOf(ty.clone()))),
                    mutable: true,
                });
            }
            self.vars.insert(c.value, ty);
        }
        let Some(body) = body else {
            return Some(None);
        };
        out.extend(body);
        Some(Some(out))
    }

    /// A value the array holds: a key of the validated array is read from it, whatever the body
    /// did to its array since.
    fn mass_value(&mut self, line: u32, value: &Expr) -> Option<(E, Ty)> {
        if let Expr::Index(a, Some(k)) = value
            && let (Expr::Var(of), Expr::Str(k)) = (&**a, &**k)
            && self.mass_input_var(of)
        {
            return self.input_field(line, of, k);
        }
        self.expr(line, value)
    }

    /// Whether `e` is a variable whose array of attributes was changed.
    pub(super) fn mass_changed(&self, e: &Expr) -> bool {
        matches!(e, Expr::Var(v) if self.mass_of(v).is_some_and(|m| m.changed))
    }

    /// Whether `$var` is changed in the block that built it; otherwise the gap is made.
    fn mass_here(&mut self, line: u32, var: &str) -> bool {
        let here = self
            .mass
            .get(var)
            .is_some_and(|m| m.scope == self.mass_scope());
        if !here {
            self.gap(
                line,
                GapClass::NotYet,
                "a key of an array of attributes changed in a branch",
                format!("`${var}`"),
            );
        }
        here
    }

    /// `$data['key']` of such an array, `sent($data['key'])`; the array itself where it was
    /// changed: only its keys are known here.
    pub(super) fn mass_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        match e {
            Expr::Call(f, args) if f == HAS_CALL => {
                let [
                    php::Arg {
                        value: Expr::Var(var),
                        ..
                    },
                    php::Arg {
                        value: Expr::Str(key),
                        ..
                    },
                ] = args.as_slice()
                else {
                    return None;
                };
                Some(Some((
                    E::App(Box::new(AppE::Php {
                        op: "json_has",
                        args: vec![E::Var(sent_var(var), Ty::Json), E::Str(key.clone())],
                    })),
                    Ty::Bool,
                )))
            }
            Expr::Call(f, args) if f == EITHER_CALL => {
                let [c, a, b] = args.as_slice() else {
                    return None;
                };
                Some((|| {
                    let (c, _) = self.expr(line, &c.value)?;
                    let (a, at) = self.mass_value(line, &a.value)?;
                    let (b, bt) = self.mass_value(line, &b.value)?;
                    let (a, b) = if self.shows_write {
                        (a, b)
                    } else {
                        (a.for_column(), b.for_column())
                    };
                    let to = match (&at, &bt) {
                        (x, y) if x == y => at.clone(),
                        (Ty::Opt(_), _) => at.clone(),
                        (_, Ty::Opt(_)) => bt.clone(),
                        (Ty::Null, t) | (t, _) => Ty::Opt(Box::new(t.clone())),
                    };
                    let a = self.coerce(line, a, &at, &to)?;
                    let b = self.coerce(line, b, &bt, &to)?;
                    Some((E::IfElse(Box::new(c), Box::new(a), Box::new(b)), to))
                })())
            }
            Expr::Call(f, args) if f == SENT_CALL => {
                let (v, ty) = self.mass_value(line, &args.first()?.value)?;
                Some(Some(match ty {
                    Ty::Opt(inner) if matches!(v, E::InputField(..)) => {
                        let E::InputField(of, key, _, read, _) = v else {
                            return None;
                        };
                        let ty = (*inner).clone();
                        (E::InputField(of, key, *inner, read, false), ty)
                    }
                    Ty::Opt(inner) => (
                        E::App(Box::new(AppE::Php {
                            op: "sent",
                            args: vec![v],
                        })),
                        *inner,
                    ),
                    other => (v, other),
                }))
            }
            Expr::Index(arr, Some(k)) => {
                let (Expr::Var(var), Expr::Str(key)) = (&**arr, &**k) else {
                    return None;
                };
                let m = self.mass_of(var)?;
                if !m.changed {
                    return None;
                }
                let found = m.attrs.get(key).map(|a| a.value.clone());
                Some(match found {
                    None => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "read of a key an array of attributes may not have",
                            format!("`${var}['{key}']`"),
                        );
                        None
                    }
                    Some(v) => self.mass_value(line, &v),
                })
            }
            Expr::Var(var) if self.mass_of(var).is_some_and(|m| m.changed) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "an array of attributes read as a whole after a change",
                    format!("`${var}`"),
                );
                Some(None)
            }
            _ => None,
        }
    }

    /// A key of the validated array `$var`.
    fn input_field(&mut self, line: u32, var: &str, key: &str) -> Option<(E, Ty)> {
        let of = self.vars.get(var).cloned()?;
        let Some(ty) = self.input_fields.get(key).cloned() else {
            self.gap(
                line,
                GapClass::NotYet,
                "read of an input field that isn't validated",
                format!("`{key}`"),
            );
            return None;
        };
        let ty = super::read_as(ty);
        // Null where the request left it out: what reads it has asked first.
        let of = Box::new(E::Var(var.to_owned(), of));
        let read = E::InputField(of, key.to_owned(), ty.clone(), InputRead::Exact, true);
        Some((read, ty))
    }

    /// A created model a closure gives: which keys its array had is known outside only from
    /// variables that are there too.
    pub(super) fn held_outside(&self, held: &mut super::created::Held) {
        let conditions = held
            .sent
            .iter()
            .map(|(_, c)| c)
            .chain(held.moved.iter().map(|(_, _, c)| c));
        let inside = conditions.into_iter().any(|c| match c {
            E::Var(v, _) => !self.vars.contains_key(v),
            E::App(a) => match &**a {
                AppE::Php { args, .. } => {
                    !matches!(args.first(), Some(E::Var(v, _)) if self.vars.contains_key(v))
                }
                _ => true,
            },
            _ => false,
        });
        if inside {
            held.why
                .get_or_insert_with(|| "its array is built inside the closure".to_owned());
        }
    }

    /// Whether the keys of an array expression are known.
    pub(super) fn mass_known(&self, e: &Expr) -> bool {
        matches!(e, Expr::Array(items) if !items.iter().any(|i| i.spread))
            || self.attrs_of(e).is_some()
    }

    /// The array a model's write is given, as the items of a literal one, with the condition of
    /// each key the request may have left out. `None`: the gap is made.
    pub(super) fn write_items(
        &mut self,
        line: u32,
        m: &ir::Model,
        call: &str,
        arg: Option<&Expr>,
    ) -> Option<(Vec<ArrayItem>, Sent, Moved)> {
        if let Some(Expr::Array(items)) = arg
            && !items.iter().any(|i| i.spread)
        {
            return Some((items.clone(), Vec::new(), Vec::new()));
        }
        let Some(attrs) = arg.and_then(|a| self.attrs_of(a)) else {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("{call} with a computed array"),
                String::new(),
            );
            return None;
        };
        let mut items = Vec::new();
        let mut sent = Vec::new();
        for a in attrs.keys {
            let mut value = a.value;
            if let Some(c) = &a.sent {
                sent.push((a.key.clone(), self.expr(line, c)?.0));
            }
            let null = m
                .fields
                .iter()
                .any(|f| super::app::column_of(f) == a.key && f.nullable);
            let may = a.sent.is_some() || matches!(&value, Expr::Call(f, _) if f == EITHER_CALL);
            if may && !null {
                value = never_null(value);
            }
            items.push(ArrayItem {
                key: Some(Expr::Str(a.key)),
                value,
                spread: false,
            });
        }
        let mut moved = Vec::new();
        for (key, before, there) in attrs.moved {
            moved.push((key, before, self.expr(line, &there)?.0));
        }
        Some((items, sent, moved))
    }

    /// The conditions of a write's keys, by the model's field: those `fill()` kept.
    pub(super) fn sent_fields(m: &ir::Model, sent: &Sent, kept: &[ArrayItem]) -> Sent {
        sent.iter()
            .filter(|(k, _)| {
                kept.iter()
                    .any(|i| i.key.as_ref().and_then(Expr::as_str) == Some(k))
            })
            .filter_map(|(k, c)| {
                let f = m.fields.iter().find(|f| super::app::column_of(f) == *k)?;
                Some((f.name.clone(), c.clone()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown_in(body: &str) -> Vec<String> {
        let file = php::parse(
            format!("<?php\nfunction f($request, $user, $post) {{ {body} }}\n").as_bytes(),
        );
        shown(&file.functions[0].body, &BTreeSet::new())
            .into_iter()
            .collect()
    }

    /// What asks about the row before the write doesn't show the model that is written after it.
    #[test]
    fn a_question_before_the_write_shows_no_model() {
        let ask = "if (! $user->can('update', $post)) { abort(403); }";
        let rules =
            "$data = $request->validate(['slug' => [Rule::unique('posts')->ignore($post)]]);";
        let write = "$post->update($data);";
        let to = "return redirect()->route('posts.show', $post);";
        assert!(!shown_in(&format!("{ask} {rules} {write} {to}")).contains(&"post".to_owned()));
        assert!(shown_in(&format!("{rules} {write} {ask} {to}")).contains(&"post".to_owned()));
        assert!(shown_in(&format!("{write} {rules} {to}")).contains(&"post".to_owned()));
        assert!(shown_in(&format!("{ask} {write} return $post;")).contains(&"post".to_owned()));
    }

    /// `load()` answers the model itself: what is done with its value is done with the model.
    #[test]
    fn a_model_a_load_answers_is_shown() {
        let post = "post".to_owned();
        for shows in [
            "return response()->json($post->load('author'));",
            "return $post->load('author');",
            "return new PostResource($post->loadMissing('author')->loadCount('tags'));",
            "$loaded = $post->load('author'); return $loaded;",
            "if ($request->x) { return $post->load('author'); }",
        ] {
            assert!(shown_in(shows).contains(&post), "{shows}");
        }
        for silent in [
            "$post->load('author'); return response()->noContent();",
            "if ($request->x) { $post->loadCount('tags'); } return to_route('posts.show', $post);",
            "return $post->fresh();",
        ] {
            assert!(!shown_in(silent).contains(&post), "{silent}");
        }
    }
}
