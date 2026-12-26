//! A whole number the request sent as text (`"1"`, every number of a form). The `integer` rule lets
//! it through as it is and PHP converts it where it is used: the column gets the number, an answer
//! and the model that was given it keep the text. A use whose conversion isn't known reads the value
//! exactly ([`InputRead::Exact`]), which answers 501 for text.

use super::app::AppE;
use super::{E, InputRead, T, Ty};
use crate::php::{self, Expr, Stmt};
use crate::{ir, names};

/// The variable that holds what an observed create was sent for `column`.
pub(super) fn given_var(column: &str) -> String {
    format!("cognate_given_{column}")
}

/// What a body does with a model, seen from one column of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Uses {
    /// It answers with the model's JSON.
    pub json: bool,
    /// It reads the raw attributes.
    pub raw: bool,
    /// It reads the column, or gives the model to something that may.
    pub other: bool,
}

/// A column an `update()` set to what the request sent.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Refill {
    pub column: String,
    pub value: E,
    /// Whether the request sent it, where it may leave it out.
    pub sent: Option<E>,
}

/// How a statement of the body writes the model whose column is looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Made {
    /// The one `create()` of it.
    Created,
    /// The one `update()` of it, with every answer after it.
    Updated,
    Other,
}

/// Who else sees the value a write gives a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Observed {
    No,
    /// Only `getAttributes()` of a `created` observer.
    Raw,
    Reads,
}

/// The variable a statement writes a model through, and whether it is `$var = ..->create(..)`.
fn written(s: &Stmt) -> Option<(&str, bool)> {
    let Stmt::Expr(_, e) = s else {
        return None;
    };
    let mut at = match e {
        Expr::Assign { target, value, op } => {
            let Expr::Var(v) = &**target else {
                return None;
            };
            let create = *op == php::AssignOp::Assign
                && matches!(&**value, Expr::MethodCall { method, .. } | Expr::StaticCall { method, .. } if method == "create");
            return Some((v, create));
        }
        e => e,
    };
    loop {
        at = match at {
            Expr::Var(v) => return Some((v, false)),
            Expr::MethodCall { object, .. } => object,
            _ => return None,
        };
    }
}

/// How often a body assigns `$name`, one of its keys or its properties.
fn assignments(body: &[Stmt], name: &str) -> usize {
    let mut n = 0;
    for s in body {
        php::visit_stmt(s, &mut |e| {
            if let Expr::Assign { target, .. } = e {
                php::visit_expr(target, &mut |t| {
                    n += usize::from(matches!(t, Expr::Var(v) if v == name));
                });
            }
        });
    }
    n
}

/// What `body` does with `$var`: `plain` says of a property whether it is another column or a
/// relation, `resource` of a class whether it is a resource that doesn't read the column.
fn uses(
    body: &[Stmt],
    var: &str,
    plain: &dyn Fn(&str) -> bool,
    resource: &dyn Fn(&str) -> bool,
) -> Uses {
    let is = |e: &Expr| matches!(e, Expr::Var(v) if v == var);
    let mut out = Uses::default();
    let (mut all, mut known) = (0_usize, 0_usize);
    for s in body {
        match s {
            Stmt::Return(_, Some(e)) if is(e) => {
                out.json = true;
                known += 1;
            }
            // What such a call gives is the model again, or how the write went.
            Stmt::Expr(_, Expr::MethodCall { object, method, .. })
                if is(object) && matches!(method.as_str(), "load" | "loadMissing" | "update") =>
            {
                known += 1;
            }
            Stmt::Expr(_, Expr::Assign { target, .. }) if is(target) => known += 1,
            _ => {}
        }
        php::visit_stmt(s, &mut |e| match e {
            Expr::Prop { object, name, .. } if is(object) && plain(name) => known += 1,
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => {
                if is(object) && method == "getAttributes" && args.is_empty() {
                    out.raw = true;
                    known += 1;
                }
                if method == "json"
                    && matches!(&**object, Expr::Call(f, a) if f == "response" && a.is_empty())
                    && Expr::positional(args, 0).is_some_and(is)
                {
                    out.json = true;
                    known += 1;
                }
            }
            Expr::New { class, args } if matches!(args.as_slice(), [a] if is(&a.value)) => {
                known += usize::from(resource(class));
            }
            Expr::Call(f, _) if f == "compact" || f == "get_defined_vars" => out.other = true,
            Expr::Closure(c) if !c.arrow && c.uses.iter().any(|v| v == var) => out.other = true,
            e if is(e) => all += 1,
            _ => {}
        });
    }
    out.other |= all != known;
    out
}

