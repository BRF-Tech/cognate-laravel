//! PHP shares an object's handle. Keep borrows and transfers of a fresh
//! object, but refuse a translated copy when a call could distinguish it.
//! Inspect the typed trees, including defaults and inline callbacks.

use super::{Boots, K, World, ir, pi};
use pi::{Expr, FieldInit, Stmt, Ty};
use std::collections::BTreeSet;

pub(super) const GAP: &str = "copy of an object that can change under another name";

fn object(ty: &Ty) -> Option<&str> {
    match ty {
        Ty::Obj(c) => Some(&c.fqn),
        Ty::Opt(inner) => object(inner),
        _ => None,
    }
}

/// Wrapping a place for a parameter or a nullable slot doesn't give it
/// a new identity.
fn source(mut x: &Expr) -> &Expr {
    while let K::NonNull(inner)
    | K::DerefRef(inner)
    | K::OptRef(inner)
    | K::Owned(inner)
    | K::Cloned(inner)
    | K::SomeOf(inner)
    | K::Upcast(inner)
    | K::Ref { x: inner, .. }
    | K::Scoped { x: inner, .. } = &x.kind
    {
        x = inner;
    }
    x
}

fn root(x: &Expr) -> &Expr {
    let mut base = source(x);
    while let K::Prop { object, .. } = &base.kind {
        base = source(object);
    }
    base
}

fn variable(x: &Expr) -> Option<&str> {
    match &source(x).kind {
        K::Var(var) => Some(var),
        _ => None,
    }
}

fn field_parameter(init: &FieldInit) -> Option<&str> {
    match init {
        FieldInit::Param { var, .. } => Some(var),
        FieldInit::Expr(x) => variable(x),
        _ => None,
    }
}

/// Constructor parameters transferred into fields. Named and default
/// arguments have already been arranged in signature order by call_args.
fn retained(world: &World, ctor: &pi::Constructor) -> BTreeSet<usize> {
    let pi::CtorBody::Translated { fields, block, .. } = &ctor.body else {
        return BTreeSet::new();
    };
    let initial = fields.iter().filter_map(|(_, f)| field_parameter(f));
    let assigned = block.stmts.iter().filter_map(|s| match s {
        Stmt::SetProp { value, .. } => variable(value),
        _ => None,
    });
    initial
        .chain(assigned)
        .filter_map(|v| {
            ctor.sig
                .params
                .iter()
                .position(|p| p.var == v && object(&p.ty).is_some_and(|c| !world.is_enum(c)))
        })
        .collect()
}

impl World {
    /// Only a pure, argument-free read of this exact nullable field can
    /// stand in for a call. Inspect the first translation before refusing
    /// the general object return on the copy pass.
    fn nullable_field<'a>(&self, method: &'a pi::Method) -> Option<&'a pi::Member> {
        if !method.public
            || method.sig.receiver != pi::Receiver::Ref
            || !method.sig.params.is_empty()
            || !matches!(&method.sig.ret, Ty::Opt(t) if object(t).is_some_and(|c| self.changes(c)))
        {
            return None;
        }
        let pi::MethodBody::Translated { block, .. } = &method.body else {
            return None;
        };
        let [Stmt::Return(Some(result))] = block.stmts.as_slice() else {
            return None;
        };
        let K::Owned(read) = &result.kind else {
            return None;
        };
        let K::Prop { object, field } = &read.kind else {
            return None;
        };
        (matches!(&object.kind, K::This) && read.ty == method.sig.ret).then_some(field)
    }

    /// Learn the call sites that transfer an argument to a field before
    /// inspecting callers (including callers declared before the constructor).
    /// Walk the first pass in place, without rebuilding or cloning its trees.
    pub(super) fn needs_copy_pass(
        &mut self,
        modules: &mut [ir::ServiceModule],
        boots: &mut Boots,
    ) -> bool {
        // Even an app with no service-side mutations can change an
        // object inside a handler fragment. Keep the field transfers
        // so that the fragment can prove ownership through nested new.
        for item in modules.iter().flat_map(|m| &m.items) {
            if let pi::ClassBody::Struct(s) = &item.body {
                let kept = retained(self, &s.ctor);
                if !kept.is_empty() {
                    self.retained.insert(item.class.fqn.clone(), kept);
                }
                // A field with no initializer can still be uninitialized in PHP.
                if !self.is_extended(&item.class.fqn)
                    && let pi::CtorBody::Translated { fields, .. } = &s.ctor.body
                {
                    for method in &s.methods {
                        if let Some(field) = self.nullable_field(method)
                            && fields.iter().any(|(f, init)| {
                                f == field
                                    && matches!(init, FieldInit::Expr(_) | FieldInit::Param { .. })
                            })
                        {
                            let key = pi::member_key(&item.class.fqn, &method.member.php);
                            self.null_fields.insert(key, field.clone());
                        }
                    }
                }
            }
        }
        if self.objects.changed.is_empty() {
            return false;
        }
        for item in modules.iter_mut().flat_map(|m| &mut m.items) {
            let methods = match &mut item.body {
                pi::ClassBody::Trait(_) => continue,
                pi::ClassBody::Enum(e) => &mut e.methods,
                pi::ClassBody::Struct(s) => {
                    if let pi::CtorBody::Translated { fields, block, .. } = &mut s.ctor.body
                        && constructor(self, &s.ctor.sig, fields, block).is_some()
                    {
                        return true;
                    }
                    &mut s.methods
                }
            };
            for method in methods {
                if let pi::MethodBody::Translated { block, .. } = &mut method.body {
                    let params = method.sig.params.iter().map(|p| p.var.clone()).collect();
                    let check = Check::new(self, &params);
                    if block
                        .stmts
                        .iter_mut()
                        .any(|s| check.stmt(s, true).is_some())
                    {
                        return true;
                    }
                }
            }
        }
        boots.code.values_mut().any(|b| {
            std::iter::once(&mut b.new)
                .chain(&mut b.calls)
                .any(|e| provider(self, e).is_some())
        })
    }
}

