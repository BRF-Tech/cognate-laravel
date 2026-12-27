//! What a translated body asks MySQL, checked against what PHP asks it.
//!
//! The same statement with the same bound values in the same session gives the same answer from the
//! same server, so a query needs no measurement of its own. This names the ones where that doesn't
//! hold: a value PHP binds as a number where the generated code would bind its text, rows
//! matched in memory by a key SQL compares by its collation, rows whose order is the server's
//! choice of an index, and what the generated code doesn't write in MySQL's terms yet. Such a
//! statement is a gap: the body answers 501 before its first write.
//!
//! It reads the translated tree, not PHP's source, so a query is seen wherever it came from. Every
//! `match` on a node that may reach the database names each variant: a new one doesn't compile
//! until someone decides.

use std::collections::BTreeSet;

use crate::body::app::{AppCtx, AppE, AppQuery, AppS, QEnd};
use crate::body::console::ConsoleE;
use crate::body::login::LoginE;
use crate::body::walk::{self, Visit};
use crate::body::{E, InputRead, QueryEnd, S, Ty};
use crate::ir::{FieldType, Model, Relation, RelationKind};
use crate::mysql::{integer_column, integer_keys};
use crate::names;
use crate::php::{self, Expr, Stmt};

/// Why a statement isn't translated for MySQL: the gap's construct and evidence.
pub(crate) type Refusal = (&'static str, String);

const NUMBER: &str = "MySQL query of a text column with a value that may be a number";

/// The query methods whose arguments PHP binds in a comparison.
const COMPARES: &[&str] = &[
    "where",
    "orWhere",
    "firstWhere",
    "whereKey",
    "whereIn",
    "whereNotIn",
    "find",
    "findOrFail",
    "firstOrNew",
    "firstOrCreate",
    "updateOrCreate",
    "attempt",
];

/// The variables a query's comparison in `body` reads, by their generated names.
pub(crate) fn compared(body: &[Stmt]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for s in body {
        php::visit_stmt(s, &mut |e| {
            let (Expr::MethodCall { method, args, .. } | Expr::StaticCall { method, args, .. }) = e
            else {
                return;
            };
            if !COMPARES.contains(&method.as_str()) {
                return;
            }
            for a in args {
                php::visit_expr(&a.value, &mut |x| {
                    if let Expr::Var(v) = x {
                        out.insert(names::ident(v));
                    }
                });
            }
        });
    }
    out
}

/// `$name = $request->input('name')`: PHP keeps a JSON number a number and compares a text column
/// with it as one. A variable a query compares is read as the text it is, a number answers 501.
pub(crate) fn read_as_text(stmts: &mut [S], compared: &BTreeSet<String>) {
    for s in stmts {
        match s {
            S::Let { name, value, .. } | S::Assign { name, value }
                if compared.contains(&names::ident(name)) =>
            {
                text_only(value);
            }
            S::LetSome {
                name,
                value,
                otherwise,
                ..
            } => {
                if compared.contains(&names::ident(name)) {
                    text_only(value);
                }
                read_as_text(otherwise, compared);
            }
            S::If {
                branches,
                otherwise,
            } => {
                for (_, body) in branches {
                    read_as_text(body, compared);
                }
                if let Some(body) = otherwise {
                    read_as_text(body, compared);
                }
            }
            _ => {}
        }
    }
}

fn text_only(e: &mut E) {
    match e {
        E::UnwrapOr(a, b) | E::Elvis(a, b, _) => {
            text_only(a);
            text_only(b);
        }
        E::IfElse(_, a, b) => {
            text_only(a);
            text_only(b);
        }
        E::Some(a) => text_only(a),
        E::App(a) if matches!(&**a, AppE::Php { op, .. } if *op != "input_text_or") => {}
        E::Input(_) | E::App(_) => {
            if let Some(raw) = e.input_raw(true) {
                *e = E::App(Box::new(AppE::Php {
                    op: "sent_opt_text",
                    args: vec![raw, E::Bool(true)],
                }));
            }
        }
        _ => {}
    }
}

/// A find of `firstOrCreate()` or `updateOrCreate()`: the values compare a column before they are
/// written to it, so the request's own is taken only as the text it is.
pub(crate) fn find_as_text(e: &mut E) {
    if let E::App(a) = e
        && let AppE::Column { value, .. } = &mut **a
        && let E::App(a) = &mut **value
        && let AppE::Php {
            op: "sent_text" | "sent_opt_text",
            args,
        } = &mut **a
        && let Some(own) = args.last_mut()
    {
        *own = E::Bool(true);
    }
}

/// Whether `e`, of type `t`, is text (or null) in PHP too.
pub(crate) fn is_text(e: &E, t: &Ty, numbers: &BTreeSet<String>) -> bool {
    (*t == Ty::Str || *t == Ty::Opt(Box::new(Ty::Str))) && !may_be_number(e, numbers)
}

/// Whether the text `e` gives may be a number (or a bool) in PHP: the generated code reads it as
/// the text PHP would convert it to, and MySQL compares the two differently.
fn may_be_number(e: &E, numbers: &BTreeSet<String>) -> bool {
    let again = |e: &E| may_be_number(e, numbers);
    let ty = |t: &Ty| match t {
        Ty::Str => false,
        Ty::Opt(t) => **t != Ty::Str,
        _ => true,
    };
    match e {
        E::Str(_)
        | E::Null
        | E::Format(_)
        | E::ToText(_)
        | E::Uuid
        | E::Random(_)
        | E::Trans { .. }
        | E::TransChoice { .. }
        | E::Locale
        | E::DefaultLocale
        | E::Header(_)
        | E::BearerToken
        | E::Sha256(_) => false,
        E::Var(name, t) => ty(t) || numbers.contains(&names::ident(name)),
        E::Field(of, _, t) => ty(t) || held(of, numbers),
        E::InputField(_, _, t, InputRead::Exact | InputRead::Column | InputRead::Raw, _) => ty(t),
        E::SelfField(_, t) => ty(t),
        E::ToJson(x) | E::Some(x) => again(x),
        E::UnwrapOr(a, b) | E::Elvis(a, b, _) | E::IfElse(_, a, b) => again(a) || again(b),
        E::Func(name, args) => {
            !matches!(
                name.as_str(),
                "trim"
                    | "ltrim"
                    | "rtrim"
                    | "strtolower"
                    | "strtoupper"
                    | "mb_strtolower"
                    | "mb_strtoupper"
                    | "ucfirst"
                    | "mb_substr"
                    | "route_param"
            ) && (args.is_empty() || args.iter().any(again))
        }
        E::Service { returns, .. } => *returns != "str",
        E::App(a) => match &**a {
            // Text from the URL, the client's address, and functions PHP declares `: string`.
            AppE::QueryParam(_)
            | AppE::RouteParam(_)
            | AppE::RouteKey(_)
            | AppE::ClientIp
            | AppE::Url(_)
            | AppE::PreferredLanguage(_)
            | AppE::Call { .. } => false,
            AppE::Clock { op: "format", .. } => false,
            AppE::Column { value, .. } => again(value),
            AppE::MatchSome { some, none, .. } => again(some) || again(none),
            AppE::OptChain { of, body } | AppE::OptThen { of, body } => {
                held(of, numbers) || again(body)
            }
            // The column's type is checked with the filter's.
            AppE::OptField { of, json, .. } | AppE::MustField { of, json, .. } => {
                *json || held(of, numbers)
            }
            AppE::Php { op, args } => match *op {
                "key_text" | "strict_text" | "strict_opt_text" | "loose_opt_text"
                | "opt_text_or_empty" | "random_hex" | "format" | "implode" | "none"
                | "loose_text" => false,
                "sent_text" | "sent_opt_text" => args.last() != Some(&E::Bool(true)),
                "must_some" | "must" | "or_else" => args.iter().any(again),
                _ => true,
            },
            _ => true,
        },
        _ => true,
    }
}

/// Whether `e`, a value on its way to a query as PHP has it (`crate::php::int_key` of its JSON), is
/// a number the generated code holds as text.
fn disguised(e: &E, numbers: &BTreeSet<String>) -> bool {
    match e {
        E::Int(_) | E::Float(_) | E::Bool(_) | E::Null => false,
        E::ToJson(x) | E::Some(x) => disguised(x, numbers),
        E::JsonArray(items) => items.iter().any(|x| disguised(x, numbers)),
        E::Var(_, t) | E::Field(_, _, t) | E::InputField(_, _, t, ..) | E::SelfField(_, t)
            if !matches!(t, Ty::Str) && *t != Ty::Opt(Box::new(Ty::Str)) =>
        {
            false
        }
        E::App(a) => match &**a {
            // The request's own values, a list of a column's and one value of a list.
            AppE::Php {
                op: "sent_value" | "sent_or" | "sent_or_int" | "sent_or_list" | "json_get",
                ..
            }
            | AppE::ValidatedJson { .. }
            | AppE::InputValue(_)
            | AppE::Query(_) => false,
            _ => may_be_number(e, numbers),
        },
        _ => may_be_number(e, numbers),
    }
}

/// Whether `of` is a model whose text attributes may hold a number the body set.
fn held(of: &E, numbers: &BTreeSet<String>) -> bool {
    match of {
        E::Var(name, _) => numbers.contains(&names::ident(name)),
        E::App(a) => match &**a {
            AppE::Php {
                op: "must_some",
                args,
            } => args.first().is_some_and(|x| held(x, numbers)),
            _ => false,
        },
        _ => false,
    }
}

/// Whether `e`, on its way to a column, is a number under a text column.
fn number_for_text(e: &E, numbers: &BTreeSet<String>) -> bool {
    match e {
        E::App(a) => match &**a {
            AppE::Column { value, col } => {
                col.ty == FieldType::Text && may_be_number(value, numbers)
            }
            _ => false,
        },
        E::Input(_) => true,
        E::Var(name, Ty::Str) => numbers.contains(&names::ident(name)),
        _ => false,
    }
}

/// Whether a variable given `e` may hold a number where its type says text.
fn loose(e: &E, numbers: &BTreeSet<String>) -> bool {
    let again = |e: &E| loose(e, numbers);
    match e {
        E::Input(_) => true,
        E::Var(name, _) => numbers.contains(&names::ident(name)),
        E::Field(of, _, Ty::Str | Ty::Opt(_)) => held(of, numbers),
        E::Some(x) => again(x),
        E::UnwrapOr(a, b) | E::Elvis(a, b, _) | E::IfElse(_, a, b) => again(a) || again(b),
        E::Func(_, args) => args.iter().any(again) && may_be_number(e, numbers),
        E::Island { binds, .. } => binds.iter().any(|b| again(&b.value)),
        E::App(a) => match &**a {
            AppE::Php { op, args } => match *op {
                "input_text_or" | "where_opt_text" | "bind_text" | "bind_opt_text" => true,
                "sent_text" | "sent_opt_text" => args.last() != Some(&E::Bool(true)),
                _ => args.iter().any(again) && may_be_number(e, numbers),
            },
            AppE::MatchSome { some, none, .. } => again(some) || again(none),
            AppE::OptChain { of, body } | AppE::OptThen { of, body } => {
                held(of, numbers) || again(body)
            }
            AppE::OptField { of, .. } | AppE::MustField { of, .. } => held(of, numbers),
            AppE::Attribute { ty, .. } => matches!(ty, Ty::Str | Ty::Opt(_)),
            AppE::RecordField { .. } => true,
            AppE::Create { fields, sent, .. } => {
                writes_number(pairs(fields).chain(pairs(sent)), numbers)
            }
            AppE::Upsert(u) => writes_number(pairs(&u.find).chain(pairs(&u.values)), numbers),
            _ => false,
        },
        _ => false,
    }
}

fn pairs(list: &[(String, E)]) -> impl Iterator<Item = &E> {
    list.iter().map(|(_, e)| e)
}

fn writes_number<'e>(mut values: impl Iterator<Item = &'e E>, numbers: &BTreeSet<String>) -> bool {
    values.any(|e| number_for_text(e, numbers))
}

