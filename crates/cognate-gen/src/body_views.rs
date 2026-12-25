//! The views a body renders (generators v0.12): the model methods a view calls on the handler's
//! values, and the names a computed view name can take.
//!
//! A view's `{{ $note->summary() }}` runs in PHP while the view renders, after the handler
//! returned. The handler computes it instead, right before it renders, as a `Result`, and passes
//! it as view data `cognate::call::<n>`: an error is raised only if the template reaches the call
//! (`src/views.rs` `render`). That is PHP's behavior when nothing can change between the two
//! moments and the call can't change anything itself: the receiver is the handler's own model
//! variable passed as it is (not a loop variable, not one a view sets), the arguments are
//! literals, the method is translated in full and writes nothing (its body and the app methods
//! it calls on `$this`, `php_writes`).
//!
//! A view name computed from a private method's parameter (`view($view, ..)` in a `render()`
//! helper) can take only the literals the class's calls of the method pass, when nothing calls
//! it otherwise and the method never changes the parameter: those names are the candidates,
//! where v0.11 took every view the name's literal start and end allowed.

use std::collections::BTreeMap;

use super::{E, T, Ty};
use crate::blade::ViewCall;
use crate::hooks;
use crate::names;
use crate::php::{self, BinOp, Expr, Stmt, UnOp};
use crate::report::{Gap, GapClass};

/// A model method call a view makes, computed by the handler: its number (`cognate::call::<n>`),
/// the Blade files around it (the one that makes it first), and its value as JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewCallE {
    pub n: usize,
    pub files: Vec<String>,
    pub value: E,
}

/// The values a text parameter of a private method can take: the literals its calls pass, with
/// where they pass them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParamValues {
    pub values: Vec<String>,
    pub evidence: String,
}

/// Built-in functions that take an argument by reference (they may change a variable passed to
/// them).
const BY_REF_FUNCTIONS: &[&str] = &[
    "array_multisort",
    "array_pop",
    "array_push",
    "array_shift",
    "array_splice",
    "array_unshift",
    "array_walk",
    "array_walk_recursive",
    "arsort",
    "asort",
    "end",
    "extract",
    "krsort",
    "ksort",
    "mb_parse_str",
    "natcasesort",
    "natsort",
    "next",
    "parse_str",
    "preg_match",
    "preg_match_all",
    "preg_replace",
    "preg_replace_callback",
    "prev",
    "reset",
    "rsort",
    "settype",
    "shuffle",
    "similar_text",
    "sort",
    "sscanf",
    "str_ireplace",
    "str_replace",
    "uasort",
    "uksort",
    "usort",
];

/// Every expression of a body with the line of the statement it is in (closures' bodies
/// included, at the line of their statement). A `foreach` gives its key and value variables to
/// `bound`.
fn walk(body: &[Stmt], f: &mut dyn FnMut(u32, &Expr), bound: &mut dyn FnMut(&Expr)) {
    for s in body {
        let line = s.line();
        let mut each = |e: &Expr| php::visit_expr(e, &mut |x| f(line, x));
        match s {
            Stmt::Expr(_, e) | Stmt::Return(_, Some(e)) => each(e),
            Stmt::Echo(_, es) | Stmt::Unset(_, es) => {
                for e in es {
                    each(e);
                }
                if let Stmt::Unset(_, es) = s {
                    for e in es {
                        bound(e);
                    }
                }
            }
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                for (c, _) in branches {
                    each(c);
                }
                for (_, b) in branches {
                    walk(b, f, bound);
                }
                if let Some(b) = otherwise {
                    walk(b, f, bound);
                }
            }
            Stmt::Foreach {
                subject,
                key,
                value,
                body,
                ..
            } => {
                each(subject);
                if let Some(k) = key {
                    bound(k);
                }
                bound(value);
                walk(body, f, bound);
            }
            Stmt::While { cond, body, .. } => {
                each(cond);
                walk(body, f, bound);
            }
            Stmt::Try {
                body,
                catches,
                finally,
                ..
            } => {
                walk(body, f, bound);
                for c in catches {
                    walk(&c.body, f, bound);
                }
                if let Some(b) = finally {
                    walk(b, f, bound);
                }
            }
            Stmt::Return(_, None) | Stmt::Break(_) | Stmt::Continue(_) | Stmt::Unsupported(..) => {}
        }
    }
}

