//! A local scope with parameters: its body as one call runs it, each parameter replaced by what
//! the call passes.
//!
//! PHP evaluates an argument once, before the scope runs; the body here reads it where the
//! parameter stands, once per use. So only a value that reads the same each time is taken, and a
//! point in time (`now()->subDay()`) by a scope that uses it once. PHP converts an argument to a
//! scalar type hint, or refuses it: a value of another type than its hint's is a gap.

use super::{T, Ty};
use crate::php::{self, Arg, Expr, FunctionLike, Stmt};
use crate::report::GapClass;

/// The gap of a scope called with arguments the generated query can't carry.
const SCOPE_ARGS: &str = "local scope with parameters";

/// `auth()->user()`, `Auth::id()`, `$request->user()`: the same one for the whole query.
fn logged_in(e: &Expr) -> bool {
    match e {
        Expr::MethodCall {
            object,
            method,
            args,
            ..
        } => {
            args.is_empty()
                && match &**object {
                    Expr::Var(_) => method == "user",
                    Expr::Call(f, a) => {
                        (f == "auth" && a.is_empty() && matches!(method.as_str(), "id" | "user"))
                            || (f == "request" && a.is_empty() && method == "user")
                    }
                    _ => false,
                }
        }
        Expr::StaticCall {
            class,
            method,
            args,
        } => {
            args.is_empty()
                && matches!(
                    class.as_str(),
                    "Auth" | "Illuminate\\Support\\Facades\\Auth"
                )
                && matches!(method.as_str(), "id" | "user")
        }
        _ => false,
    }
}

/// Whether PHP gives the same value for an argument each time it is read.
fn stays(e: &Expr) -> bool {
    match e {
        Expr::Float(_) => true,
        Expr::Unary(_, x) => stays(x),
        // `self` and `static` name another class in the scope than at the call.
        Expr::ClassConst(class, _) | Expr::ClassName(class) => {
            !matches!(class.as_str(), "self" | "static" | "parent")
        }
        Expr::Array(items) => items
            .iter()
            .all(|i| !i.spread && i.key.as_ref().is_none_or(stays) && stays(&i.value)),
        Expr::Prop { object, .. } => logged_in(object) || super::when::read_again(e),
        e => logged_in(e) || super::when::read_again(e),
    }
}

/// `now()->subDays(7)`, `today()`: read once, it is what PHP passes.
fn moment(e: &Expr) -> bool {
    match e {
        Expr::Call(f, args) => matches!(f.as_str(), "now" | "today") && args.is_empty(),
        Expr::MethodCall {
            object,
            args,
            nullsafe: false,
            ..
        } => moment(object) && args.iter().all(|a| stays(&a.value)),
        _ => false,
    }
}

/// The variables an expression reads, closures' bodies included.
fn variables(e: &Expr) -> Vec<String> {
    let mut out = Vec::new();
    php::visit_expr(e, &mut |x| {
        if let Expr::Var(v) = x
            && v != "this"
        {
            out.push(v.clone());
        }
    });
    out
}

/// Whether a value of type `ty` passes a parameter's type hint as it is.
fn fits(hint: &str, nullable: bool, ty: &Ty) -> bool {
    if hint == "mixed" {
        return true;
    }
    match ty {
        Ty::Null => nullable,
        Ty::Opt(t) => nullable && fits(hint, false, t),
        Ty::OptModel(_) => nullable && !scalar(hint),
        Ty::Str => hint == "string",
        Ty::Int => hint == "int",
        Ty::Float => hint == "float",
        Ty::Bool => hint == "bool",
        Ty::Json => hint == "array",
        _ => !scalar(hint),
    }
}

fn scalar(hint: &str) -> bool {
    matches!(
        hint,
        "string" | "int" | "float" | "bool" | "array" | "iterable" | "callable" | "true" | "false"
    )
}

/// What no PHP variable is named: a parameter to fill in, and a closure's own of the same name.
const FILL: &str = "cognate scope ";
const OWN: &str = "cognate own ";