/// Adds the variables `stmts` give a text that may be a number, or a model with one, by their
/// generated names. What a loop gives one is there for its next turn.
fn note(stmts: &[S], numbers: &mut BTreeSet<String>) {
    loop {
        let mut found = Vec::new();
        walk::each_call_in_stmts(stmts, &mut |v| {
            if let Visit::Stmt(s) = v
                && let Some(name) = noted(s, numbers)
            {
                found.push(names::ident(name));
            }
        });
        let before = numbers.len();
        numbers.extend(found);
        if numbers.len() == before {
            return;
        }
    }
}

fn noted<'s>(s: &'s S, numbers: &BTreeSet<String>) -> Option<&'s str> {
    let (name, number) = match s {
        S::Let { name, value, .. } | S::Assign { name, value } | S::LetSome { name, value, .. } => {
            (name, loose(value, numbers))
        }
        S::Update { var, fields, .. } => (var, writes_number(pairs(fields), numbers)),
        S::App(a) => match &**a {
            AppS::LetCreated { name, value, .. } => (name, loose(value, numbers)),
            AppS::Write { var, sets, .. } => {
                (var, writes_number(sets.iter().map(|(_, _, e)| e), numbers))
            }
            AppS::SetField { var, value, .. } => (var, number_for_text(value, numbers)),
            AppS::Fill {
                var, sets, sent, ..
            } => (
                var,
                writes_number(sets.iter().map(|(_, e, _)| e).chain(pairs(sent)), numbers),
            ),
            AppS::DraftNew(d) => (&d.var, writes_number(pairs(&d.given), numbers)),
            _ => return None,
        },
        _ => return None,
    };
    number.then_some(name.as_str())
}