/// The variable an assignment target, `unset()` or a `foreach` variable changes, if any.
fn target_var(e: &Expr) -> Vec<&str> {
    match e {
        Expr::Var(v) => vec![v.as_str()],
        Expr::Index(x, _) => target_var(x),
        Expr::Array(items) => items.iter().flat_map(|i| target_var(&i.value)).collect(),
        _ => Vec::new(),
    }
}

/// Whether the method may change its parameter `name`: an assignment (any operator, also into
/// it as an array), `++`/`--`, `unset()`, a `foreach` variable, a reference, a closure that
/// captures it (maybe by reference), passing it bare to a function that takes it by reference,
/// to a method that does or to a method this class doesn't declare, and the dynamic features
/// that reach every variable (`$$x`, `extract()`, `list()`).
fn changes_param(class: &php::Class, m: &php::FunctionLike, name: &str) -> bool {
    let mut hit = false;
    let mut bound = Vec::new();
    walk(
        &m.body,
        &mut |_, e| match e {
            Expr::Assign { target, .. } if target_var(target).contains(&name) => hit = true,
            Expr::Unary(
                UnOp::PreInc | UnOp::PreDec | UnOp::PostInc | UnOp::PostDec | UnOp::Reference,
                x,
            ) if target_var(x).contains(&name) => hit = true,
            Expr::Closure(c) if c.uses.iter().any(|u| u == name) => hit = true,
            Expr::Unsupported(kind)
                if matches!(kind.as_str(), "variable variable" | "list() destructuring") =>
            {
                hit = true
            }
            Expr::Call(f, args)
                if f == "extract"
                    || f == "get_defined_vars"
                    || (BY_REF_FUNCTIONS.contains(&f.as_str())
                        && args
                            .iter()
                            .any(|a| matches!(&a.value, Expr::Var(v) if v == name))) =>
            {
                hit = true
            }
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => {
                for (i, a) in args.iter().enumerate() {
                    if !matches!(&a.value, Expr::Var(v) if v == name) {
                        continue;
                    }
                    let by_ref = match class.method(method) {
                        Some(callee) if php::is_this(object) => match &a.name {
                            Some(n) => callee.params.iter().any(|p| &p.name == n && p.by_ref),
                            None => callee
                                .params
                                .get(i)
                                .or(callee.params.last().filter(|p| p.variadic))
                                .is_none_or(|p| p.by_ref),
                        },
                        _ => true,
                    };
                    if by_ref {
                        hit = true;
                    }
                }
            }
            Expr::StaticCall { args, .. } | Expr::New { args, .. } | Expr::VarCall(_, args)
                if args
                    .iter()
                    .any(|a| matches!(&a.value, Expr::Var(v) if v == name)) =>
            {
                hit = true
            }
            _ => {}
        },
        &mut |e| bound.extend(target_var(e).into_iter().map(str::to_owned)),
    );
    hit || bound.iter().any(|b| b == name)
}

