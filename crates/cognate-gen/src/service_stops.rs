//! Where the translated services and the handlers' islands ([`crate::php_ir`]) can answer 501 at
//! run time. The runtime follows PHP but at a few places: an integer that overflows, a number the
//! app's PHP versions convert, round or write differently, an algorithm or a flag it doesn't know,
//! a setting that isn't read, text that isn't UTF-8 on its way back to a handler. A member that
//! comes to none of them answers every request as PHP does; one that isn't known here may stop.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use crate::body::IslandBack;
use crate::ir::{App, PhpCast, PhpConfigValue, PhpLiteral, UNREAD_SETTING};
use crate::php_ir::{
    BOOTED, Block, CONSTRUCTOR, ClassBody, CmpOp, ConstKind, ConstValue, CtorBody, Expr, ExprKind,
    FallOff, FieldInit, ListTarget, LoopVar, MethodBody, OptBase, OptRead, PhpConst, Place, RtFn,
    ScalarLit, Stmt, Ty, member_key,
};
use crate::php_range::Rounding;

/// PHP code of a handler over PHP's values, and what comes back of it.
#[derive(Debug, Clone, PartialEq)]
pub enum Island {
    Value(Box<Expr>, IslandBack),
    Block(Box<Block>, Vec<(String, IslandBack)>),
}

/// The flags both runtimes' `json_encode()` follows.
const JSON_FLAGS: i64 = 1 | 2 | 4 | 8 | 16 | 64 | 128 | 256 | 1024 | 2048 | 4_194_304;
/// More than any count, length or clock gives.
const COUNTED: i128 = 1 << 40;
/// More than a counter reaches, one step at a time.
const STEPPED: i128 = 1 << 62;

// ---------------------------------------------------------------------------------------------
// Walking
// ---------------------------------------------------------------------------------------------