/// Why MySQL would answer `stmts` otherwise than PHP, if it may. `numbers`: the variables that
/// hold a text PHP may have as a number, which the statements add to.
pub(crate) fn refused(
    stmts: &[S],
    numbers: &mut BTreeSet<String>,
    app: &AppCtx<'_>,
) -> Option<Refusal> {
    note(stmts, numbers);
    let look = Look { app, numbers };
    let mut found = None;
    walk::each_call_in_stmts(stmts, &mut |v| look.visit(v, &mut found));
    found
}

/// [`refused`] of an expression.
pub(crate) fn refused_value(
    e: &E,
    numbers: &BTreeSet<String>,
    app: &AppCtx<'_>,
) -> Option<Refusal> {
    let look = Look { app, numbers };
    let mut found = None;
    walk::each_call(e, &mut |v| look.visit(v, &mut found));
    found
}

struct Look<'a> {
    app: &'a AppCtx<'a>,
    numbers: &'a BTreeSet<String>,
}

type Check = Result<(), Refusal>;

fn refuse(construct: &'static str, evidence: String) -> Check {
    Err((construct, evidence))
}

impl Look<'_> {
    fn visit(&self, v: Visit<'_>, found: &mut Option<Refusal>) {
        if found.is_some() {
            return;
        }
        let checked = match v {
            Visit::Expr(e) => self.expr(e),
            Visit::Stmt(s) => self.stmt(s),
            Visit::Query(q) => self.query(q),
            Visit::Call { .. }
            | Visit::View(_)
            | Visit::ViewComputed { .. }
            | Visit::Service(_)
            | Visit::Reads(_)
            | Visit::Loads { .. }
            | Visit::Rows(_)
            | Visit::RowsOf { .. }
            | Visit::OwnConnection(_)
            | Visit::Moved(_)
            | Visit::MovedCall(_)
            | Visit::HookCall { .. }
            | Visit::Var(_)
            | Visit::Login
            | Visit::Read(_)
            | Visit::Op { .. }
            | Visit::Dispatch(_)
            | Visit::Http
            | Visit::Leaves(_) => Ok(()),
        };
        *found = checked.err();
    }

    fn model(&self, name: &str) -> Result<&Model, Refusal> {
        self.app.models.get(name).ok_or_else(|| {
            (
                "MySQL query of a model that isn't generated",
                format!("`{name}`"),
            )
        })
    }

    fn text(&self, e: &E, of: impl Fn() -> String) -> Check {
        if may_be_number(e, self.numbers) {
            return refuse(
                NUMBER,
                format!(
                    "{}: PHP binds a number as one, and MySQL then compares the column's text as numbers",
                    of()
                ),
            );
        }
        Ok(())
    }

    /// What a function or a job takes, or a function gives, as PHP has it: a query on the other side
    /// may compare a column with it.
    fn handed<'e>(&self, args: impl Iterator<Item = &'e E>) -> Check {
        for arg in args {
            let text = match arg {
                E::ToJson(x) if !matches!(**x, E::InputField(..)) => Some(&**x),
                E::App(a) => match &**a {
                    AppE::Php {
                        op: "opt_text_json",
                        args,
                    } => args.first(),
                    _ => None,
                },
                _ => None,
            };
            if text.is_some_and(|x| disguised(x, self.numbers)) {
                return refuse(
                    "MySQL call with a value that may be a number, held as text",
                    "PHP hands the number on, and a query may compare it".to_owned(),
                );
            }
        }
        Ok(())
    }

    /// The key a model is found by.
    fn key(&self, model: &str, key: &E) -> Check {
        let m = self.model(model)?;
        match m.fields.iter().find(|f| f.name == "id" || f.key) {
            Some(f) => self.compared(m, &f.name, "eq", key),
            None => refuse(
                "MySQL query by a key the model doesn't map",
                format!("`{model}`"),
            ),
        }
    }

    /// One clause of a query.
    fn compared(&self, m: &Model, field: &str, op: &str, value: &E) -> Check {
        let name = || format!("`{}.{field}`", m.table);
        match op {
            // The relation's key, whose types `T::relation_start` checks. PHP's own `like`.
            "is_null" | "is_not_null" | "eq_raw" | "like" => return Ok(()),
            "is_in_text" | "is_not_in_text" | "is_in_i64" | "is_not_in_i64" | "is_in_i32"
            | "is_not_in_i32" | "is_in_i16" | "is_not_in_i16" => {
                // An integer column reads the text of a number as that number.
                let whole = m.fields.iter().any(|f| {
                    f.name == field
                        && matches!(f.ty, FieldType::I16 | FieldType::I32 | FieldType::I64)
                });
                return if whole {
                    Ok(())
                } else {
                    self.texts(value, name)
                };
            }
            // Bound as PHP binds it: the server compares the same statement's values.
            _ if matches!(value, E::App(a) if matches!(&**a, AppE::Php { op: "int_key", args } if args.first().is_some_and(|x| !disguised(x, self.numbers)))) =>
            {
                return Ok(());
            }
            "eq" | "ne" | "lt" | "le" | "gt" | "ge" => {}
            other => {
                return refuse(
                    "MySQL query with this comparison",
                    format!("{}: `{other}`", name()),
                );
            }
        }
        let Some(f) = m.fields.iter().find(|f| f.name == field) else {
            return refuse("MySQL query of a column the model doesn't map", name());
        };
        match &f.ty {
            FieldType::I16
            | FieldType::I32
            | FieldType::I64
            | FieldType::Bool
            // Compared as doubles, which PHP's text of a float spells too.
            | FieldType::F32
            | FieldType::F64
            | FieldType::Timestamp
            | FieldType::DateTime
            | FieldType::Enum(_) => Ok(()),
            FieldType::Text if !f.json_text => self.text(value, name),
            FieldType::Text
            | FieldType::Uuid
            | FieldType::Decimal
            | FieldType::Json
            | FieldType::Date
            | FieldType::Time
            | FieldType::Bytes
            | FieldType::IpAddr
            | FieldType::PasswordHash
            | FieldType::RememberToken
            | FieldType::MorphType(_) => refuse(
                "MySQL query comparing a column of this type",
                format!("{}: {:?}", name(), f.ty),
            ),
        }
    }

    /// `whereIn()`: the list's values as PHP has them, not a number held as text.
    fn texts(&self, list: &E, of: impl Fn() -> String) -> Check {
        if disguised(list, self.numbers) {
            return refuse(
                "MySQL whereIn() of a text column with values that may be numbers",
                of(),
            );
        }
        Ok(())
    }

    fn query(&self, q: &AppQuery) -> Check {
        let AppQuery {
            model,
            class: _,
            connection,
            filters,
            groups,
            whens,
            order,
            limit: _,
            lock: _,
            with,
            with_rust,
            end,
            guards,
            find_key,
            soft: _,
            soft_with: _,
            counts: _,
        } = q;
        let m = self.model(model)?;
        // A value bound ahead of the query stands in it as that binding.
        let given = |v: &E, more: &[(String, E, Ty)]| -> E {
            let inner = match v {
                E::App(a) => match &**a {
                    AppE::Column { value, .. } => value,
                    _ => v,
                },
                _ => v,
            };
            let E::Var(name, _) = inner else {
                return v.clone();
            };
            if name == crate::body::app::FIND_KEY
                && let Some((key, _)) = find_key
            {
                return key.clone();
            }
            match guards.iter().chain(more).find(|(n, ..)| n == name) {
                Some((_, value, _)) => value.clone(),
                None => v.clone(),
            }
        };
        let clause = |(f, op, v): &(String, &'static str, E), more: &[(String, E, Ty)]| {
            self.compared(m, f, op, &given(v, more))
        };
        for c in filters.iter().chain(groups.iter().flatten()) {
            clause(c, &[])?;
        }
        for when in whens {
            for c in &when.any {
                clause(c, &when.guards)?;
            }
        }
        if with.len() != with_rust.len() {
            return refuse(
                "MySQL load of a relation without its models",
                format!("`{model}`"),
            );
        }
        for path in with_rust {
            self.path(path)?;
        }
        match end {
            QEnd::Get
            | QEnd::First
            | QEnd::FirstOrFail
            | QEnd::Count
            | QEnd::Exists
            | QEnd::Pluck(_)
            | QEnd::PluckCast(..)
            | QEnd::PluckList(_)
            | QEnd::Delete
            | QEnd::Update(_)
            | QEnd::MySqlUpsert(_)
            | QEnd::Page(..) => Ok(()),
            QEnd::Find(key, _) => self.key(model, &given(key, &[])),
            QEnd::GetFields(_, true) if connection.is_none() => Ok(()),
            QEnd::GetFields(..) => self.fields(m, order, filters),
        }
    }

    /// `get(['name'])` where the generated query selects every column: PHP selects these alone,
    /// which an index may hold, and the rows then come in the index's order.
    fn fields(
        &self,
        m: &Model,
        order: &[(String, bool)],
        filters: &[(String, &'static str, E)],
    ) -> Check {
        let key = |name: &String| {
            m.fields
                .iter()
                .any(|f| f.name == *name && (f.name == "id" || f.key))
        };
        if order.iter().any(|(f, _)| key(f))
            || filters.iter().any(|(f, op, _)| *op == "eq" && key(f))
        {
            return Ok(());
        }
        refuse(
            "MySQL get() of some columns without an order by the key",
            format!(
                "`{}`: PHP's rows may come in the order of an index",
                m.table
            ),
        )
    }

    /// A relation path loaded for many models at once: rows are matched to their models by the
    /// exact key, in PHP too, so the two columns only have to be of one kind.
    fn path(&self, path: &[(String, String)]) -> Check {
        for (model, field) in path {
            let m = self.model(model)?;
            let joined = m
                .relations
                .iter()
                .find(|r| r.field == *field)
                .is_some_and(|r| self.joins(m, r));
            if !joined {
                return refuse(
                    "MySQL relation whose keys are of different types",
                    format!("`{model}::{field}`"),
                );
            }
        }
        Ok(())
    }

    fn joins(&self, owner: &Model, r: &Relation) -> bool {
        match r.kind {
            RelationKind::BelongsTo => same_kind(self.app, r, owner, &r.target),
            RelationKind::HasOne | RelationKind::HasMany => {
                r.keys.as_ref().is_some_and(|(foreign, local)| {
                    self.app.models.get(&r.target).is_some_and(|child| {
                        integer_column(child, foreign) == integer_column(owner, local)
                    })
                })
            }
            RelationKind::BelongsToMany
            | RelationKind::MorphTo
            | RelationKind::MorphMany
            | RelationKind::MorphOne => integer_keys(owner, r, &self.app.models),
        }
    }

    fn stmt(&self, s: &S) -> Check {
        match s {
            // The model's own row, by its key, with the columns' own values.
            S::Update { .. } => Ok(()),
            S::InTenant { .. } | S::EndTenant(_) => Ok(()),
            S::PackageCall {
                service, method, ..
            } => refuse(
                "MySQL write of a package",
                format!("`{service}::{method}()`"),
            ),
            S::App(a) => match &**a {
                AppS::Write { .. }
                | AppS::Save { .. }
                | AppS::Refresh { .. }
                | AppS::Fill { .. }
                | AppS::DraftNew(_)
                | AppS::DraftSave(_)
                | AppS::LetCreated { .. }
                | AppS::Transaction { .. }
                | AppS::InTenant { .. } => Ok(()),
                // The queue's own tables, whose statements the framework writes for MySQL.
                AppS::Dispatch { fields, .. } => self.handed(pairs(fields)),
                AppS::Return(value) => self.handed(std::iter::once(value)),
                AppS::Throw(_)
                | AppS::ReturnResponse(_)
                | AppS::SetRequestLocale(_)
                | AppS::MergeInput(_)
                | AppS::ReturnVoid
                | AppS::Effect(_)
                | AppS::Declare { .. }
                | AppS::SetField { .. }
                | AppS::Snapshot { .. }
                | AppS::Try(_)
                | AppS::ForEachJson(_)
                | AppS::JsonSet { .. }
                | AppS::While { .. }
                | AppS::MustSome { .. } => Ok(()),
            },
            S::Let { .. }
            | S::Assign { .. }
            | S::If { .. }
            | S::ForEach { .. }
            | S::Return(_)
            | S::Abort(_)
            | S::Expr(_)
            | S::ReturnUnit
            | S::ReturnValue(_)
            | S::ReturnCode(_)
            | S::ConsoleLine(_)
            | S::SetLocale(_)
            | S::AbortWith(..)
            | S::LetSome { .. }
            | S::Next
            | S::NextInto { .. }
            | S::SetHeader { .. }
            | S::RemoveHeader { .. }
            | S::ReturnNextResponse(_)
            | S::SetAttribute(..)
            | S::Worker(_)
            | S::Island { .. }
            | S::NotTranslated(_)
            | S::SessionWrite(_) => Ok(()),
        }
    }

    fn expr(&self, e: &E) -> Check {
        match e {
            E::FindOrFail { model, key, .. } | E::Find { model, key } => self.found(model, key),
            E::FindJson {
                model,
                key,
                int: None,
            } => self.text(key, || format!("`{model}`'s key")),
            // Bound as the text it is.
            E::FindJson { int: Some(_), .. } => Ok(()),
            E::Bind { model, column, .. } => {
                let m = self.model(model)?;
                let f = m.fields.iter().find(|f| match column {
                    Some(c) => f.name == *c,
                    None => f.name == "id" || f.key,
                });
                match f {
                    Some(f)
                        if matches!(f.ty, FieldType::I16 | FieldType::I32 | FieldType::I64)
                            || (f.ty == FieldType::Text && !f.json_text) =>
                    {
                        Ok(())
                    }
                    _ => refuse(
                        "MySQL route model binding by a column of this type",
                        format!("`{model}`"),
                    ),
                }
            }
            E::All { model } => self.model(model).map(|_| ()),
            E::Query {
                model,
                class: _,
                filters,
                order,
                limit: _,
                terminal,
            } => {
                let m = self.model(model)?;
                for (f, op, v) in filters {
                    self.typed(m, f, v)?;
                    self.compared(m, f, op, v)?;
                }
                match terminal {
                    QueryEnd::Get
                    | QueryEnd::First
                    | QueryEnd::FirstOrFail
                    | QueryEnd::Count
                    | QueryEnd::Exists => Ok(()),
                    QueryEnd::GetFields(_) => self.fields(m, order, filters),
                }
            }
            E::Load { paths, .. } => paths.iter().try_for_each(|p| self.path(p)),
            // A relation between models of one connection compares the same two columns there.
            E::OnConnection(_, x) => match &**x {
                E::App(a) if matches!(**a, AppE::Related { .. }) => self.app(a),
                _ => Ok(()),
            },
            E::App(a) => self.app(a),
            E::Console(c) => match &**c {
                ConsoleE::PackageWrite {
                    service, method, ..
                } => refuse(
                    "MySQL write of a package",
                    format!("`{service}::{method}()`"),
                ),
                // PHP's own cache table: a row is matched by its exact key there too.
                ConsoleE::CacheRemember { .. }
                | ConsoleE::CacheForget(_)
                | ConsoleE::PhpJson(_)
                | ConsoleE::ObjEntries { .. }
                | ConsoleE::EntryPart(..)
                | ConsoleE::Random { .. }
                | ConsoleE::GroupBy { .. }
                | ConsoleE::GroupGet { .. }
                | ConsoleE::SortBy { .. }
                | ConsoleE::Central
                | ConsoleE::EnumValue { .. } => Ok(()),
            },
            E::Str(_)
            | E::Int(_)
            | E::Float(_)
            | E::Bool(_)
            | E::Null
            | E::Var(..)
            | E::JsonObject(_)
            | E::JsonArray(_)
            | E::ToJson(_)
            | E::Format(_)
            | E::Binary(..)
            | E::Not(_)
            | E::Field(..)
            | E::InputField(..)
            | E::Uuid
            | E::ToText(_)
            | E::IfElse(..)
            | E::UnwrapOr(..)
            | E::Func(..)
            | E::JsonResponse { .. }
            | E::Text { .. }
            | E::Redirect { .. }
            | E::NoContent
            | E::Some(_)
            | E::View { .. }
            | E::ViewComputed { .. }
            | E::Random(_)
            | E::SelfField(..)
            | E::Trans { .. }
            | E::TransChoice { .. }
            | E::Locale
            | E::DefaultLocale
            | E::Header(_)
            | E::BearerToken
            | E::Elvis(..)
            | E::IsNull(..)
            | E::FieldIsNull { .. }
            | E::Sha256(_)
            | E::Now
            | E::Input(_)
            | E::JsonTruthy(_)
            | E::JsonGet { .. }
            | E::Service { .. }
            | E::Worker(_)
            | E::Http(_)
            | E::Island { .. } => Ok(()),
        }
    }

    /// `Model::find($key)` of the key's own type.
    fn found(&self, model: &str, key: &E) -> Check {
        let m = self.model(model)?;
        if let Some(f) = m.fields.iter().find(|f| f.name == "id" || f.key) {
            self.typed(m, &f.name, key)?;
        }
        self.key(model, key)
    }

    /// The rules of a query without the app's own don't convert a value to its column's type.
    fn typed(&self, m: &Model, field: &str, value: &E) -> Check {
        let of = |t: &Ty| match t {
            Ty::Opt(t) => (**t).clone(),
            t => t.clone(),
        };
        let given = match value {
            E::Int(_) => Ty::Int,
            E::Bool(_) => Ty::Bool,
            E::Now => Ty::Time,
            E::Var(_, t) | E::Field(_, _, t) | E::InputField(_, _, t, _, _) => of(t),
            // Whether it is a text is asked where the column is one.
            _ => Ty::Str,
        };
        let fits = match m.fields.iter().find(|f| f.name == field).map(|f| &f.ty) {
            Some(FieldType::I16 | FieldType::I32 | FieldType::I64) => given == Ty::Int,
            Some(FieldType::Bool) => given == Ty::Bool,
            Some(FieldType::Timestamp | FieldType::DateTime) => given == Ty::Time,
            _ => true,
        };
        if fits {
            return Ok(());
        }
        refuse(
            "MySQL query with a value of another type than the column",
            format!("`{}.{field}`", m.table),
        )
    }

    fn app(&self, a: &AppE) -> Check {
        match a {
            // `Visit::Query` has its clauses.
            AppE::Query(_) => Ok(()),
            AppE::Login(l) => match l {
                LoginE::Attempt { login, .. } => {
                    self.text(login, || "`Auth::attempt()`'s email".to_owned())
                }
                LoginE::User { .. }
                | LoginE::IssueToken { .. }
                | LoginE::ForgetToken
                | LoginE::Login { .. }
                | LoginE::Logout { .. }
                | LoginE::May { .. }
                | LoginE::Session(_) => Ok(()),
            },
            // One model's relation, by a query of its own as PHP's.
            AppE::Related {
                target,
                kind,
                fk,
                other,
                ..
            } => {
                let mixed = self.app.models.values().any(|m| {
                    m.relations.iter().any(|r| {
                        r.kind == *kind
                            && r.target == *target
                            && named(m, &self.app.models, r, fk, other)
                            && !self.joins(m, r)
                    })
                });
                if mixed {
                    return refuse(
                        "MySQL relation whose keys are of different types",
                        format!("`{target}` by `{fk}`"),
                    );
                }
                Ok(())
            }
            AppE::ViewLoad { paths, .. } => paths.iter().try_for_each(|p| self.path(p)),
            AppE::Upsert(u) => {
                let m = self.model(&u.model)?;
                for (f, v) in &u.find {
                    let raw = matches!(v, E::App(a) if matches!(&**a, AppE::Column { value, .. } if matches!(&**value, E::Field(of, ..) if !held(of, self.numbers))));
                    if !raw {
                        self.compared(m, f, "eq", v)?;
                    }
                }
                Ok(())
            }
            AppE::Create { .. } | AppE::Fresh { .. } => Ok(()),
            AppE::Validated { .. } | AppE::ValidatedJson { .. } => Ok(()),
            AppE::GuardUser { .. } | AppE::GuardUserGet { .. } | AppE::PhpGuard { .. } => Ok(()),
            // A many-to-many relation's ids are integers on both targets (`pivot_*`).
            AppE::Php { .. } => Ok(()),
            AppE::Call { args, .. } => self.handed(args.iter()),
            AppE::ModelColl(_)
            | AppE::RawAttributes { .. }
            | AppE::MatchSome { .. }
            | AppE::Attribute { .. }
            | AppE::HasAttribute(_)
            | AppE::QueryParam(_)
            | AppE::RouteParam(_)
            | AppE::RouteKey(_)
            | AppE::ClientIp
            | AppE::Url(_)
            | AppE::Upload(_)
            | AppE::ValidatedPick { .. }
            | AppE::NoneOf(_)
            | AppE::Booted { .. }
            | AppE::ClassDispatch { .. }
            | AppE::InputValue(_)
            | AppE::PageState { .. }
            | AppE::RecordNew { .. }
            | AppE::RecordField { .. }
            | AppE::Exception(_)
            | AppE::Rethrow(_)
            | AppE::OptField { .. }
            | AppE::MustField { .. }
            | AppE::Widen(..)
            | AppE::Loaded { .. }
            | AppE::Held { .. }
            | AppE::RefMut { .. }
            | AppE::Column { .. }
            | AppE::MapModels { .. }
            | AppE::PreferredLanguage(_)
            | AppE::OptChain { .. }
            | AppE::OptThen { .. }
            | AppE::Clock { .. }
            | AppE::Exc(_)
            | AppE::Coll(_) => Ok(()),
        }
    }
}

/// Whether a belongs-to's two columns are both integers or both not.
fn same_kind(app: &AppCtx<'_>, r: &Relation, owner: &Model, target: &str) -> bool {
    r.keys.as_ref().is_some_and(|(foreign, key)| {
        app.models
            .get(target)
            .is_some_and(|m| integer_column(owner, foreign) == integer_column(m, key))
    })
}

/// Whether the keys of `r`, a relation of `m`, are the fields `fk` and `other` of
/// `AppE::Related`.
fn named(
    m: &Model,
    models: &std::collections::BTreeMap<String, Model>,
    r: &Relation,
    fk: &str,
    other: &str,
) -> bool {
    let column = |m: &Model, field: &str| {
        m.fields
            .iter()
            .find(|f| f.name == field)
            .map(|f| f.column.clone().unwrap_or_else(|| f.name.clone()))
    };
    let (Some((foreign, key)), Some(target)) = (&r.keys, models.get(&r.target)) else {
        return false;
    };
    let (child, parent) = if r.kind == RelationKind::BelongsTo {
        (m, target)
    } else {
        (target, m)
    };
    column(child, fk).as_ref() == Some(foreign) && column(parent, other).as_ref() == Some(key)
}

/// Whether a query of the relation `r` of `owner` compares two columns of one kind.
pub(crate) fn relation_joins(app: &AppCtx<'_>, owner: &Model, r: &Relation) -> bool {
    let numbers = BTreeSet::new();
    let look = Look {
        app,
        numbers: &numbers,
    };
    look.joins(owner, r)
}