/// The values each text parameter of the private method `m` of `class` (in `file`) can take
/// (generators v0.12): the string literals every call of it passes, when every call is
/// `$this->m(..)` in the class (a private method isn't callable from anywhere else; no trait,
/// no `__call`, no dynamic call or callable naming it) and `m` never changes the parameter. A
/// call that leaves the parameter out gives its literal default.
pub fn param_literals(
    class: &php::Class,
    m: &php::FunctionLike,
    file: &str,
) -> BTreeMap<String, ParamValues> {
    let mut out = BTreeMap::new();
    if m.visibility != php::Visibility::Private
        || m.is_static
        || class.kind != php::ClassKind::Class
        || !class.traits.is_empty()
        || class.method("__call").is_some()
    {
        return out;
    }
    let mut calls: Vec<(u32, Vec<php::Arg>)> = Vec::new();
    let mut dynamic = false;
    for other in &class.methods {
        walk(
            &other.body,
            &mut |line, e| match e {
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    ..
                } if method.eq_ignore_ascii_case(&m.name) => {
                    if php::is_this(object) {
                        calls.push((line, args.clone()));
                    } else {
                        dynamic = true;
                    }
                }
                Expr::StaticCall { method, .. } if method.eq_ignore_ascii_case(&m.name) => {
                    dynamic = true
                }
                Expr::Str(s) if s.eq_ignore_ascii_case(&m.name) => dynamic = true,
                Expr::Unsupported(kind)
                    if kind.starts_with("dynamic")
                        || matches!(
                            kind.as_str(),
                            "variable variable" | "first-class callable"
                        ) =>
                {
                    dynamic = true
                }
                _ => {}
            },
            &mut |_| {},
        );
    }
    if dynamic || calls.is_empty() || calls.iter().any(|(_, a)| a.iter().any(|x| x.spread)) {
        return out;
    }
    let short = names::basename(&class.fqn);
    for (i, p) in m.params.iter().enumerate() {
        if p.by_ref || p.variadic || changes_param(class, m, &p.name) {
            continue;
        }
        let mut values: Vec<String> = Vec::new();
        let mut seen = Vec::new();
        let mut all = true;
        for (line, args) in &calls {
            let given = args
                .iter()
                .find(|a| a.name.as_deref() == Some(p.name.as_str()))
                .or_else(|| args.get(i).filter(|a| a.name.is_none()))
                .map(|a| &a.value);
            let (value, at) = match (given, &p.default) {
                (Some(Expr::Str(s)), _) => (s.clone(), format!("{file}:{line}")),
                (None, Some(Expr::Str(s))) => (s.clone(), format!("{file}:{line} (its default)")),
                _ => {
                    all = false;
                    break;
                }
            };
            seen.push(format!("'{value}' at {at}"));
            if !values.contains(&value) {
                values.push(value);
            }
        }
        if all {
            out.insert(
                p.name.clone(),
                ParamValues {
                    values,
                    evidence: format!(
                        "`${}` of the private method {short}::{}() ({file}:{}): every call passes a literal ({}); nothing else calls it, and it doesn't change `${}`",
                        p.name,
                        m.name,
                        m.line,
                        seen.join(", "),
                        p.name
                    ),
                },
            );
        }
    }
    out
}

impl T<'_, '_> {
    /// The texts an expression can give, when they are a finite set the code shows: literals,
    /// a parameter [`param_literals`] bound, and concatenations and ternaries of those (at most
    /// 64). With the evidence.
    pub(super) fn text_values(&self, e: &Expr) -> Option<(Vec<String>, Vec<String>)> {
        let product = |l: (Vec<String>, Vec<String>), r: (Vec<String>, Vec<String>)| {
            let mut out = Vec::new();
            for a in &l.0 {
                for b in &r.0 {
                    let v = format!("{a}{b}");
                    if !out.contains(&v) {
                        out.push(v);
                    }
                }
            }
            let mut why = l.1;
            why.extend(r.1);
            (out.len() <= 64).then_some((out, why))
        };
        match e {
            Expr::Str(s) => Some((vec![s.clone()], Vec::new())),
            Expr::Var(v) => self
                .param_values
                .get(v)
                .map(|p| (p.values.clone(), vec![p.evidence.clone()])),
            Expr::Binary(BinOp::Concat, l, r) => {
                product(self.text_values(l)?, self.text_values(r)?)
            }
            Expr::Interp(parts) => {
                let mut acc = (vec![String::new()], Vec::new());
                for p in parts {
                    acc = product(acc, self.text_values(p)?)?;
                }
                Some(acc)
            }
            Expr::Ternary {
                cond,
                then,
                otherwise,
            } => {
                let (mut a, mut why) = match then {
                    Some(t) => self.text_values(t)?,
                    None => self.text_values(cond)?,
                };
                let (b, why_b) = self.text_values(otherwise)?;
                for v in b {
                    if !a.contains(&v) {
                        a.push(v);
                    }
                }
                why.extend(why_b);
                (a.len() <= 64).then_some((a, why))
            }
            _ => None,
        }
    }