/// Marks each read of a parameter in `s`, and each closure's own variable that hides one.
/// `inside`: the variables of the closures around; `taken`: one of them would hide a variable an
/// argument reads.
fn mark(s: &mut Stmt, given: &[(String, Expr)], inside: &[String], taken: &mut bool) {
    php::rewrite_stmt(s, &mut |e| match e {
        Expr::Var(v) => {
            if let Some((_, value)) = given.iter().find(|(n, _)| n == v) {
                if inside.contains(v) {
                    *v = format!("{OWN}{v}");
                } else {
                    *taken |= variables(value).iter().any(|x| inside.contains(x));
                    *v = format!("{FILL}{v}");
                }
            }
        }
        // The body is marked here, so the visit that goes on into it finds nothing left.
        Expr::Closure(c) => {
            // `function () use (..)` has what it names; an arrow function has what is around it.
            let mut has: Vec<String> = inside
                .iter()
                .filter(|i| c.arrow || c.uses.contains(i))
                .cloned()
                .collect();
            for u in &mut c.uses {
                if given.iter().any(|(n, _)| n == u) {
                    let hidden = inside.contains(u);
                    *u = format!("{}{u}", if hidden { OWN } else { FILL });
                }
            }
            has.extend(c.params.iter().map(|p| p.name.clone()));
            for s in &mut c.body {
                mark(s, given, &has, taken);
            }
        }
        _ => {}
    });
}

/// Puts the arguments where [`mark`] marked their parameters.
fn fill(s: &mut Stmt, given: &[(String, Expr)]) {
    let value = |v: &str| {
        let name = v.strip_prefix(FILL)?;
        Some(&given.iter().find(|(n, _)| n == name)?.1)
    };
    php::rewrite_stmt(s, &mut |e| {
        let filled = match e {
            Expr::Var(v) => {
                if let Some(own) = v.strip_prefix(OWN) {
                    *v = own.to_owned();
                    return;
                }
                value(v).cloned()
            }
            Expr::Closure(c) => {
                for u in std::mem::take(&mut c.uses) {
                    match value(&u) {
                        Some(e) => c.uses.extend(variables(e)),
                        None => c.uses.push(u.strip_prefix(OWN).unwrap_or(&u).to_owned()),
                    }
                }
                None
            }
            _ => None,
        };
        if let Some(value) = filled {
            *e = value;
        }
    });
}