impl T<'_, '_> {
    /// The model a statement of the body itself writes, and whether it is made by a `create()`
    /// into a variable that is set nowhere else.
    pub(super) fn write_of(&self, s: &Stmt) -> Option<(String, bool)> {
        let body = self.php_body.as_ref()?;
        let (var, create) = written(s)?;
        if !body.contains(s) {
            return None;
        }
        Some((var.to_owned(), create && assignments(body, var) == 1))
    }

    /// Whether `$x->name` reads neither `column` nor something the app computes.
    fn plain(m: &ir::Model, column: &str, name: &str) -> bool {
        name != column
            && (m.fields.iter().any(|f| super::app::column_of(f) == name)
                || m.relations.iter().any(|r| r.php_name == name))
    }

    /// Whether a class is a resource of the app that doesn't read `column` of its model.
    fn resource_without(&self, class: &str, m: &ir::Model, column: &str) -> bool {
        if !super::resource::is_resource(self.ctx, class) {
            return false;
        }
        let Some((_, file)) = self.app().and_then(|a| a.facts.class(class)) else {
            return false;
        };
        let Some(c) = file.class(class).filter(|c| c.traits.is_empty()) else {
            return false;
        };
        let this = |e: &Expr| matches!(e, Expr::Var(v) if v == "this");
        let (mut all, mut known) = (0_usize, 0_usize);
        let mut parent = false;
        for s in c.methods.iter().flat_map(|f| &f.body) {
            php::visit_stmt(s, &mut |e| match e {
                Expr::Prop { object, name, .. } if this(object) => {
                    known += usize::from(Self::plain(m, column, name));
                }
                Expr::MethodCall { object, method, .. }
                    if this(object)
                        && matches!(
                            method.as_str(),
                            "when" | "whenLoaded" | "whenCounted" | "whenNotNull" | "mergeWhen"
                        ) =>
                {
                    known += 1;
                }
                Expr::StaticCall { class, .. } if class == "parent" => parent = true,
                e if this(e) => all += 1,
                _ => {}
            });
        }
        !parent && all == known
    }

    /// What the body does with the column of the model this statement writes.
    fn shown_after(&self, m: &ir::Model, column: &str) -> Option<(Uses, Made)> {
        let (var, create) = self.write_to.as_ref()?;
        let body = self.php_body.as_ref()?;
        let found = uses(body, var, &|name| Self::plain(m, column, name), &|class| {
            self.resource_without(class, m, column)
        });
        let updates = |s: &Stmt| {
            matches!(s, Stmt::Expr(_, Expr::MethodCall { object, method, .. })
                if method == "update" && matches!(&**object, Expr::Var(v) if v == var))
        };
        let mut at = body.iter().enumerate().filter(|(_, s)| updates(s));
        let made = match (at.next(), at.next()) {
            // A second write of a created model may set the column again.
            (None, _) if *create => Made::Created,
            (Some((at, _)), None)
                if !create
                    && !self.created.contains_key(&names::ident(var))
                    && assignments(&body[at..], var) == 0
                    && !uses(&body[..at], var, &|_| true, &|_| true).json =>
            {
                Made::Updated
            }
            _ => Made::Other,
        };
        Some((found, made))
    }

    /// How the model's observers see the value a write gives `column`, which PHP's model holds as
    /// the request sent it: a cast to a number converts what is read, not what is set.
    fn observed(&self, m: &ir::Model, column: &str, uncast: bool) -> Observed {
        let kinds = match self.writing {
            Some(kind) => vec![kind],
            None => vec![super::tx::WriteKind::Create, super::tx::WriteKind::Fill],
        };
        // Where the observers can't be told the write itself is a gap.
        let calls = kinds
            .into_iter()
            .flat_map(|kind| self.observer_calls_split(&m.class, kind));
        let calls = calls.flat_map(|(a, b)| [a, b].concat());
        let mut out = Observed::No;
        for (observer, event) in calls {
            let Some(f) = self.find_method(&observer, &event) else {
                continue;
            };
            let Some(p) = f.params.first() else {
                continue;
            };
            let found = uses(
                &f.body,
                &p.name,
                &|name| !uncast && name == column || Self::plain(m, column, name),
                &|_| false,
            );
            let other = found.other && (uncast || self.passes(&f));
            if super::app::reads_raw(&f.body) || found.json || other {
                return Observed::Reads;
            }
            if found.raw {
                if event != "created" {
                    return Observed::Reads;
                }
                out = Observed::Raw;
            }
        }
        out
    }