/// A new wrapper can still contain a copy of an existing operand.
/// Follow only constructor arguments that actually become fields.
fn fresh(world: &World, x: &Expr) -> bool {
    let x = source(x);
    match &x.kind {
        K::New { class, args } => world.retained.get(&class.fqn).is_none_or(|slots| {
            slots
                .iter()
                .all(|&i| args.get(i).is_some_and(|arg| fresh(world, arg)))
        }),
        K::Null | K::EnumCase { .. } => true,
        _ => false,
    }
}

struct Check<'a> {
    world: &'a World,
    params: &'a BTreeSet<String>,
    kept: BTreeSet<String>,
    /// Handler operands are copies. Only objects created inside the
    /// translated fragment can safely change there.
    island_locals: Option<BTreeSet<String>>,
}

impl<'a> Check<'a> {
    fn new(world: &'a World, params: &'a BTreeSet<String>) -> Self {
        Self {
            world,
            params,
            kept: BTreeSet::new(),
            island_locals: None,
        }
    }

    fn changing(&self, ty: &Ty) -> Option<String> {
        object(ty)
            .filter(|c| self.world.changes(c))
            .map(str::to_owned)
    }

    fn mutation(&self, receiver: &Expr) -> Option<String> {
        let base = root(receiver);
        if let Some(locals) = &self.island_locals
            && !fresh(self.world, base)
            && !variable(base).is_some_and(|v| locals.contains(v))
        {
            return object(&receiver.ty).map(str::to_owned);
        }
        if variable(base).is_some_and(|v| self.kept.contains(v)) {
            return self.changing(&base.ty);
        }
        None
    }

    fn expr(&self, e: &mut Expr) -> Option<String> {
        let issue = match &e.kind {
            K::Owned(x)
            | K::Cloned(x)
            | K::Upcast(x)
            | K::ToValue {
                x,
                read_only: false,
            } if source(x).is_place() => self.changing(&source(x).ty),
            K::FromValue { .. } => self.changing(&e.ty),
            K::Closure(c) => self.changing(&c.param_ty),
            K::New { class, args } => self.world.retained.get(&class.fqn).and_then(|slots| {
                slots.iter().find_map(|&i| {
                    let x = source(args.get(i)?);
                    x.is_place().then(|| self.changing(&x.ty)).flatten()
                })
            }),
            K::MethodCall {
                object: x, method, ..
            }
            | K::NullsafeCall {
                object: x, method, ..
            } if object(&x.ty).is_some_and(|c| self.world.method_mutates(c, &method.php)) => {
                self.mutation(x)
            }
            K::Ref {
                x, mutable: true, ..
            } => self.mutation(x),
            _ => None,
        };
        if issue.is_some() {
            return issue;
        }
        let mut stmt = None;
        let mut expr = None;
        e.for_each_child_mut(
            &mut |s| stmt = stmt.take().or_else(|| self.stmt(s, true)),
            &mut |x| expr = expr.take().or_else(|| self.expr(x)),
        );
        stmt.or(expr)
    }