    /// The model method calls a view makes (`calls`, from `ViewEntry`), computed by the handler
    /// on the model variables its `view()` data (`data`) passes (decision 5). `None` with gaps
    /// when one of them can't be.
    pub(super) fn view_calls(
        &mut self,
        line: u32,
        calls: &[(usize, ViewCall, Vec<String>)],
        data: Option<&Expr>,
    ) -> Option<Vec<ViewCallE>> {
        let mut out = Vec::new();
        let mut ok = true;
        for (n, call, files) in calls {
            let described = format!(
                "`${}->{}()` in {}",
                call.var,
                call.method,
                files.first().map_or("", String::as_str)
            );
            let given = match data {
                Some(Expr::Array(items)) => items
                    .iter()
                    .find(|i| matches!(&i.key, Some(Expr::Str(k)) if *k == call.var))
                    .map(|i| &i.value),
                _ => None,
            };
            let receiver = match given {
                Some(Expr::Var(x)) if matches!(self.vars.get(x), Some(Ty::Model(_))) => x.clone(),
                Some(_) => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "model method call in a view on a value that isn't one of the handler's model variables",
                        described,
                    );
                    ok = false;
                    continue;
                }
                None => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "model method call in a view on a variable the handler doesn't pass",
                        described,
                    );
                    ok = false;
                    continue;
                }
            };
            let Some(Ty::Model(model)) = self.vars.get(&receiver).cloned() else {
                continue;
            };
            if let Some(why) = self.view_method_writes(&model, &call.method) {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "model method call in a view to a method that may write",
                    format!("{described}: {why}"),
                );
                ok = false;
                continue;
            }
            let php_call = Expr::MethodCall {
                object: Box::new(Expr::Var(receiver)),
                method: call.method.clone(),
                args: call.args.clone(),
                nullsafe: false,
            };
            // Translated in full: no guard prefix, no path that fails closed at run time.
            let (cut, runtime, tx_runtime) = (
                self.inherited_cut.take(),
                self.runtime_gaps.len(),
                self.tx_runtime_gaps.len(),
            );
            let translated = self.expr(line, &php_call);
            let cut_by_call = self.inherited_cut.is_some();
            self.inherited_cut = cut;
            if cut_by_call
                || self.runtime_gaps.len() != runtime
                || self.tx_runtime_gaps.len() != tx_runtime
            {
                self.runtime_gaps.truncate(runtime);
                self.tx_runtime_gaps.truncate(tx_runtime);
                self.gap(
                    line,
                    GapClass::NotYet,
                    "model method call in a view to a method that isn't translated in full",
                    described,
                );
                ok = false;
                continue;
            }
            let Some((v, ty)) = translated else {
                ok = false;
                continue;
            };
            let why = match &ty {
                Ty::Time if !call.dated => {
                    Some("model method call in a view that gives a date the view uses as a value")
                }
                Ty::Opt(t) if **t == Ty::Time && !call.dated => {
                    Some("model method call in a view that gives a date the view uses as a value")
                }
                Ty::Str
                | Ty::Int
                | Ty::Float
                | Ty::Bool
                | Ty::Null
                | Ty::Json
                | Ty::Time
                | Ty::Opt(_) => None,
                // What the view reads of it, and the relations it loads, aren't checked.
                _ => Some("model method call in a view that gives a model or another object"),
            };
            if let Some(why) = why {
                self.gap(line, GapClass::NotYet, why, described);
                ok = false;
                continue;
            }
            out.push(ViewCallE {
                n: *n,
                files: files.clone(),
                value: self.json(v, &ty),
            });
        }
        ok.then_some(out)
    }

    /// Whether a model method the view calls on `var` reads a relation of the model that isn't in
    /// `loaded`: PHP loads it then, and a JSON of the model written after that has it.
    pub(super) fn view_calls_load(
        &self,
        var: &str,
        model: &str,
        calls: &[(usize, ViewCall, Vec<String>)],
        loaded: &std::collections::BTreeSet<String>,
    ) -> bool {
        let Some(m) = self.ctx.app.and_then(|app| app.model(model)) else {
            return false;
        };
        let mut reads = false;
        for (_, call, _) in calls.iter().filter(|(_, c, _)| c.var == var) {
            let _ = self.view_method_visit(model, &call.method, &mut |_, _, s| {
                php::visit_stmt(s, &mut |e| {
                    if let Expr::Prop { object, name, .. } = e
                        && php::is_this(object)
                        && !loaded.contains(name)
                        && m.relations.iter().any(|r| r.php_name == *name)
                    {
                        reads = true;
                    }
                });
                None
            });
        }
        reads
    }

    /// Why the model `model`'s PHP method `method` may write (its body or an app method it
    /// calls on `$this`, `php_writes`), if it may; also when it can't be found, and when it gives
    /// another value each time, as the view computes the same call once.
    fn view_method_writes(&self, model: &str, method: &str) -> Option<String> {
        self.view_method_visit(model, method, &mut |c, m, s| {
            let mut random = false;
            php::visit_stmt(s, &mut |e| random |= gives_random(e));
            (random || super::php_writes(s, &BTreeMap::new())).then(|| {
                let what = if random { ": a random value" } else { "" };
                format!("`{}::{m}()` line {}{what}", names::basename(c), s.line())
            })
        })
    }

    /// Goes over the statements of the model's method and of the app methods it calls on `$this`
    /// until `visit` (class, method, statement) says why to stop; also stops at a method it can't
    /// find.
    fn view_method_visit(
        &self,
        model: &str,
        method: &str,
        visit: &mut dyn FnMut(&str, &str, &php::Stmt) -> Option<String>,
    ) -> Option<String> {
        let class = self
            .ctx
            .structs
            .iter()
            .find(|(_, rust)| *rust == model)
            .map(|(php, _)| php.clone())?;
        let mut todo = vec![(class.clone(), method.to_owned())];
        let mut seen = Vec::new();
        while let Some((c, m)) = todo.pop() {
            if seen.contains(&(c.clone(), m.clone())) {
                continue;
            }
            seen.push((c.clone(), m.clone()));
            if seen.len() > 16 {
                return Some("it calls too many of the app's methods to check".to_owned());
            }
            let Some(f) = self.find_method(&c, &m) else {
                return Some(format!(
                    "`{}::{m}()` isn't one of the app's methods",
                    names::basename(&c)
                ));
            };
            for s in &f.body {
                if let Some(why) = visit(&c, &m, s) {
                    return Some(why);
                }
                php::visit_stmt(s, &mut |e| {
                    if let Expr::MethodCall { object, method, .. } = e
                        && php::is_this(object)
                        && (self.find_method(&c, method).is_some()
                            || self.ctx.app.is_some_and(|app| {
                                let method = hooks::Member::Method(method);
                                hooks::find(app.facts, &c, method, hooks::MODEL)
                                    != hooks::Found::Absent
                            }))
                    {
                        todo.push((c.clone(), method.clone()));
                    }
                });
            }
        }
        None
    }

    /// Moves the gaps added since `mark` to the paths that fail closed at run time.
    pub(super) fn gaps_to_runtime(&mut self, mark: usize) -> Vec<Gap> {
        let moved: Vec<Gap> = self.gaps.drain(mark..).collect();
        for g in &moved {
            if !self.runtime_gaps.contains(g) {
                self.runtime_gaps.push(g.clone());
            }
        }
        moved
    }
}