    /// Whether an observer's method gives its model to code that may read the raw attributes.
    fn passes(&self, f: &php::FunctionLike) -> bool {
        let Some(p) = f.params.first() else {
            return false;
        };
        let given = |args: &[php::Arg]| {
            args.iter()
                .any(|a| matches!(&a.value, Expr::Var(v) if *v == p.name))
        };
        let mut hit = false;
        for s in &f.body {
            php::visit_stmt(s, &mut |e| match e {
                Expr::StaticCall {
                    class,
                    method,
                    args,
                } if given(args) => {
                    hit |= self.find_method(class, method).is_none_or(|g| {
                        super::app::reads_raw(&g.body) || super::app::reads_attributes(&g.body)
                    });
                }
                Expr::MethodCall { args, .. } | Expr::New { args, .. } | Expr::Call(_, args)
                    if given(args) =>
                {
                    hit = true;
                }
                _ => {}
            });
        }
        hit
    }

    /// The JSON of a validated whole number (or its default) as the request sent it, if the array
    /// it is read from never changes. The write itself answers for a key that isn't there, so here
    /// it is null: an answer made after the write must not fail.
    fn as_sent(&self, v: &E, ty: &Ty, any: bool) -> Option<E> {
        let read = match v {
            E::UnwrapOr(l, d) if matches!(**d, E::Int(_)) => &**l,
            E::UnwrapOr(l, d) if any && matches!(**d, E::Bool(_) | E::Str(_)) => &**l,
            v => v,
        };
        let E::InputField(of, _, t, InputRead::Exact, _) = read else {
            return None;
        };
        let whole = *t == Ty::Int || matches!(t, Ty::Opt(i) if **i == Ty::Int);
        let E::Var(from, _) = &**of else {
            return None;
        };
        let body = self.php_body.as_ref()?;
        ((any || whole) && assignments(body, from) <= 1)
            .then(|| self.json(v.clone().input_as(InputRead::Exact, true), ty))
    }

    /// The value a write gives a column, and whether only a value of the column's own type may be
    /// written. A whole number sent as text is written as the number where everything that shows
    /// the model afterwards is told what the request sent (`given`, `raw_given`), or nothing does;
    /// else only a value of the column's own type is.
    pub(super) fn written_value(
        &mut self,
        line: u32,
        m: &ir::Model,
        column: &str,
        value: &Expr,
    ) -> Option<(E, Ty, bool)> {
        let literal = matches!(
            value,
            Expr::Str(_) | Expr::Int(_) | Expr::Bool(_) | Expr::Null
        );
        let cast = self.field_cast(m, column);
        let uncast = matches!(cast, Ok(None));
        // A date or JSON cast converts what is set: the model holds what the cast made.
        let made = matches!(&cast, Ok(Some(c)) if super::app::sets_through_cast(c));
        let observed = if literal || made {
            Observed::No
        } else {
            self.observed(m, column, uncast)
        };
        let mut shown = self.shows_write;
        let mut json = None;
        if shown
            && uncast
            && !literal
            && let Some((found, made)) = self.shown_after(m, column)
            && !found.other
            && !found.raw
        {
            json = found.json.then_some(made).filter(|m| *m != Made::Other);
            shown = found.json;
        }
        let kept = observed != Observed::No;
        let before = std::mem::replace(&mut self.shows_write, shown || kept);
        let read = self.expr(line, value);
        self.shows_write = before;
        let (v, ty) = read?;
        let field = m.fields.iter().find(|f| super::app::column_of(f) == column);
        let converts = field.is_some_and(|f| self.converts(m, f, &ty));
        let sent = self.as_sent(&v, &ty, converts);
        let told = !kept || observed == Observed::Raw && sent.is_some() && self.raw_given.is_some();
        let answered = !(shown && uncast) || json.is_some() && sent.is_some();
        if !(told && answered) {
            return Some((v, ty, true));
        }
        if let Some(sent) = sent {
            match (json, &self.write_to) {
                (Some(Made::Created), _) => {
                    self.given.retain(|(c, _)| c != column);
                    self.given.push((column.to_owned(), sent.clone()));
                }
                (Some(_), Some((var, _))) => {
                    let list = self.refilled.entry(names::ident(var)).or_default();
                    list.retain(|x| x.column != column);
                    list.push(Refill {
                        column: column.to_owned(),
                        value: sent.clone(),
                        sent: None,
                    });
                }
                _ => {}
            }
            if kept && let Some(raw) = &mut self.raw_given {
                raw.retain(|(c, _)| c != column);
                raw.push((column.to_owned(), sent));
            }
        }
        // A column with a conversion of its own takes the value as the request sent it.
        let v = if converts { v } else { v.for_column() };
        Some((v, ty, false))
    }