    fn stmt(&self, s: &mut Stmt, recurse: bool) -> Option<String> {
        // A local can be handed back without leaving a second name behind.
        // Any assignment to it from an alias is itself checked at the write.
        if let Stmt::Return(Some(x)) = s
            && variable(x).is_some_and(|v| !self.params.contains(v))
        {
            return None;
        }
        if let Stmt::List { items, .. } = s {
            for item in items {
                if let pi::ListTarget::Var { ty, .. } = &item.target
                    && let Some(class) = self.changing(ty)
                {
                    return Some(class);
                }
            }
        }
        let mut stmt = None;
        let mut expr = None;
        s.for_each_child_mut(
            &mut |child| {
                if recurse && stmt.is_none() {
                    stmt = self.stmt(child, true);
                }
            },
            &mut |x| expr = expr.take().or_else(|| self.expr(x)),
        );
        stmt.or(expr)
    }
}

/// A single immediate transfer is checked at the caller. Keeping the
/// parameter twice, or changing it after that transfer, breaks sharing
/// even for a caller that passed a brand new object.
pub(super) fn constructor(
    world: &World,
    sig: &pi::Signature,
    fields: &mut [(pi::Member, FieldInit)],
    block: &mut pi::Block,
) -> Option<String> {
    let params = sig.params.iter().map(|p| p.var.clone()).collect();
    let mut check = Check::new(world, &params);
    let param = |var: &str| {
        let p = sig.params.iter().find(|p| p.var == var)?;
        object(&p.ty).filter(|c| world.changes(c))
    };
    for (_, init) in fields {
        if let Some(var) = field_parameter(init)
            && let Some(c) = param(var)
        {
            if !check.kept.insert(var.to_owned()) {
                return Some(c.to_owned());
            }
        } else if let FieldInit::Expr(x) = init
            && let Some(c) = check.expr(x)
        {
            return Some(c);
        }
    }
    for s in &mut block.stmts {
        if let Stmt::SetProp { value, .. } = s
            && let Some(var) = variable(value)
            && let Some(c) = param(var)
        {
            if !check.kept.insert(var.to_owned()) {
                return Some(c.to_owned());
            }
        } else if let Some(c) = check.stmt(s, true) {
            return Some(c);
        }
    }
    None
}

pub(super) fn statement(
    world: &World,
    params: &BTreeSet<String>,
    code: &mut [Stmt],
) -> Option<String> {
    let check = Check::new(world, params);
    code.iter_mut().find_map(|s| check.stmt(s, false))
}

pub(super) fn provider(world: &World, e: &mut Expr) -> Option<String> {
    Check::new(world, &BTreeSet::new()).expr(e)
}

pub(super) fn island_expr(world: &World, e: &mut Expr) -> Option<String> {
    let params = BTreeSet::new();
    let mut check = Check::new(world, &params);
    check.island_locals = Some(BTreeSet::new());
    check.expr(e)
}