impl T<'_, '_> {
    /// The body of the scope `f` as the call with `args` runs it; `None` with a gap.
    pub(super) fn scope_body(
        &mut self,
        line: u32,
        f: &FunctionLike,
        args: &[Arg],
    ) -> Option<Vec<Stmt>> {
        let refuse = |t: &mut Self, why: &str| -> Option<Vec<Stmt>> {
            let shown = format!("`{}`: {why}", f.name);
            t.gap(line, GapClass::NotYet, SCOPE_ARGS, shown);
            None
        };
        let Some((query, params)) = f.params.split_first() else {
            return refuse(self, "it takes no query");
        };
        if params.is_empty() && args.is_empty() {
            return Some(f.body.clone());
        }
        if f.params.iter().any(|p| p.variadic || p.by_ref) {
            return refuse(self, "a parameter of any number of values, or by reference");
        }
        if args.len() > params.len() || args.iter().any(|a| a.name.is_some() || a.spread) {
            return refuse(
                self,
                "arguments that don't follow its parameters one by one",
            );
        }
        let mut sets = params.iter().any(|p| p.name == query.name);
        for s in &f.body {
            php::visit_stmt(s, &mut |e| sets |= matches!(e, Expr::Assign { .. }));
        }
        if sets {
            return refuse(self, "a variable set in its body");
        }
        let known: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
        let mut unknown = None;
        for s in &f.body {
            php::for_each_expr_in_stmt(s, &mut |e| {
                if unknown.is_none() {
                    unknown = super::when::unknown_variable(e, Some(&known));
                }
            });
        }
        if let Some(v) = unknown {
            return refuse(self, &format!("`${v}` isn't a variable it has"));
        }
        let mut given: Vec<(String, Expr)> = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let value = match (args.get(i), &p.default) {
                (Some(a), _) => a.value.clone(),
                (None, Some(d)) => {
                    given.push((p.name.clone(), d.clone()));
                    continue;
                }
                (None, None) => return refuse(self, "a call without all of its arguments"),
            };
            let mut uses = 0;
            for s in &f.body {
                php::visit_stmt(s, &mut |e| {
                    uses += usize::from(matches!(e, Expr::Var(v) if *v == p.name));
                });
            }
            if !(stays(&value) || uses == 1 && moment(&value)) {
                return refuse(self, "an argument that may differ each time it is read");
            }
            if let Some(hint) = &p.hint
                && !matches!(value, Expr::ClassConst(..))
            {
                let (_, ty) = self.expr(line, &value)?;
                if !fits(hint, p.nullable, &ty) {
                    return refuse(
                        self,
                        &format!(
                            "an argument that isn't known to be a {hint} for `${}`",
                            p.name
                        ),
                    );
                }
            }
            given.push((p.name.clone(), value));
        }
        let mut body = f.body.clone();
        let mut taken = false;
        for s in &mut body {
            mark(s, &given, &[], &mut taken);
            fill(s, &given);
        }
        if taken {
            return refuse(
                self,
                "an argument named like a closure's parameter in its body",
            );
        }
        Some(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(code: &str) -> Expr {
        let file = php::parse(
            format!("<?php\nfunction f($a, $request) {{ return {code}; }}\n").as_bytes(),
        );
        match &file.functions[0].body[0] {
            Stmt::Return(_, Some(e)) => e.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_argument_is_read_again_only_when_it_stays() {
        for (code, same) in [
            ("'x'", true),
            ("-1.5", true),
            ("$a", true),
            ("$a->id", true),
            ("['x', $a]", true),
            ("App\\Kind::Open", true),
            ("auth()->id()", true),
            ("$request->user()->id", true),
            ("$request->input('q')", true),
            ("next_number()", false),
            ("$a->next()", false),
            ("now()", false),
        ] {
            assert_eq!(stays(&value(code)), same, "{code}");
        }
        assert!(moment(&value("now()->subDays(7)")));
        assert!(!moment(&value("now()->subDays(next_number())")));
    }

    #[test]
    fn an_argument_stands_where_its_parameter_is_read() {
        let first = |param: &str, body: &str| {
            let code = format!("<?php\nfunction s($query, ${param}) {{ {body}; }}\n");
            php::parse(code.as_bytes()).functions[0].body[0].clone()
        };
        let filled = |body: &str, given: &str| {
            let mut s = first("x", body);
            let given = [("x".to_owned(), value(given))];
            let mut taken = false;
            mark(&mut s, &given, &[], &mut taken);
            fill(&mut s, &given);
            (!taken).then_some(s)
        };
        for (body, given, out) in [
            ("$query->where('a', $x)", "$a", "$query->where('a', $a)"),
            // An argument named like the parameter it fills.
            ("$query->where('a', $x)", "$x", "$query->where('a', $x)"),
            (
                "$query->where(function ($q) use ($x) { $q->where('a', $x); })",
                "$a->id",
                "$query->where(function ($q) use ($a) { $q->where('a', $a->id); })",
            ),
            // A closure's own variable of the parameter's name.
            (
                "$query->when($x, fn ($q, $x) => $q->where('a', $x))",
                "$a",
                "$query->when($a, fn ($q, $x) => $q->where('a', $x))",
            ),
        ] {
            assert_eq!(
                filled(body, given),
                Some(first("a", out)),
                "{body} with {given}"
            );
        }
        let hides = "$query->where(fn ($a) => $a->where('b', $x))";
        assert_eq!(filled(hides, "$a->id"), None);
    }

    #[test]
    fn a_hint_takes_a_value_of_its_type() {
        let some = |t: Ty| Ty::Opt(Box::new(t));
        for (hint, nullable, ty, fit) in [
            ("string", false, Ty::Str, true),
            ("string", false, Ty::Int, false),
            ("int", false, Ty::Str, false),
            ("string", false, some(Ty::Str), false),
            ("string", true, some(Ty::Str), true),
            ("string", true, Ty::Null, true),
            ("float", false, Ty::Int, false),
            ("App\\Models\\User", false, Ty::Model("User".into()), true),
            ("App\\Models\\User", false, Ty::Int, false),
        ] {
            assert_eq!(fits(hint, nullable, &ty), fit, "{hint} {ty:?}");
        }
    }
}