    /// `$count = $data['count'] ?? 1;`: PHP's variable holds what the request sent. Where the body
    /// only puts it into arrays, each of them reads the value itself, as its place needs it.
    pub(super) fn stands_for(&mut self, s: &Stmt, name: &str, v: &E, ty: &Ty) -> bool {
        let Some(body) = &self.php_body else {
            return false;
        };
        if !body.contains(s) || self.as_sent(v, ty, false).is_none() {
            return false;
        }
        let is = |e: &Expr| matches!(e, Expr::Var(x) if x == name);
        let (mut all, mut items, mut hidden) = (0_usize, 0_usize, false);
        for s in body {
            php::visit_stmt(s, &mut |e| match e {
                Expr::Array(list) => {
                    items += list.iter().filter(|i| !i.spread && is(&i.value)).count();
                }
                Expr::Closure(c) => hidden |= c.uses.iter().any(|x| x == name),
                Expr::Call(f, _) if f == "compact" || f == "get_defined_vars" => hidden = true,
                e if is(e) => all += 1,
                _ => {}
            });
        }
        if hidden || all != items + 1 {
            return false;
        }
        self.stand_ins
            .insert(names::ident(name), (v.clone(), ty.clone()));
        true
    }

    /// The attributes an observed create was sent, bound before it, and the names its raw
    /// attributes read them by.
    pub(super) fn bind_given(&mut self, raw: &mut super::RawAttrs, not: &[String]) {
        let given = self.raw_given.take().unwrap_or_default();
        for (column, v) in given {
            if not.contains(&column) {
                continue;
            }
            if let Some(held) = raw.iter_mut().find(|(c, _, _)| *c == column) {
                *held = (column.clone(), given_var(&column), "given_json");
                self.given_lets.push((given_var(&column), v));
            }
        }
    }

    /// After an `update()` of `$var`: a key the request may have left out keeps the row's value.
    /// `false` when whether a column was set isn't known from the request.
    pub(super) fn refill_sent(&mut self, var: &str, m: &ir::Model, sent: &[(String, E)]) -> bool {
        for x in self
            .refilled
            .get_mut(&names::ident(var))
            .into_iter()
            .flatten()
        {
            let field = m
                .fields
                .iter()
                .find(|f| super::app::column_of(f) == x.column);
            let has = field.and_then(|f| sent.iter().find(|(name, _)| *name == f.name));
            if let Some((_, has)) = has {
                if super::app::fill_changed(has).is_some() {
                    return false;
                }
                x.sent = Some(has.clone());
            }
        }
        true
    }

    /// The JSON of a model an `update()` filled.
    pub(super) fn with_refilled(row: E, refilled: Vec<Refill>) -> E {
        refilled.into_iter().fold(row, |row, x| match x.sent {
            None => Self::with_given(row, vec![(x.column, x.value)]),
            Some(sent) => E::App(Box::new(AppE::Php {
                op: "json_given_sent",
                args: vec![row, E::Str(x.column), x.value, sent],
            })),
        })
    }

    /// The JSON of a created model with the values the request sent for some of its columns.
    pub(super) fn with_given(row: E, given: Vec<(String, E)>) -> E {
        given.into_iter().fold(row, |row, (column, v)| {
            E::App(Box::new(AppE::Php {
                op: "json_given",
                args: vec![row, E::Str(column), v],
            }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(body: &str) -> Uses {
        let file =
            php::parse(format!("<?php\nfunction f($request, $post) {{ {body} }}\n").as_bytes());
        uses(
            &file.functions[0].body,
            "post",
            &|name| name == "title",
            &|class| class.ends_with("Plain"),
        )
    }

    /// Only an answer with the model, or what is known not to read the column, is told apart from
    /// a use that may.
    #[test]
    fn what_a_body_does_with_a_model_is_known_or_other() {
        let make = "$post = Post::create($request->validated());";
        let json = Uses {
            json: true,
            ..Uses::default()
        };
        let other = Uses {
            other: true,
            ..Uses::default()
        };
        for (rest, want) in [
            ("return new Plain($post);", Uses::default()),
            ("return $post->title;", Uses::default()),
            (
                "$post->load('user'); return new Plain($post);",
                Uses::default(),
            ),
            ("return $post;", json),
            ("return response()->json($post, 201);", json),
            ("return new Full($post);", other),
            ("return $post->category_id;", other),
            ("audit($post);", other),
            ("$post->category_id = 3;", other),
            ("return view('x', compact('post'));", other),
            (
                "DB::afterCommit(function () use ($post) { log(1); });",
                other,
            ),
            ("if ($post) { return $post; }", other),
        ] {
            assert_eq!(of(&format!("{make} {rest}")), want, "{rest}");
        }
    }

    #[test]
    fn an_assignment_counts_keys_and_properties() {
        let file = php::parse(b"<?php\nfunction f($d) { $d = g(); $d['a'] = 1; $e = $d; }\n");
        assert_eq!(assignments(&file.functions[0].body, "d"), 2);
        assert_eq!(assignments(&file.functions[0].body, "e"), 1);
    }
}