enum Node<'a> {
    Stmt(&'a Stmt),
    Expr(&'a Expr),
}

type OnNode<'f> = RefCell<&'f mut dyn FnMut(Node<'_>)>;

fn visit_expr(e: &mut Expr, f: &OnNode<'_>) {
    (*f.borrow_mut())(Node::Expr(e));
    e.for_each_child_mut(&mut |s| visit_stmt(s, f), &mut |x| visit_expr(x, f));
}

fn visit_stmt(s: &mut Stmt, f: &OnNode<'_>) {
    (*f.borrow_mut())(Node::Stmt(s));
    s.for_each_child_mut(&mut |s| visit_stmt(s, f), &mut |x| visit_expr(x, f));
}

/// Every statement and expression of `code`, closures' included.
fn each(code: &Code, f: &mut dyn FnMut(Node<'_>)) {
    let f = RefCell::new(f);
    for (_, e) in &code.fields {
        visit_expr(&mut e.clone(), &f);
    }
    for e in &code.exprs {
        visit_expr(&mut e.clone(), &f);
    }
    for s in &code.stmts {
        visit_stmt(&mut s.clone(), &f);
    }
}

/// The expressions directly inside `e`.
fn children(e: &Expr) -> Vec<Expr> {
    let mut out = Vec::new();
    e.clone()
        .for_each_child_mut(&mut |_| {}, &mut |x| out.push(x.clone()));
    out
}

/// The keys `o` reads with.
fn read_keys<'a>(o: &'a OptRead, out: &mut Vec<&'a Expr>) {
    if let OptRead::Index { base, key } = o {
        out.push(key);
        if let OptBase::Nested(inner) = &**base {
            read_keys(inner, out);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The code
// ---------------------------------------------------------------------------------------------

/// A member's code, or an island's.
#[derive(Default)]
struct Code {
    /// By `php_ir::member_key`; an island's has no `::`.
    key: String,
    /// The class `$this` is of.
    class: String,
    /// Where PHP has it.
    at: String,
    params: Vec<String>,
    /// The properties' defaults and promoted parameters.
    fields: Vec<(String, Expr)>,
    exprs: Vec<Expr>,
    stmts: Vec<Stmt>,
    /// A method declared `never`.
    never: bool,
    /// The texts an island's variables may hold, those that are known.
    texts: BTreeMap<String, Texts>,
    vars: OnceCell<Given>,
}

/// Every text a value may be.
pub type Texts = BTreeSet<String>;

impl Code {
    /// What its variables are given.
    fn vars(&self) -> &Given {
        self.vars.get_or_init(|| variables(self))
    }
}

/// What a variable or a property is given, when all of it is known.
#[derive(Default)]
struct Given {
    values: BTreeMap<String, Vec<Expr>>,
    /// Those that also get something else: a parameter, a loop's value, an element.
    open: BTreeSet<String>,
}

impl Given {
    fn of(&self, name: &str) -> Option<&[Expr]> {
        (!self.open.contains(name))
            .then(|| self.values.get(name).map(Vec::as_slice))
            .flatten()
    }
}

/// The variables of `code`.
fn variables(code: &Code) -> Given {
    let mut out = Given {
        open: code.params.iter().cloned().collect(),
        ..Given::default()
    };
    each(code, &mut |n| match n {
        Node::Stmt(Stmt::Let { var, value, .. } | Stmt::Assign { var, value }) => {
            let values = out.values.entry(var.clone()).or_default();
            values.push(value.clone());
        }
        Node::Stmt(Stmt::Foreach { key, value, .. }) => {
            for v in [key, value] {
                if let LoopVar::Bind(v) | LoopVar::Existing(v) = v {
                    out.open.insert(v.clone());
                }
            }
        }
        Node::Stmt(Stmt::List { items, .. }) => {
            for item in items {
                match &item.target {
                    ListTarget::Path {
                        place: Place::Var(v),
                        ..
                    }
                    | ListTarget::Var { var: v, .. } => {
                        out.open.insert(v.clone());
                    }
                    ListTarget::Path { .. } => {}
                }
            }
        }
        Node::Stmt(Stmt::SetPath {
            place: Place::Var(v),
            ..
        }) => {
            out.open.insert(v.clone());
        }
        Node::Expr(Expr {
            kind: ExprKind::Closure(c),
            ..
        }) => {
            out.open.insert(c.param.clone());
        }
        _ => {}
    });
    out
}

// ---------------------------------------------------------------------------------------------
// The analysis
// ---------------------------------------------------------------------------------------------

/// What must not reach a handler from its services.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Taint {
    /// Bytes that may not be UTF-8.
    Bytes,
    /// A number that may be infinite or NAN.
    Number,
}

/// The places that may hold one: a variable (`member|name`), a property (`$name`, of any class), a
/// member's result (`member()`).
type Marks = BTreeSet<(Taint, String)>;

/// A constant's value, of a class's own.
enum Constant {
    Scalar(ScalarLit, bool),
    Array(Box<Expr>),
}

/// What the app's services may stop at.
pub struct Services<'a> {
    app: &'a App,
    members: BTreeMap<String, Code>,
    /// The properties of a class, by class.
    props: BTreeMap<String, Given>,
    consts: BTreeMap<(String, String), Constant>,
    marks: Marks,
    /// Each member's own reasons.
    own: BTreeMap<String, Vec<String>>,
    /// The islands' code.
    islands: Vec<Code>,
    /// The texts the variables of an island may hold.
    given: Vec<(Island, BTreeMap<String, Texts>)>,
}

impl<'a> Services<'a> {
    /// `islands`: every one the app's requests may run.
    pub fn of(app: &'a App, islands: &[Island]) -> Self {
        let mut out = Services {
            app,
            members: BTreeMap::new(),
            props: BTreeMap::new(),
            consts: BTreeMap::new(),
            marks: Marks::new(),
            own: BTreeMap::new(),
            islands: islands.iter().map(island_code).collect(),
            given: Vec::new(),
        };
        for m in &app.services {
            for item in &m.items {
                out.class(item);
            }
            for b in &m.booted {
                let code = Code {
                    key: member_key(&b.class.fqn, BOOTED),
                    class: b.class.fqn.clone(),
                    at: b
                        .docs
                        .first()
                        .map_or_else(String::new, |(_, file, line, _)| format!("{file}:{line}")),
                    exprs: std::iter::once(&b.new).chain(&b.calls).cloned().collect(),
                    ..Code::default()
                };
                out.members.insert(code.key.clone(), code);
            }
        }
        for code in out.members.values() {
            let given = out.props.entry(code.class.clone()).or_default();
            each(code, &mut |n| match n {
                Node::Stmt(Stmt::SetProp { field, value }) => {
                    let values = given.values.entry(field.php.clone()).or_default();
                    values.push(value.clone());
                }
                Node::Stmt(Stmt::SetPath {
                    place: Place::Prop(field),
                    ..
                }) => {
                    given.open.insert(field.php.clone());
                }
                Node::Stmt(Stmt::List { items, .. }) => {
                    for item in items {
                        if let ListTarget::Path {
                            place: Place::Prop(field),
                            ..
                        } = &item.target
                        {
                            given.open.insert(field.php.clone());
                        }
                    }
                }
                _ => {}
            });
            for (prop, value) in &code.fields {
                let values = given.values.entry(prop.clone()).or_default();
                values.push(value.clone());
            }
        }
        out.spread();
        let own = out
            .members
            .iter()
            .map(|(key, code)| (key.clone(), out.reasons(code)));
        out.own = own.collect();
        out
    }

    fn class(&mut self, item: &crate::php_ir::ClassItem) {
        let fqn = &item.class.fqn;
        let methods = match &item.body {
            ClassBody::Struct(s) => {
                for c in &s.consts {
                    let value = match &c.value {
                        ConstValue::Scalar { lit, neg } => Constant::Scalar(lit.clone(), *neg),
                        ConstValue::Array(e) => Constant::Array(e.clone()),
                    };
                    self.consts.insert((fqn.clone(), c.name.clone()), value);
                }
                if let CtorBody::Translated { fields, block, .. } = &s.ctor.body {
                    let fields = fields.iter().filter_map(|(member, init)| {
                        let value = match init {
                            FieldInit::Param { var, ty } => Expr {
                                kind: ExprKind::Var(var.clone()),
                                ty: ty.clone(),
                            },
                            FieldInit::Expr(e) => e.clone(),
                            FieldInit::Zero(_)
                            | FieldInit::Null
                            | FieldInit::NoneOpt
                            | FieldInit::Default => return None,
                        };
                        Some((member.php.clone(), value))
                    });
                    let line = s.ctor.decl_line.unwrap_or(item.line);
                    let code = Code {
                        key: member_key(fqn, CONSTRUCTOR),
                        class: fqn.clone(),
                        at: format!("{}:{line}", item.file),
                        params: s.ctor.sig.params.iter().map(|p| p.var.clone()).collect(),
                        fields: fields.collect(),
                        stmts: block.stmts.clone(),
                        ..Code::default()
                    };
                    self.members.insert(code.key.clone(), code);
                }
                &s.methods[..]
            }
            ClassBody::Enum(e) => &e.methods[..],
            ClassBody::Trait(_) => &[],
        };
        for m in methods {
            let MethodBody::Translated { block, .. } = &m.body else {
                continue;
            };
            let code = Code {
                key: member_key(fqn, &m.member.php),
                class: fqn.clone(),
                at: format!("{}:{}", m.file, m.line),
                params: m.sig.params.iter().map(|p| p.var.clone()).collect(),
                stmts: block.stmts.clone(),
                never: matches!(block.fall_off, Some(FallOff::Never(_))),
                ..Code::default()
            };
            self.members.insert(code.key.clone(), code);
        }
    }

    /// Why a call of `member` may stop: its own code and that of everything it runs.
    pub fn member(&self, member: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        let mut open = vec![member];
        while let Some(key) = open.pop() {
            if !seen.insert(key) {
                continue;
            }
            let runs = self.app.service_calls.get(key);
            match self.own.get(key) {
                Some(why) => out.extend(why.iter().cloned()),
                // An interface's method: its classes'.
                None if runs.is_some_and(|r| !r.is_empty()) => {}
                None => out.push(format!("a call of `{key}`, which may stop")),
            }
            open.extend(runs.into_iter().flatten().map(String::as_str));
        }
        out.sort();
        out.dedup();
        out
    }

    /// Why what `member` returns may not reach the handler; `json`: as an array.
    pub fn result(&self, member: &str, json: bool) -> Vec<String> {
        let held = |taint| {
            let of = |key: &String| self.marks.contains(&(taint, format!("{key}()")));
            self.targets(member).iter().any(of)
        };
        self.returned(member, held(Taint::Bytes), json && held(Taint::Number))
    }

    fn returned(&self, what: &str, bytes: bool, number: bool) -> Vec<String> {
        let mut out = Vec::new();
        if bytes {
            out.push(format!("text of `{what}` that may not be UTF-8"));
        }
        if number {
            out.push(format!(
                "a number of `{what}` that may be too large for a float"
            ));
        }
        out
    }

    /// The texts the variables of `island` may hold, wherever the app has it.
    pub fn give(&mut self, island: Island, texts: BTreeMap<String, Texts>) {
        let Some((_, known)) = self.given.iter_mut().find(|(i, _)| *i == island) else {
            self.given.push((island, texts));
            return;
        };
        known.retain(|name, _| texts.contains_key(name));
        for (name, all) in known {
            all.extend(texts[name].iter().cloned());
        }
    }

    /// The texts an island gives back, when each is known.
    pub fn island_texts(&self, value: &Expr) -> Option<Texts> {
        self.texts(&Code::default(), value, &mut Vec::new())
    }

    /// Why an island may stop, what it calls apart.
    pub fn island(&self, island: &Island) -> Vec<String> {
        let mut code = island_code(island);
        if let Some((_, texts)) = self.given.iter().find(|(i, _)| i == island) {
            code.texts.clone_from(texts);
        }
        let mut out = self.reasons(&code);
        let mut back = |e: &Expr, back: IslandBack| {
            let (bytes, number) = match back {
                IslandBack::Copy => (false, false),
                IslandBack::Str | IslandBack::OptStr => (true, false),
                IslandBack::Json => (true, true),
            };
            out.extend(self.returned(
                "PHP code of the handler",
                bytes && self.tainted(Taint::Bytes, &code, e),
                number && self.tainted(Taint::Number, &code, e),
            ));
        };
        match island {
            Island::Value(value, b) => back(value, *b),
            Island::Block(_, muts) => {
                for (var, b) in muts {
                    let var = Expr {
                        kind: ExprKind::Var(var.clone()),
                        ty: Ty::Value,
                    };
                    back(&var, *b);
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    // -- what holds what -----------------------------------------------------------------------

    /// The members with code a call of `key` runs: itself, or an interface's classes'.
    fn targets(&self, key: &str) -> Vec<String> {
        if self.members.contains_key(key) {
            return vec![key.to_owned()];
        }
        let method = key.rsplit("::").next().unwrap_or(key);
        let runs = self.app.service_calls.get(key).into_iter().flatten();
        runs.filter(|r| r.rsplit("::").next() == Some(method) && self.members.contains_key(*r))
            .cloned()
            .collect()
    }

    /// The member a call names, and its arguments.
    fn call(e: &Expr) -> Option<(String, &[Expr])> {
        let of = |class: Option<&crate::php_ir::ClassRef>, method: &str| {
            member_key(class.map_or("?", |c| &c.fqn), method)
        };
        Some(match &e.kind {
            ExprKind::New { class, args } => (of(Some(class), CONSTRUCTOR), args),
            ExprKind::StaticCall {
                class,
                method,
                args,
            } => (of(Some(class), &method.php), args),
            ExprKind::MethodCall {
                object,
                method,
                args,
            }
            | ExprKind::NullsafeCall {
                object,
                method,
                args,
                ..
            } => (of(object.ty.class(), &method.php), args),
            _ => return None,
        })
    }

    /// Follows bytes and numbers from where they come from to every place that may hold them.
    fn spread(&mut self) {
        loop {
            let mut found = Marks::new();
            for code in self.members.values().chain(&self.islands) {
                self.mark(code, &mut found);
            }
            let known = self.marks.len();
            self.marks.extend(found);
            if self.marks.len() == known {
                return;
            }
        }
    }

    fn mark(&self, code: &Code, found: &mut Marks) {
        let var = |name: &str| format!("{}|{name}", code.key);
        let place = |p: &Place| match p {
            Place::Var(v) => var(v),
            Place::Prop(field) => format!("${}", field.php),
        };
        for taint in [Taint::Bytes, Taint::Number] {
            let holds = |e: &Expr| self.tainted(taint, code, e);
            let mut add = |name: String| {
                found.insert((taint, name));
            };
            for (prop, value) in &code.fields {
                if holds(value) {
                    add(format!("${prop}"));
                }
            }
            each(code, &mut |n| match n {
                Node::Stmt(Stmt::Let { var: v, value, .. } | Stmt::Assign { var: v, value }) => {
                    if holds(value) {
                        add(var(v));
                    }
                }
                Node::Stmt(Stmt::SetProp { field, value }) => {
                    if holds(value) {
                        add(format!("${}", field.php));
                    }
                }
                Node::Stmt(Stmt::SetPath {
                    place: p,
                    keys,
                    value,
                }) => {
                    if holds(value) || keys.iter().flatten().any(holds) {
                        add(place(p));
                    }
                }
                Node::Stmt(Stmt::Foreach {
                    subject,
                    key,
                    value,
                    ..
                }) => {
                    if holds(subject) {
                        for v in [key, value] {
                            if let LoopVar::Bind(v) | LoopVar::Existing(v) = v {
                                add(var(v));
                            }
                        }
                    }
                }
                Node::Stmt(Stmt::List { value, items }) => {
                    if holds(value) {
                        for item in items {
                            match &item.target {
                                ListTarget::Path { place: p, .. } => add(place(p)),
                                ListTarget::Var { var: v, .. } => add(var(v)),
                            }
                        }
                    }
                }
                Node::Stmt(Stmt::Return(Some(value))) => {
                    if holds(value) {
                        add(format!("{}()", code.key));
                    }
                }
                Node::Stmt(_) => {}
                Node::Expr(e) => {
                    if let ExprKind::Rt { args, .. } = &e.kind
                        && args.iter().flatten().any(holds)
                    {
                        for a in args.iter().flatten() {
                            if let ExprKind::Closure(c) = &a.kind {
                                add(var(&c.param));
                            }
                        }
                    }
                    if let Some((key, args)) = Self::call(e) {
                        for target in self.targets(&key) {
                            let params = &self.members[&target].params;
                            for (param, arg) in params.iter().zip(args) {
                                if holds(arg) {
                                    add(format!("{target}|{param}"));
                                }
                            }
                        }
                    }
                }
            });
        }
    }

    /// Whether `e`, or something in it, may be what `taint` says.
    fn tainted(&self, taint: Taint, code: &Code, e: &Expr) -> bool {
        // An object's properties are looked at where they are read.
        let held = match (scalar(&e.ty), taint) {
            (Ty::Value, _) | (Ty::Str, Taint::Bytes) | (Ty::Float, Taint::Number) => true,
            _ => matches!(e.kind, ExprKind::Closure(_)),
        };
        if !held {
            return false;
        }
        let marked = |name: String| self.marks.contains(&(taint, name));
        let inside = || children(e).iter().any(|x| self.tainted(taint, code, x));
        match &e.kind {
            ExprKind::Var(v) => marked(format!("{}|{v}", code.key)),
            ExprKind::Prop { field, .. } => marked(format!("${}", field.php)),
            ExprKind::MethodCall { .. }
            | ExprKind::NullsafeCall { .. }
            | ExprKind::StaticCall { .. } => Self::call(e).is_some_and(|(key, _)| {
                let targets = self.targets(&key);
                targets.is_empty() || targets.iter().any(|t| marked(format!("{t}()")))
            }),
            ExprKind::FloatArith { .. } => taint == Taint::Number,
            ExprKind::Rt { f, args } => {
                let arg = |i: usize| args.get(i).and_then(Option::as_ref);
                match taint {
                    Taint::Bytes => self.makes_bytes(code, *f, &arg, &inside),
                    Taint::Number => match f {
                        RtFn::JsonDecodeAssoc
                        | RtFn::Add
                        | RtFn::Sub
                        | RtFn::Mul
                        | RtFn::Pow
                        | RtFn::Neg
                        | RtFn::ArraySum
                        | RtFn::Round
                        | RtFn::RoundValue => true,
                        RtFn::Hexdec => !arg(0).is_some_and(|a| self.short(code, a)),
                        // A whole number has a float.
                        RtFn::ToFloat => arg(0).is_none_or(|a| scalar(&peel(a).ty) != &Ty::Int),
                        // What is divided by 1 or more doesn't grow.
                        RtFn::Fdiv | RtFn::Div => {
                            let by = arg(1).and_then(|b| self.number(b));
                            !by.is_some_and(|b| b.abs() >= 1.0) || inside()
                        }
                        RtFn::Config => {
                            arg(0).is_none_or(|k| self.config_float(k, arg(1), &|_| true))
                        }
                        _ => inside(),
                    },
                }
            }
            _ => inside(),
        }
    }

    /// Whether what `f` gives may not be UTF-8. Searching UTF-8 for UTF-8, and cutting there,
    /// leaves UTF-8.
    fn makes_bytes<'e>(
        &self,
        code: &Code,
        f: RtFn,
        arg: &dyn Fn(usize) -> Option<&'e Expr>,
        inside: &dyn Fn() -> bool,
    ) -> bool {
        let ascii = |i: usize| {
            arg(i).is_none_or(|a| matches!(text(a), Some(t) if t.is_ascii() && !t.contains("..")))
        };
        match f {
            RtFn::Base64Decode | RtFn::Substr | RtFn::RandomBytes => true,
            RtFn::Hash => !arg(2).is_none_or(is_false),
            RtFn::HashHmac => !arg(3).is_none_or(is_false),
            RtFn::Bin2hex
            | RtFn::Base64Encode
            | RtFn::Dechex
            | RtFn::JsonEncode
            | RtFn::JsonDecodeAssoc
            | RtFn::Config => false,
            // `$text[0]` is a byte; a text has no key that is one.
            RtFn::Get => {
                let named = arg(1).is_some_and(|k| scalar(&peel(k).ty) == &Ty::Str);
                !named && !arg(0).is_some_and(|a| is_array(code, a)) || inside()
            }
            RtFn::Trim | RtFn::Rtrim | RtFn::Ltrim => !ascii(1) || inside(),
            RtFn::Strtr => !(ascii(1) && ascii(2)) || inside(),
            RtFn::StrPad => !ascii(2) || inside(),
            RtFn::Sprintf => {
                let plain = arg(0).and_then(text).is_some_and(|t| {
                    formats(t).is_some_and(|all| {
                        all.iter()
                            .all(|(cut, kind)| *kind != 'c' && !(*cut && *kind == 's'))
                    })
                });
                !plain || inside()
            }
            _ => inside(),
        }
    }

    // -- values --------------------------------------------------------------------------------

    fn constant(&self, e: &Expr) -> Option<&Constant> {
        let ExprKind::ClassConst { class, name, .. } = &e.kind else {
            return None;
        };
        self.consts.get(&(class.fqn.clone(), name.clone()))
    }

    /// Every text `e` may be, when each is known: one the code writes out, or what a property is
    /// given wherever an object of its class is made. `open`: the places being looked at.
    fn texts(&self, code: &Code, e: &Expr, open: &mut Vec<String>) -> Option<Texts> {
        /// More is no closed set of names.
        const MOST: usize = 256;
        let e = peel(e);
        match &e.kind {
            ExprKind::Str(s) => Some(Texts::from([s.clone()])),
            ExprKind::ClassConst { .. } => match self.constant(e)? {
                Constant::Scalar(ScalarLit::Str(s), _) => Some(Texts::from([s.clone()])),
                _ => None,
            },
            ExprKind::Rt {
                f: RtFn::Concat,
                args,
            } => {
                let mut all = Texts::from([String::new()]);
                for arg in args {
                    let next = self.texts(code, arg.as_ref()?, open)?;
                    if all.len() * next.len() > MOST {
                        return None;
                    }
                    let joined = |a: &String| next.iter().map(|b| format!("{a}{b}")).collect();
                    all = all.iter().flat_map::<Vec<String>, _>(joined).collect();
                }
                Some(all)
            }
            ExprKind::Var(name) => {
                if let Some(known) = code.texts.get(name) {
                    return Some(known.clone());
                }
                let place = format!("{}|{name}", code.key);
                let given = code.vars().of(name)?.to_vec();
                self.union(place, open, |s, open| {
                    given.iter().map(|v| s.texts(code, v, open)).collect()
                })
            }
            ExprKind::Prop { object, field } => {
                let class = match &object.kind {
                    ExprKind::This => code.class.clone(),
                    _ => object.ty.class()?.fqn.clone(),
                };
                let values = self.props.get(&class)?.of(&field.php)?.to_vec();
                let ctor = member_key(&class, CONSTRUCTOR);
                self.union(format!("{class}${}", field.php), open, |s, open| {
                    let of = |v: &Expr, open: &mut Vec<String>| match &peel(v).kind {
                        ExprKind::Var(p) => s.constructed(&ctor, p, open),
                        _ => s.texts(&Code::default(), v, open),
                    };
                    values.iter().map(|v| of(v, open)).collect()
                })
            }
            _ => None,
        }
    }

    /// What a constructor's parameter is given, by every `new`.
    fn constructed(&self, ctor: &str, param: &str, open: &mut Vec<String>) -> Option<Texts> {
        let code = self.members.get(ctor)?;
        let at = code.params.iter().position(|p| p == param)?;
        // Set in the constructor too.
        if code.vars().values.contains_key(param) {
            return None;
        }
        let mut all = Some(Texts::new());
        for caller in self.members.values().chain(&self.islands) {
            each(caller, &mut |n| {
                let Node::Expr(e) = n else {
                    return;
                };
                let Some((_, args)) = Self::call(e).filter(|(key, _)| key == ctor) else {
                    return;
                };
                let given = args.get(at).and_then(|a| self.texts(caller, a, open));
                all = all.take().zip(given).map(|(mut all, given)| {
                    all.extend(given);
                    all
                });
            });
        }
        all.filter(|all| !all.is_empty())
    }

    /// The texts of the values a `place` is given. One given its own value gets no other by that.
    fn union(
        &self,
        place: String,
        open: &mut Vec<String>,
        values: impl FnOnce(&Self, &mut Vec<String>) -> Option<Vec<Texts>>,
    ) -> Option<Texts> {
        if open.contains(&place) {
            return Some(Texts::new());
        }
        open.push(place);
        let all = values(self, open);
        open.pop();
        Some(all?.into_iter().flatten().collect())
    }

    /// A number the code writes out.
    fn number(&self, e: &Expr) -> Option<f64> {
        let e = peel(e);
        match &e.kind {
            ExprKind::Int(n) | ExprKind::RawInt(n) => Some(*n as f64),
            ExprKind::Float(f) => Some(*f),
            ExprKind::ClassConst { .. } => match self.constant(e)? {
                Constant::Scalar(ScalarLit::Int(n), _) => Some(*n as f64),
                Constant::Scalar(ScalarLit::Float(f), _) => Some(*f),
                _ => None,
            },
            _ => None,
        }
    }

    /// The integers `e` may be, when that is known. `open`: the places being looked at.
    fn range(&self, code: &Code, vars: &Given, e: &Expr, open: &mut Vec<String>) -> Range {
        let e = peel(e);
        let whole = |n: i64| Some((i128::from(n), i128::from(n)));
        match &e.kind {
            ExprKind::Int(n) | ExprKind::RawInt(n) => whole(*n),
            ExprKind::Const(PhpConst::IntMax) => whole(i64::MAX),
            ExprKind::Const(PhpConst::IntMin) => whole(i64::MIN),
            ExprKind::ClassConst { .. } => match self.constant(e)? {
                Constant::Scalar(ScalarLit::Int(n), neg) => {
                    whole(if *neg { n.checked_neg()? } else { *n })
                }
                _ => None,
            },
            ExprKind::IntFrom(_) => Some((-1, 1)),
            ExprKind::Ternary {
                then, otherwise, ..
            } => {
                let a = self.range(code, vars, then, open)?;
                Some(join(a, self.range(code, vars, otherwise, open)?))
            }
            ExprKind::Var(v) => self.held(code, vars, vars.of(v)?, &format!("|{v}"), open),
            ExprKind::Prop { object, field } if matches!(object.kind, ExprKind::This) => {
                let values = self.props.get(&code.class)?.of(&field.php)?;
                // Another method's variables aren't this one's.
                let none = Given::default();
                self.held(code, &none, values, &format!("${}", field.php), open)
            }
            ExprKind::StaticCall { .. } | ExprKind::MethodCall { .. } => {
                let (key, _) = Self::call(e)?;
                let name = format!("{key}()");
                if open.contains(&name) {
                    return None;
                }
                open.push(name);
                let mut out: Range = None;
                let mut known = true;
                for target in self.targets(&key) {
                    let code = &self.members[&target];
                    each(code, &mut |n| {
                        if let Node::Stmt(Stmt::Return(Some(x))) = n {
                            match self.range(code, code.vars(), x, open) {
                                Some(r) => out = Some(out.map_or(r, |o| join(o, r))),
                                None => known = false,
                            }
                        }
                    });
                }
                open.pop();
                out.filter(|_| known)
            }
            ExprKind::Rt { f, args } => {
                let arg = |i: usize| args.get(i).and_then(Option::as_ref);
                match f {
                    RtFn::MtGetrandmax => whole(i64::from(i32::MAX)),
                    RtFn::ToInt | RtFn::FloatToInt => Some(INT),
                    RtFn::Count | RtFn::Strlen | RtFn::Time | RtFn::NowTimestamp => {
                        Some((0, COUNTED))
                    }
                    RtFn::IntMod => match self.range(code, vars, arg(1)?, open)? {
                        (n, m) if n == m && n != 0 => Some((1 - n.abs(), n.abs() - 1)),
                        _ => None,
                    },
                    RtFn::MtRandRange | RtFn::RandomInt => {
                        let from = self.range(code, vars, arg(0)?, open)?;
                        Some(join(from, self.range(code, vars, arg(1)?, open)?))
                    }
                    RtFn::IntAdd | RtFn::IntSub | RtFn::IntMul => {
                        let (a, b) = self.range(code, vars, arg(0)?, open)?;
                        let (c, d) = self.range(code, vars, arg(1)?, open)?;
                        let (low, high) = match f {
                            RtFn::IntAdd => (a + c, b + d),
                            RtFn::IntSub => (a - d, b - c),
                            _ => {
                                let all = [a * c, a * d, b * c, b * d];
                                (*all.iter().min()?, *all.iter().max()?)
                            }
                        };
                        let fits = low >= i128::from(i64::MIN) && high <= i128::from(i64::MAX);
                        fits.then_some((low, high))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The integers of a place that is given `values` and nothing else. One that only counts,
    /// a small step at a time from a known start, never comes near the last integer.
    fn held(
        &self,
        code: &Code,
        vars: &Given,
        values: &[Expr],
        name: &str,
        open: &mut Vec<String>,
    ) -> Range {
        if open.iter().any(|o| o == name) {
            return None;
        }
        open.push(name.to_owned());
        let mut out: Range = None;
        let mut known = true;
        for v in values {
            let r = match steps(peel(v), name) {
                // It only counts on.
                Some(0..) => Some((0, STEPPED)),
                Some(_) => Some((-STEPPED, STEPPED)),
                None => self.range(code, vars, v, open),
            };
            match r {
                Some(r) => out = Some(out.map_or(r, |o| join(o, r))),
                None => known = false,
            }
        }
        let cap = name.strip_prefix('|').and_then(|v| capped(code, v));
        if let Some((most, value)) = cap
            && let Some((_, n)) = self.range(code, vars, &most, open)
            && let Some((low, high)) = self.range(code, vars, &value, open)
        {
            out = out.map(|(a, _)| (a.min(low), n.max(high)));
        }
        open.pop();
        out.filter(|_| known)
    }

    /// Whether `e` may be a float, or hold an object: what an untyped value may be unless the
    /// code says something else.
    fn loose(&self, code: &Code, vars: &Given, e: &Expr) -> bool {
        self.loose_in(code, vars, e, &mut Vec::new())
    }

    fn loose_in(&self, code: &Code, vars: &Given, e: &Expr, open: &mut Vec<String>) -> bool {
        let e = peel(e);
        match scalar(&e.ty) {
            Ty::Float => {
                return match &e.kind {
                    ExprKind::Float(f) => !f.is_finite() || f.abs() >= 9e18,
                    _ => true,
                };
            }
            Ty::Value => {}
            _ => return false,
        }
        let any = |list: &[&Expr]| {
            list.iter()
                .any(|x| self.loose_in(code, vars, x, &mut open.clone()))
        };
        match &e.kind {
            ExprKind::Str(_)
            | ExprKind::Int(_)
            | ExprKind::RawInt(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::ArrayLit(_)
            | ExprKind::ArrExcept { .. } => false,
            ExprKind::Float(f) => !f.is_finite() || f.abs() >= 9e18,
            ExprKind::ClassConst { .. } => !matches!(
                self.constant(e),
                Some(
                    Constant::Array(_)
                        | Constant::Scalar(
                            ScalarLit::Int(_) | ScalarLit::Str(_) | ScalarLit::Bool(_),
                            _
                        )
                )
            ),
            ExprKind::Ternary {
                then, otherwise, ..
            } => any(&[&**then, &**otherwise]),
            ExprKind::Coalesce { left, default } => {
                let left = match &**left {
                    OptRead::Value { x, .. } => any(&[x]),
                    OptRead::Index { .. } => true,
                };
                left || any(&[&**default])
            }
            ExprKind::Var(v) => {
                let Some(values) = vars.of(v) else {
                    return true;
                };
                if open.contains(v) {
                    return false;
                }
                open.push(v.clone());
                let found = values.iter().any(|x| self.loose_in(code, vars, x, open));
                open.pop();
                found
            }
            ExprKind::Rt { f, args } => {
                let arg = |i: usize| args.get(i).and_then(Option::as_ref);
                match f {
                    RtFn::Base64Decode
                    | RtFn::JsonEncode
                    | RtFn::Explode
                    | RtFn::StrReplace
                    | RtFn::ArrayRand
                    | RtFn::ArrayKeys
                    | RtFn::ArrayValues
                    | RtFn::ArrayFlip
                    | RtFn::ArrayDiffKey
                    | RtFn::ArrayFill
                    | RtFn::ArrayMerge
                    | RtFn::ArrayMap
                    | RtFn::ArrayFilter
                    | RtFn::ArrayFilterTruthy
                    | RtFn::ToArray => false,
                    RtFn::Hexdec => !arg(0).is_some_and(|a| self.short(code, a)),
                    RtFn::Config => arg(0).is_none_or(|k| {
                        self.config_float(k, arg(1), &|d| self.loose(code, vars, d))
                    }),
                    _ => true,
                }
            }
            _ => true,
        }
    }

    /// Whether an element of `e` may be a float.
    fn loose_items(&self, code: &Code, vars: &Given, e: &Expr) -> bool {
        let e = peel(e);
        match &e.kind {
            ExprKind::ArrayLit(items) => items.iter().any(|(_, v)| self.loose(code, vars, v)),
            ExprKind::ClassConst { .. } => match self.constant(e) {
                Some(Constant::Array(a)) => self.loose_items(code, vars, a),
                _ => true,
            },
            ExprKind::Rt { f, args } => match f {
                RtFn::Explode | RtFn::ArrayKeys | RtFn::ArrayFlip => false,
                RtFn::ArrayValues | RtFn::ArrayMerge => args
                    .iter()
                    .flatten()
                    .any(|a| self.loose_items(code, vars, a)),
                _ => true,
            },
            _ => true,
        }
    }

    /// Whether `e` is text of at most 15 characters, which no hexadecimal number too large for
    /// an integer has.
    fn short(&self, code: &Code, e: &Expr) -> bool {
        let e = peel(e);
        match &e.kind {
            ExprKind::Str(s) => s.len() <= 15,
            ExprKind::Rt {
                f: RtFn::Substr,
                args,
            } => matches!(
                args.get(2).and_then(Option::as_ref).map(|n| &peel(n).kind),
                Some(ExprKind::Int(0..=15) | ExprKind::RawInt(0..=15))
            ),
            ExprKind::Var(v) => code.vars().of(v).is_some_and(|values| {
                values
                    .iter()
                    .all(|x| !matches!(peel(x).kind, ExprKind::Var(_)) && self.short(code, x))
            }),
            _ => false,
        }
    }

    // -- configuration -------------------------------------------------------------------------

    /// The settings that aren't read.
    fn unread(&self) -> impl Iterator<Item = &str> {
        self.app.php_config.iter().filter_map(|(key, value)| {
            let tail = key.strip_suffix(UNREAD_SETTING);
            match (tail, value) {
                (Some(under), _) => Some(under.trim_end_matches('.')),
                (None, PhpConfigValue::Missing) => Some(key.as_str()),
                _ => None,
            }
        })
    }

    /// Whether `config($key)` may stop.
    fn config_stops(&self, code: &Code, key: &Expr) -> bool {
        if text(key).is_none()
            && let Some(all) = self.texts(code, key, &mut Vec::new())
            && !all.is_empty()
        {
            return all.iter().any(|key| self.setting_stops(key));
        }
        if let Some(key) = text(key) {
            return self.setting_stops(key);
        }
        let start = match &peel(key).kind {
            ExprKind::Rt {
                f: RtFn::Concat,
                args,
            } => args.first().and_then(Option::as_ref).and_then(text),
            _ => None,
        };
        let start = start.unwrap_or_default();
        self.unread()
            .any(|m| m.starts_with(start) || start.starts_with(m))
    }

    /// Whether the setting `key` isn't read.
    fn setting_stops(&self, key: &str) -> bool {
        let within = |a: &str, b: &str| {
            a.strip_prefix(b)
                .is_some_and(|r| r.is_empty() || r.starts_with('.') || b.is_empty())
        };
        let read =
            |(k, v): &(String, PhpConfigValue)| k == key && !matches!(v, PhpConfigValue::Missing);
        !self.app.php_config.iter().any(read)
            && self.unread().any(|m| within(m, key) || within(key, m))
    }

    /// Whether `config($key, $default)` may be a float; `loose`: whether the default may.
    fn config_float(
        &self,
        key: &Expr,
        default: Option<&Expr>,
        loose: &dyn Fn(&Expr) -> bool,
    ) -> bool {
        fn float(v: &PhpLiteral) -> bool {
            match v {
                PhpLiteral::Float(_) | PhpLiteral::Cast(PhpCast::Float, _) => true,
                PhpLiteral::Env { default, .. } => float(default),
                PhpLiteral::List(items) => items.iter().any(float),
                _ => false,
            }
        }
        let Some(key) = text(key) else {
            return true;
        };
        let under = format!("{key}.");
        let set = |v: &PhpConfigValue| match v {
            PhpConfigValue::Env { default, .. } | PhpConfigValue::Literal(default) => {
                float(default)
            }
            PhpConfigValue::Missing => false,
        };
        let found = self.app.php_config.iter();
        found
            .clone()
            .any(|(k, v)| (k == key || k.starts_with(&under)) && set(v))
            || default.is_some_and(|d| {
                !matches!(peel(d).kind, ExprKind::Null)
                    && !found.clone().any(|(k, _)| k == key)
                    && loose(d)
            })
    }

    // -- reasons -------------------------------------------------------------------------------

    /// Whether the app's PHP may be older than `minor`, and may not.
    fn split(&self, minor: u32) -> bool {
        let minors = &self.app.php_versions.minors;
        minors.iter().any(|m| *m < (8, minor)) && minors.iter().any(|m| *m >= (8, minor))
    }

    /// Why `code`'s own operations may stop.
    fn reasons(&self, code: &Code) -> Vec<String> {
        let vars = code.vars();
        let mut found: BTreeSet<String> = BTreeSet::new();
        let mut consts: Vec<Expr> = Vec::new();
        each(code, &mut |n| match n {
            Node::Stmt(s) => {
                let mut keys: Vec<&Expr> = Vec::new();
                match s {
                    Stmt::SetPath { keys: k, .. } => keys.extend(k.iter().flatten()),
                    Stmt::Unset { key, .. } => keys.push(key),
                    Stmt::List { items, .. } => {
                        for item in items {
                            keys.extend(&item.key);
                            if let ListTarget::Path { keys: k, .. } = &item.target {
                                keys.extend(k.iter().flatten());
                            }
                        }
                    }
                    _ => {}
                }
                if self.split(5) && keys.iter().any(|k| self.loose(code, vars, k)) {
                    found.insert(KEY.to_owned());
                }
            }
            Node::Expr(e) => {
                if let Some(Constant::Array(a)) = self.constant(e) {
                    consts.push((**a).clone());
                }
                found.extend(self.reason(code, vars, e));
            }
        });
        for e in consts {
            let of = Code {
                exprs: vec![e],
                ..Code::default()
            };
            each(&of, &mut |n| {
                if let Node::Expr(e) = n {
                    found.extend(self.reason(&of, &Given::default(), e));
                }
            });
        }
        if code.never && self.split(4) {
            found.insert("the end of a `never` method, which PHP versions word differently".into());
        }
        if code.at.is_empty() {
            return found.into_iter().collect();
        }
        let at = format!("in `{}` ({})", code.key, code.at);
        found.into_iter().map(|w| format!("{w}, {at}")).collect()
    }

    fn reason(&self, code: &Code, vars: &Given, e: &Expr) -> Option<String> {
        let loose = |x: &Expr| self.loose(code, vars, x);
        let why = match &e.kind {
            ExprKind::Truthy(x) | ExprKind::ToStr(x) if self.split(5) && loose(x) => NAN,
            ExprKind::FromValue { x, strict: false }
                if self.split(5) && scalar(&e.ty) != &Ty::Value && loose(x) =>
            {
                CAST
            }
            ExprKind::EnumFrom { value, .. } if self.split(5) && loose(value) => CAST,
            ExprKind::Closure(c)
                if self.split(5)
                    && !c.strict
                    && matches!(scalar(&c.param_ty), Ty::Int | Ty::Str | Ty::Bool) =>
            {
                CAST
            }
            ExprKind::ArrayLit(items)
                if self.split(5) && items.iter().filter_map(|(k, _)| k.as_ref()).any(loose) =>
            {
                KEY
            }
            ExprKind::Coalesce { left, .. } if self.split(5) => {
                let mut keys = Vec::new();
                read_keys(left, &mut keys);
                keys.into_iter().any(loose).then_some(KEY)?
            }
            ExprKind::Isset(items) if self.split(5) => {
                let mut keys = Vec::new();
                for o in items {
                    read_keys(o, &mut keys);
                }
                keys.into_iter().any(loose).then_some(KEY)?
            }
            ExprKind::Empty(o) if self.split(5) => match &**o {
                OptRead::Value { x, .. } => loose(x).then_some(NAN)?,
                OptRead::Index { .. } => NAN,
            },
            ExprKind::Match(m)
                if m.default.is_none()
                    && self.split(4)
                    && (matches!(scalar(&peel(&m.subject).ty), Ty::Obj(_))
                        || loose(&m.subject)) =>
            {
                "a `match` without an arm for an enum's case, which PHP versions word differently"
            }
            ExprKind::ContainerBuild(_) => {
                "`app($class)` of a class the generated code doesn't know"
            }
            ExprKind::Rt { f, args } => return self.runtime(code, vars, *f, args),
            _ => return None,
        };
        Some(why.to_owned())
    }

    /// Why the runtime function `f` may stop with these arguments. Every function is listed, so a
    /// new one says here what it does.
    fn runtime(&self, code: &Code, vars: &Given, f: RtFn, args: &[Option<Expr>]) -> Option<String> {
        let arg = |i: usize| args.get(i).and_then(Option::as_ref);
        let loose = |i: usize| arg(i).is_some_and(|a| self.loose(code, vars, a));
        let items = |i: usize| arg(i).is_some_and(|a| self.loose_items(code, vars, a));
        let words = || self.split(4) || self.split(5) || self.split(6);
        let filled = |i: usize| arg(i).is_none_or(|a| text(a).is_some_and(|t| !t.is_empty()));
        let range = |x: &Expr| self.range(code, vars, x, &mut Vec::new());
        let rounds = || !matches!(self.app.rounding, Some(Rounding::Php83 | Rounding::Php84));
        let decimals = || {
            arg(1).is_some_and(|d| {
                range(d).is_none_or(|(a, b)| a < i128::from(i32::MIN) || b > i128::from(i32::MAX))
            })
        };
        let why = match f {
            RtFn::IntAdd | RtFn::IntSub | RtFn::IntMul => {
                let whole = Expr {
                    kind: ExprKind::Rt {
                        f,
                        args: args.to_vec(),
                    },
                    ty: Ty::Int,
                };
                range(&whole).is_none().then_some(OVERFLOW)?
            }
            RtFn::ToStr | RtFn::FloatToStr | RtFn::ToArray => {
                (self.split(5) && loose(0)).then_some(NAN)?
            }
            RtFn::Implode => (self.split(5) && items(1)).then_some(NAN)?,
            RtFn::ArrayFilterTruthy => (self.split(5) && items(0)).then_some(NAN)?,
            RtFn::ToInt | RtFn::FloatToInt => (self.split(5) && loose(0)).then_some(CAST)?,
            RtFn::Modulo => (self.split(5) && (loose(0) || loose(1))).then_some(CAST)?,
            RtFn::Get => (self.split(5) && loose(1)).then_some(KEY)?,
            RtFn::ArrayKeyExists => (self.split(5) && loose(0)).then_some(KEY)?,
            RtFn::Trim | RtFn::Rtrim | RtFn::Ltrim => (self.split(6) && arg(1).is_none())
                .then_some("a form feed at the edge of trimmed text, which PHP 8.6 trims")?,
            RtFn::Hexdec => (self.split(6) && !arg(0).is_some_and(|a| self.short(code, a)))
                .then_some(
                    "a hexadecimal number too large for an integer, which PHP 8.6 warns of",
                )?,
            RtFn::Explode => (words() && !filled(0))
                .then_some("an empty separator, which PHP versions word differently")?,
            RtFn::StrPad => (words() && !filled(2))
                .then_some("an empty padding, which PHP versions word differently")?,
            RtFn::ArrayRand => words()
                .then_some("`array_rand()` of no elements, which PHP versions word differently")?,
            RtFn::Sprintf => {
                let all = arg(0).and_then(text).and_then(formats);
                let kinds = |ok: &dyn Fn(char) -> bool| {
                    all.as_ref().is_some_and(|a| a.iter().all(|(_, k)| ok(*k)))
                };
                if !kinds(&|k| "sdxXcobu".contains(k)) {
                    words().then_some("a number `sprintf()` writes differently in PHP versions")?
                } else {
                    let mut given = args.iter().skip(1).flatten();
                    let any = given.any(|a| self.loose(code, vars, a));
                    (self.split(5) && any).then_some(CAST)?
                }
            }
            RtFn::Hash | RtFn::HashHmac => {
                let known = arg(0)
                    .and_then(text)
                    .is_some_and(|t| t.eq_ignore_ascii_case("sha256"));
                (!known).then_some("a hash with another algorithm than sha256")?
            }
            RtFn::JsonEncode => {
                let known = arg(1).is_none_or(|e| flags(e).is_some_and(|n| n & !JSON_FLAGS == 0));
                (!known)
                    .then_some("`json_encode()` with flags the generated code doesn't follow")?
            }
            RtFn::Config => arg(0)
                .is_none_or(|k| self.config_stops(code, k))
                .then_some("`config()` of a setting PHP computes")?,
            RtFn::Min | RtFn::Max => {
                let one = args.len() == 1 && items(0);
                (one || args.len() > 1 && (0..args.len()).any(loose))
                    .then_some("`min()` or `max()` of NAN")?
            }
            RtFn::Round | RtFn::RoundValue => rounds().then_some(ROUND)?,
            RtFn::NumberFormat | RtFn::NumberFormatValue if rounds() => ROUND,
            RtFn::NumberFormat | RtFn::NumberFormatValue | RtFn::NumberFormatLong => {
                decimals().then_some("`number_format()` with a count of decimals past 32 bits")?
            }
            RtFn::Strlen
            | RtFn::Substr
            | RtFn::Strtoupper
            | RtFn::Strtolower
            | RtFn::Ucfirst
            | RtFn::Bin2hex
            | RtFn::Base64Encode
            | RtFn::Base64Decode
            | RtFn::Strtr
            | RtFn::StrReplace
            | RtFn::StrContains
            | RtFn::StrStartsWith
            | RtFn::StrEndsWith
            | RtFn::StrRepeat
            | RtFn::Dechex
            | RtFn::HashEquals
            | RtFn::JsonDecodeAssoc
            | RtFn::Concat
            | RtFn::IntToStr
            | RtFn::BoolToStr
            | RtFn::Count
            | RtFn::ArrayValues
            | RtFn::ArrayKeys
            | RtFn::ArraySum
            | RtFn::ArrayFlip
            | RtFn::ArrayDiffKey
            | RtFn::ArrayFill
            | RtFn::InArray
            | RtFn::ArrayIsList
            | RtFn::ArrayMerge
            | RtFn::ArrayMap
            | RtFn::ArrayFilter
            | RtFn::IsArray
            | RtFn::IsInt
            | RtFn::IsString
            | RtFn::IsNumeric
            | RtFn::IntMod
            | RtFn::Intdiv
            | RtFn::Add
            | RtFn::Sub
            | RtFn::Mul
            | RtFn::Div
            | RtFn::Fdiv
            | RtFn::Pow
            | RtFn::Neg
            | RtFn::Shl
            | RtFn::Shr
            | RtFn::Abs
            | RtFn::ToFloat
            | RtFn::Compare
            | RtFn::Lt
            | RtFn::Le
            | RtFn::Gt
            | RtFn::Ge
            | RtFn::Identical
            | RtFn::LooseEq
            | RtFn::MtSrand
            | RtFn::MtRand
            | RtFn::MtRandRange
            | RtFn::MtGetrandmax
            | RtFn::RandomInt
            | RtFn::RandomBytes
            | RtFn::Time
            | RtFn::NowTimestamp => return None,
        };
        Some(why.to_owned())
    }
}

const OVERFLOW: &str = "an integer operation whose result may leave the integers";
const CAST: &str = "a number too large for an integer made one, which PHP 8.5 warns of";
const NAN: &str = "NAN made text, an array or a bool, which PHP 8.5 warns of";
const KEY: &str = "a key that is a number too large for an integer, which PHP 8.5 warns of";
const ROUND: &str = "a number PHP versions round differently";

type Range = Option<(i128, i128)>;

const INT: (i128, i128) = (i64::MIN as i128, i64::MAX as i128);

fn join(a: (i128, i128), b: (i128, i128)) -> (i128, i128) {
    (a.0.min(b.0), a.1.max(b.1))
}

fn island_code(island: &Island) -> Code {
    match island {
        Island::Value(value, _) => Code {
            exprs: vec![(**value).clone()],
            ..Code::default()
        },
        Island::Block(block, _) => Code {
            stmts: block.stmts.clone(),
            ..Code::default()
        },
    }
}

/// The type but for null.
fn scalar(ty: &Ty) -> &Ty {
    match ty {
        Ty::Opt(t) => scalar(t),
        t => t,
    }
}

/// `e` without what only changes how its value is held.
fn peel(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Owned(x)
        | ExprKind::Cloned(x)
        | ExprKind::NonNull(x)
        | ExprKind::SomeOf(x)
        | ExprKind::ToValue { x, .. }
        | ExprKind::IntValue(x)
        | ExprKind::Scoped { x, .. } => peel(x),
        _ => e,
    }
}

/// The text `e` writes out.
fn text(e: &Expr) -> Option<&str> {
    match &peel(e).kind {
        ExprKind::Str(s) => Some(s),
        _ => None,
    }
}

fn is_false(e: &Expr) -> bool {
    matches!(peel(e).kind, ExprKind::Bool(false))
}

/// Whether `e` can only be an array: what a call, a parameter or an element is isn't known.
fn is_array(code: &Code, e: &Expr) -> bool {
    match &peel(e).kind {
        ExprKind::Var(v) => code.vars().of(v).is_some_and(|values| {
            values
                .iter()
                .all(|x| !matches!(peel(x).kind, ExprKind::Var(_)) && is_array(code, x))
        }),
        ExprKind::ArrayLit(_)
        | ExprKind::ClassConst {
            kind: ConstKind::Array,
            ..
        } => true,
        ExprKind::Rt { f, .. } => matches!(
            f,
            RtFn::Explode
                | RtFn::ArrayKeys
                | RtFn::ArrayValues
                | RtFn::ArrayFlip
                | RtFn::ArrayDiffKey
                | RtFn::ArrayFill
                | RtFn::ArrayMerge
                | RtFn::ArrayMap
                | RtFn::ArrayFilter
                | RtFn::ArrayFilterTruthy
                | RtFn::ToArray
        ),
        _ => false,
    }
}

/// The flags `e` writes out.
fn flags(e: &Expr) -> Option<i64> {
    match &peel(e).kind {
        ExprKind::Int(n) | ExprKind::RawInt(n) => Some(*n),
        ExprKind::Bit {
            op: crate::php_ir::BitOp::Or,
            a,
            b,
        } => Some(flags(a)? | flags(b)?),
        _ => None,
    }
}

/// The `N` and the `B` of `$v = A; if ($v >= N) { $v = B; }`, when the variable `name` is given
/// nothing else: it is read behind the `if` only, so it is `B` or at most `N`.
fn capped(code: &Code, name: &str) -> Option<(Expr, Expr)> {
    fn given<'s>(s: &'s Stmt, name: &str) -> Option<&'s Expr> {
        match s {
            Stmt::Let { var, value, .. } | Stmt::Assign { var, value } if var == name => {
                Some(value)
            }
            _ => None,
        }
    }
    fn is_it(e: &Expr, name: &str) -> bool {
        matches!(&peel(e).kind, ExprKind::Var(v) if v == name)
    }
    fn within(stmts: &[Stmt], name: &str) -> Option<(Expr, Expr)> {
        stmts.windows(2).find_map(|two| {
            let first = given(&two[0], name)?;
            let Stmt::If {
                branches,
                otherwise: None,
            } = &two[1]
            else {
                return None;
            };
            let [(cond, body)] = &branches[..] else {
                return None;
            };
            let [then] = &body[..] else {
                return None;
            };
            let cond = match &cond.kind {
                ExprKind::Truthy(x) => x,
                _ => cond,
            };
            let ExprKind::Cmp {
                op: CmpOp::Ge | CmpOp::Gt,
                a,
                b,
            } = &cond.kind
            else {
                return None;
            };
            let then = given(then, name)?;
            let again = |e: &Expr| {
                let of = Code {
                    exprs: vec![e.clone()],
                    ..Code::default()
                };
                let mut found = false;
                each(&of, &mut |n| {
                    found |= matches!(n, Node::Expr(e) if is_it(e, name));
                });
                found
            };
            let known = is_it(a, name) && !again(first) && !again(b) && !again(then);
            known.then(|| ((**b).clone(), then.clone()))
        })
    }
    if code.vars().of(name)?.len() != 2 {
        return None;
    }
    let mut out = within(&code.stmts, name);
    each(code, &mut |n| {
        let Node::Stmt(s) = n else {
            return;
        };
        let blocks: Vec<&[Stmt]> = match s {
            Stmt::If {
                branches,
                otherwise,
            } => {
                let all = branches.iter().map(|(_, b)| &b[..]);
                all.chain(otherwise.as_deref()).collect()
            }
            Stmt::Foreach { body, .. } | Stmt::While { body, .. } => vec![&body[..]],
            _ => Vec::new(),
        };
        for b in blocks {
            out = out.take().or_else(|| within(b, name));
        }
    });
    out
}

/// The small number `e` adds to the place `name` (`|variable`, `$property`).
fn steps(e: &Expr, name: &str) -> Option<i64> {
    let ExprKind::Rt {
        f: f @ (RtFn::IntAdd | RtFn::IntSub),
        args,
    } = &e.kind
    else {
        return None;
    };
    let [Some(place), Some(step)] = &args[..] else {
        return None;
    };
    let same = match &peel(place).kind {
        ExprKind::Var(v) => name.strip_prefix('|') == Some(v.as_str()),
        ExprKind::Prop { object, field } => {
            matches!(object.kind, ExprKind::This)
                && name.strip_prefix('$') == Some(field.php.as_str())
        }
        _ => false,
    };
    match &peel(step).kind {
        ExprKind::Int(n) | ExprKind::RawInt(n) if same && n.abs() <= 1 << 20 => {
            Some(if matches!(f, RtFn::IntSub) { -n } else { *n })
        }
        _ => None,
    }
}

/// The conversions of a `sprintf()` format, each with whether it has a precision; `None` for one
/// that takes its width, precision or argument from elsewhere.
fn formats(format: &str) -> Option<Vec<(bool, char)>> {
    let mut out = Vec::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        let mut cut = false;
        loop {
            match chars.next()? {
                '%' => break,
                '.' => cut = true,
                '*' | '$' | '\'' => return None,
                'l' | '0'..='9' | '-' | '+' | ' ' => {}
                kind => {
                    out.push((cut, kind));
                    break;
                }
            }
        }
    }
    Some(out)
}