pub(super) fn island_body(world: &World, block: &mut pi::Block) -> Option<String> {
    fn bindings(
        world: &World,
        s: &mut Stmt,
        new: &mut BTreeSet<String>,
        other: &mut BTreeSet<String>,
    ) {
        if let Stmt::Let { var, value, .. } | Stmt::Assign { var, value } = s {
            if fresh(world, value) {
                new.insert(var.clone());
            } else {
                other.insert(var.clone());
            }
        }
        s.for_each_child_mut(&mut |s| bindings(world, s, new, other), &mut |_| {});
    }
    let mut fresh = BTreeSet::new();
    let mut other = BTreeSet::new();
    for s in &mut block.stmts {
        bindings(world, s, &mut fresh, &mut other);
    }
    fresh.retain(|v| !other.contains(v));
    let params = BTreeSet::new();
    let mut check = Check::new(world, &params);
    check.island_locals = Some(fresh);
    block.stmts.iter_mut().find_map(|s| check.stmt(s, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::Facts;
    use crate::services::{Output, analyze};

    fn app(source: &str) -> Output {
        with_boot(source, "bump()")
    }

    fn with_boot(source: &str, call: &str) -> Output {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("app/Providers")).unwrap();
        std::fs::write(
            root.join("composer.json"),
            r#"{"autoload":{"psr-4":{"App\\":"app/"}}}"#,
        )
        .unwrap();
        let file = root.join("php-facts.json");
        std::fs::write(
            &file,
            r#"{"schema":"cognate.php-facts/1","laravel":{
                "routes":[],"models":[],"providers":["App\\Providers\\CounterProvider"]
            }}"#,
        )
        .unwrap();
        std::fs::write(
            root.join("app/Providers/CounterProvider.php"),
            r"<?php
            namespace App\Providers;
            use App\Counter;
            class CounterProvider extends \Illuminate\Support\ServiceProvider {
                public function register(): void { $this->app->singleton(Counter::class); }
                public function boot(): void { $this->app->make(Counter::class)->CALL; }
            }"
            .replace("CALL", call),
        )
        .unwrap();
        let classes = r"<?php
            namespace App;
            class Counter {
                public int $n = 0;
                public function bump(): int { $this->n++; return $this->n; }
                public function seed(int $n): void { $this->n = $n; }
            }
            class Boxed { public function __construct(public Counter $inner) {} }
        ";
        std::fs::write(root.join("app/Counter.php"), format!("{classes}{source}")).unwrap();
        let facts = Facts::load(root, &file, None).unwrap();
        analyze(&facts, &BTreeSet::new())
    }

    #[test]
    fn reassigning_a_borrowed_parameter_does_not_replace_the_callers_object() {
        let out = app(r"enum Tone { case High; case Low; }
            class Point { public function __construct(public int $x) {} }
            class Swap {
                public function __construct(Tone $value) { $value = Tone::High; }
                public function plain(Point $p): int { $p = new Point(7); return $p->x; }
                public function nullable(?Point $p): int { $p = new Point(8); return $p->x; }
                public function local(): int {
                    $p = new Point(1);
                    $before = $p->x;
                    $p = new Point(7);
                    return $before * 10 + $p->x;
                }
                public function value(Tone $t): Tone { $t = Tone::High; return $t; }
            }");
        let world = out.catalog.world.unwrap();
        let class = r"App\Swap";
        for method in ["plain", "nullable"] {
            assert!(!world.fully_translated(class, method), "{method}");
        }
        for method in ["value", "local", pi::CONSTRUCTOR] {
            assert!(world.fully_translated(class, method), "{method}");
        }
        let item = out
            .modules
            .iter()
            .flat_map(|m| &m.items)
            .find(|i| i.class.fqn == class)
            .unwrap();
        let pi::ClassBody::Struct(s) = &item.body else {
            panic!("missing class")
        };
        assert!(s.ctor.sig.params[0].reassigned);
        let method = s.methods.iter().find(|m| m.member.php == "value").unwrap();
        assert!(method.sig.params[0].reassigned);
    }

    #[test]
    fn nullable_getter_can_be_tested_without_transferring_its_result() {
        let out = app(r"class Holder {
                private ?Counter $item = null;
                private ?Counter $late;
                public function late(): ?Counter { return $this->late; }
                public function get(): ?Counter { return $this->item; }
                public function touch(): ?Counter {
                    $counter = new Counter;
                    $counter->bump();
                    return $this->item;
                }
            }
            class Reader {
                public function missing(): bool {
                    $holder = new Holder;
                    return $holder->get() === null;
                }
                public function present(Holder $holder): bool { return null !== $holder->get(); }
                public function uninitialized(Holder $h): bool { return $h->late() === null; }
                public function effect(Holder $holder): bool { return $holder->touch() === null; }
                public function read(Holder $holder): ?Counter { return $holder->get(); }
                public function both(Holder $holder): ?Counter {
                    if ($holder->get() === null) { return null; }
                    return $holder->get();
                }
            }");
        let world = out.catalog.world.unwrap();
        assert!(world.changes(r"App\Counter"));
        assert!(world.fully_translated(r"App\Reader", "missing"));
        assert!(world.fully_translated(r"App\Reader", "present"));
        assert!(!world.fully_translated(r"App\Holder", "get"));
        assert!(!world.fully_translated(r"App\Reader", "read"));
        assert!(!world.fully_translated(r"App\Reader", "both"));
        assert!(!world.fully_translated(r"App\Reader", "effect"));
        assert!(!world.fully_translated(r"App\Reader", "uninitialized"));
    }

    #[test]
    fn a_member_only_computes_when_each_call_names_its_method() {
        let out = app(r"interface Named { public function name(): string; }
            class Plain implements Named { public function name(): string { return 'plain'; } }
            class Trail {
                private const HIDDEN = ['secret'];
                public static function clean(array $row): array {
                    return array_diff_key($row, array_flip(self::HIDDEN));
                }
                public static function label(array $row): string { return implode(' ', self::clean($row)); }
                public static function down(int $n): int { return $n > 0 ? self::up($n - 1) : 0; }
                public static function up(int $n): int { return $n > 0 ? self::down($n - 1) : 1; }
                public static function plain(Plain $p): string { return $p->name(); }
                public static function named(Named $n): string { return $n->name(); }
                public static function through(): string { return self::named(new Plain); }
                public static function sent(): string { event('sent'); return ''; }
                public static function sends(): string { return self::sent(); }
            }");
        let world = out.catalog.world.unwrap();
        for method in ["clean", "label", "down", "up", "plain"] {
            assert!(
                world.only_computes(&pi::member_key(r"App\Trail", method)),
                "{method}"
            );
        }
        for method in ["named", "through"] {
            assert!(world.fully_translated(r"App\Trail", method), "{method}");
            assert!(
                !world.only_computes(&pi::member_key(r"App\Trail", method)),
                "{method}"
            );
        }
        for method in ["sent", "sends"] {
            assert!(
                !world.only_computes(&pi::member_key(r"App\Trail", method)),
                "{method}"
            );
        }
        // A singleton the providers fill comes from the container.
        assert!(!world.only_computes(&pi::member_key(r"App\Counter", pi::BOOTED)));
        assert!(!world.only_computes(r"App\Named::name"));
    }

    #[test]
    fn filling_a_singleton_once_is_distinct_from_mutating_it_afterwards() {
        let quiet = app(r"class Example {
                public function keep(Counter $c): Boxed { return new Boxed($c); }
            }");
        let world = quiet.catalog.world.unwrap();
        assert!(world.booted(r"App\Counter"));
        assert!(!world.changes(r"App\Counter"));
        assert!(world.fully_translated(r"App\Example", "keep"));

        let active = app(r"class Example {
                public function run(Counter $c): int {
                    $box = new Boxed($c);
                    $c->bump();
                    return $box->inner->n;
                }
            }");
        let world = active.catalog.world.unwrap();
        assert!(world.changes(r"App\Counter"));
        assert!(!world.booted(r"App\Counter"));
        assert!(!world.value_class(r"App\Boxed"));
        assert!(!world.fully_translated(r"App\Example", "run"));
        assert!(active.units.iter().flat_map(|u| &u.gaps).any(|g| {
            g.construct == GAP && g.location.as_deref().is_some_and(|s| s.starts_with("app/"))
        }));
    }

    #[test]
    fn a_nested_change_in_a_boot_argument_is_not_a_singleton_initializer() {
        let out = with_boot(
            r"class Example {
                public function keep(Counter $c): Boxed { return new Boxed($c); }
            }",
            "seed((new Counter)->bump())",
        );
        let world = out.catalog.world.unwrap();
        assert!(out.catalog.classes[r"App\Counter"].booted);
        assert!(world.changes(r"App\Counter"));
        assert!(!world.fully_translated(r"App\Example", "keep"));
    }

    #[test]
    fn a_constructor_borrow_or_fresh_transfer_is_safe_but_sharing_is_not() {
        let out = app(r"class Touch {
                public function __construct(Counter $x) { $x->bump(); }
            }
            class Twice {
                private Counter $a;
                private Counter $b;
                public function __construct(Counter $c) { $this->a = $c; $this->b = $c; }
            }
            class Late {
                public function __construct(public Counter $c) { $c->bump(); }
            }
            class Calls {
                public function make(): Counter { $c = new Counter; $c->bump(); return $c; }
                public function fresh(): Boxed { return new Boxed($this->make()); }
                public function borrow(Counter $c): void { new Touch($c); }
                public function keep(Counter $c): Boxed { return new Boxed(inner: $c); }
                public function read(Boxed $b): Counter { return $b->inner; }
                public function fromList(array $a): Counter { return $a[0]; }
            }");
        let world = out.catalog.world.unwrap();
        for method in ["make", "fresh", "borrow"] {
            assert!(world.fully_translated(r"App\Calls", method), "{method}");
        }
        for method in ["keep", "read", "fromList"] {
            assert!(!world.fully_translated(r"App\Calls", method), "{method}");
        }
        assert!(world.fully_translated(r"App\Boxed", pi::CONSTRUCTOR));
        assert!(!world.fully_translated(r"App\Twice", pi::CONSTRUCTOR));
        assert!(!world.fully_translated(r"App\Late", pi::CONSTRUCTOR));
    }

    #[test]
    fn an_inline_callback_uses_the_same_object_until_the_call_returns() {
        let out = app(r"class Captures {
                public function arrow(): int {
                    $c = new Counter;
                    $xs = array_map(fn ($v) => $c->bump(), [1, 2]);
                    return $c->n;
                }
                public function explicit(): int {
                    $c = new Counter;
                    $xs = array_map(function ($v) use ($c) { return $c->bump(); }, [1, 2]);
                    return $c->n;
                }
                public function filtered(): int {
                    $c = new Counter;
                    $xs = array_filter([1, 2], function ($v) use ($c) { return $c->bump(); });
                    return $c->n;
                }
                public function stored(): int {
                    $c = new Counter;
                    $f = function ($v) use ($c) { return $c->bump(); };
                    $c = new Counter;
                    return $f(1);
                }
                public function rebound(): int {
                    $c = new Counter;
                    $xs = array_map(function ($v) use ($c) { return $c->bump(); }, [
                        $c = new Counter,
                    ]);
                    return $c->n;
                }
            }");
        let world = out.catalog.world.unwrap();
        let class = r"App\Captures";
        let bump = pi::member_key(r"App\Counter", "bump");
        for name in ["arrow", "explicit", "filtered"] {
            assert!(world.fully_translated(class, name), "{name}");
            assert!(out.calls[&pi::member_key(class, name)].contains(&bump));
        }
        for name in ["stored", "rebound"] {
            assert!(!world.fully_translated(class, name), "{name}");
        }
        for reason in [
            "closure outside array_map/array_filter",
            "assignment inside an expression",
        ] {
            assert!(
                out.units
                    .iter()
                    .flat_map(|u| &u.gaps)
                    .any(|g| g.construct == reason)
            );
        }
    }

    #[test]
    fn a_fragment_may_mutate_its_own_new_object_but_not_a_copied_operand() {
        let world = app("").catalog.world.unwrap();
        let counter = world.cref(r"App\Counter");
        let boxed = world.cref(r"App\Boxed");
        let mutate = |kind| Expr {
            kind: K::MethodCall {
                object: Box::new(Expr {
                    kind: K::Prop {
                        object: Box::new(Expr {
                            kind,
                            ty: Ty::Obj(boxed.clone()),
                        }),
                        field: pi::Member {
                            php: "inner".to_owned(),
                            name: "inner".to_owned(),
                        },
                    },
                    ty: Ty::Obj(counter.clone()),
                }),
                method: pi::Member {
                    php: "bump".to_owned(),
                    name: "bump".to_owned(),
                },
                args: Vec::new(),
            },
            ty: Ty::Int,
        };
        let mut alias = mutate(K::Var("box".to_owned()));
        assert_eq!(
            island_expr(&world, &mut alias).as_deref(),
            Some(r"App\Counter")
        );
        let mut wrapped = mutate(K::New {
            class: boxed.clone(),
            args: vec![Expr {
                kind: K::Var("operand".to_owned()),
                ty: Ty::Obj(counter.clone()),
            }],
        });
        assert_eq!(
            island_expr(&world, &mut wrapped).as_deref(),
            Some(r"App\Counter")
        );
        let mut fresh = mutate(K::New {
            class: boxed.clone(),
            args: vec![Expr {
                kind: K::New {
                    class: counter.clone(),
                    args: Vec::new(),
                },
                ty: Ty::Obj(counter.clone()),
            }],
        });
        assert!(island_expr(&world, &mut fresh).is_none());
    }
}
