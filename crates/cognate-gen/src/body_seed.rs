//! Rules a seeding command needs (generators v0.12): a property the class declares with a literal
//! default and never writes, read as that literal (`private array $names = ['a', 'b'];` then
//! `$this->names[..]`).
//!
//! PHP gives each object its own copy of a property's default; a method that never writes the
//! property (no assignment to it or into it, no `unset()`, no reference, no call that could
//! take it by reference) reads the default on every call, so the literal is the value.

use super::{E, Mode, T, Ty};
use crate::php::{self, Expr, Stmt, UnOp, Visibility};

/// Functions that only read the array they are given.
const READS_ONLY: &[&str] = &[
    "array_rand",
    "count",
    "sizeof",
    "in_array",
    "array_key_exists",
    "implode",
    "join",
    "array_keys",
    "array_values",
    "array_key_first",
    "array_key_last",
];

/// Whether `e` is a literal (scalars, arrays of literals).
fn literal(e: &Expr) -> bool {
    match e {
        Expr::Str(_) | Expr::Int(_) | Expr::Float(_) | Expr::Bool(_) | Expr::Null => true,
        Expr::Array(items) => items
            .iter()
            .all(|i| !i.spread && i.key.as_ref().is_none_or(literal) && literal(&i.value)),
        _ => false,
    }
}

/// Whether `e` is `$this->name`, or an element of it (`$this->name[..][..]`).
fn rooted(e: &Expr, name: &str) -> bool {
    let mut t = e;
    while let Expr::Index(base, _) = t {
        t = base;
    }
    matches!(t, Expr::Prop { object, name: n, .. } if php::is_this(object) && n == name)
}

/// Whether a method body may change `$this->name`: an assignment to it or into it, `++`/`--`,
/// `unset()`, a reference to it, a `foreach` by reference over it, or passing it to a call that
/// isn't one of [`READS_ONLY`] (it could take it by reference).
fn writes(body: &[Stmt], name: &str) -> bool {
    let mut hit = false;
    for s in body {
        if let Stmt::Unset(_, es) = s
            && es.iter().any(|e| rooted(e, name))
        {
            hit = true;
        }
        if let Stmt::Foreach { subject, value, .. } = s
            && rooted(subject, name)
            && matches!(value, Expr::Unary(UnOp::Reference, _))
        {
            hit = true;
        }
        php::visit_stmt(s, &mut |e| match e {
            Expr::Assign { target, .. } if rooted(target, name) => hit = true,
            Expr::Unary(
                UnOp::Reference | UnOp::PreInc | UnOp::PreDec | UnOp::PostInc | UnOp::PostDec,
                x,
            ) if rooted(x, name) => hit = true,
            Expr::Call(f, args)
                if !READS_ONLY.contains(&f.as_str())
                    && args.iter().any(|a| rooted(&a.value, name)) =>
            {
                hit = true
            }
            Expr::VarCall(_, args)
            | Expr::MethodCall { args, .. }
            | Expr::StaticCall { args, .. }
            | Expr::VarStaticCall { args, .. }
            | Expr::New { args, .. }
                if args.iter().any(|a| rooted(&a.value, name)) =>
            {
                hit = true
            }
            _ => {}
        });
        // Nested blocks: `visit_stmt` reaches their expressions, not their `unset`/`foreach`.
        let nested: Vec<&[Stmt]> = match s {
            Stmt::If {
                branches,
                otherwise,
                ..
            } => branches
                .iter()
                .map(|(_, b)| b.as_slice())
                .chain(otherwise.iter().map(|o| o.as_slice()))
                .collect(),
            Stmt::Foreach { body, .. } | Stmt::While { body, .. } => vec![body.as_slice()],
            Stmt::Try {
                body,
                catches,
                finally,
                ..
            } => std::iter::once(body.as_slice())
                .chain(catches.iter().map(|c| c.body.as_slice()))
                .chain(finally.iter().map(|f| f.as_slice()))
                .collect(),
            _ => Vec::new(),
        };
        if nested.iter().any(|b| writes(b, name)) {
            hit = true;
        }
    }
    hit
}

impl T<'_, '_> {
    /// `$this->name` of a property its class declares with a literal default and no method of
    /// the class (or of a trait it uses) writes: the literal. `None` when it isn't one.
    pub(super) fn seed_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Prop {
            object,
            name,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        if !php::is_this(object) || self.ctx.this_props.contains_key(name) {
            return None;
        }
        let app = self.ctx.app?;
        let class = self.ctx.class.clone()?;
        let (_, parsed) = app.facts.class(&class)?;
        let c = parsed.class(&class)?;
        let p = c.property(name)?;
        let default = p.default.as_ref()?;
        // A subclass may declare the property again with another default: a private property,
        // or a command (the container builds the command class itself).
        let own_slot = p.visibility == Visibility::Private || self.ctx.mode == Mode::Command;
        if p.is_static || p.readonly || !own_slot || !literal(default) {
            return None;
        }
        let mut trait_files = Vec::new();
        for t in &c.traits {
            if let Some((_, tp)) = app.facts.class(t) {
                trait_files.push((t.clone(), tp));
            }
        }
        let mut methods: Vec<&php::FunctionLike> = c.methods.iter().collect();
        for (t, tp) in &trait_files {
            methods.extend(tp.class(t)?.methods.iter());
        }
        if methods.iter().any(|m| writes(&m.body, name)) {
            return None;
        }
        let default = default.clone();
        Some(self.expr(line, &default))
    }
}