/// Whether an expression gives another value each time it runs.
fn gives_random(e: &Expr) -> bool {
    match e {
        Expr::Call(name, _) => [
            "rand",
            "mt_rand",
            "random_int",
            "random_bytes",
            "uniqid",
            "lcg_value",
            "array_rand",
            "shuffle",
            "str_shuffle",
            "microtime",
            "hrtime",
            "fake",
        ]
        .contains(&name.as_str()),
        Expr::StaticCall { class, method, .. } => {
            names::basename(class) == "Str"
                && ["random", "password", "uuid", "uuid7", "ulid", "orderedUuid"]
                    .contains(&method.as_str())
        }
        Expr::MethodCall { method, .. } => {
            ["random", "shuffle", "inRandomOrder"].contains(&method.as_str())
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(source: &str) -> php::Class {
        let file = php::parse(source.as_bytes());
        assert_eq!(file.parse_errors, 0);
        file.classes[0].clone()
    }

    fn values(source: &str, param: &str) -> Option<Vec<String>> {
        let c = class(source);
        let m = c.method("show").expect("show").clone();
        param_literals(&c, &m, "app/Pages.php")
            .get(param)
            .map(|p| p.values.clone())
    }

    #[test]
    fn a_private_methods_parameter_takes_the_literals_its_calls_pass() {
        let source = "<?php\nnamespace App;\nclass Pages {\n    public function a() { return $this->show('x', 'one'); }\n    public function b() { return $this->show('y', view: 'two'); }\n    public function c() { return $this->show('z'); }\n    private function show(string $id, string $view = 'three') { return view($view, ['id' => $id]); }\n}\n";
        assert_eq!(
            values(source, "view"),
            Some(vec!["one".to_owned(), "two".to_owned(), "three".to_owned()])
        );
        assert_eq!(
            values(source, "id"),
            Some(vec!["x".to_owned(), "y".to_owned(), "z".to_owned()])
        );
        let c = class(source);
        let m = c.method("show").expect("show").clone();
        let evidence = &param_literals(&c, &m, "app/Pages.php")["view"].evidence;
        assert!(evidence.contains("'one' at app/Pages.php:4"), "{evidence}");
        assert!(
            evidence.contains("'three' at app/Pages.php:6 (its default)"),
            "{evidence}"
        );
    }

    #[test]
    fn anything_else_that_may_reach_the_parameter_leaves_it_unbound() {
        let cases = [
            // The method changes it.
            "    public function a() { return $this->show('one'); }\n    private function show(string $view) { $view = 'p.'.$view; return view($view); }\n",
            "    public function a() { return $this->show('one'); }\n    private function show(string $view) { settype($view, 'string'); return view($view); }\n",
            "    public function a() { return $this->show('one'); }\n    private function show(string $view) { $f = function () use ($view) { return $view; }; return view($view); }\n",
            // A call that isn't a literal, or something that names the method.
            "    public function a(string $v) { return $this->show($v); }\n    private function show(string $view) { return view($view); }\n",
            "    public function a() { $m = 'show'; return $this->$m('one'); }\n    private function show(string $view) { return view($view); }\n",
            "    public function a() { return array_map([$this, 'show'], ['one']); }\n    private function show(string $view) { return view($view); }\n",
            // Not private.
            "    public function a() { return $this->show('one'); }\n    protected function show(string $view) { return view($view); }\n",
        ];
        for body in cases {
            let source = format!("<?php\nnamespace App;\nclass Pages {{\n{body}}}\n");
            assert_eq!(values(&source, "view"), None, "{body}");
        }
        // A trait the class uses could call it.
        let source = "<?php\nnamespace App;\nclass Pages {\n    use Shows;\n    public function a() { return $this->show('one'); }\n    private function show(string $view) { return view($view); }\n}\n";
        assert_eq!(values(source, "view"), None);
    }
}
