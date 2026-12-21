//! Object identity facts shared by the service and handler translators.
//! Keep the PHP hierarchy before inherited members are folded into each
//! class. Only calls in translated bodies count as changes to an object.

use super::{ClassKind, T, World, php};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub(super) struct ObjectFacts {
    /// Immediate parents, including the interfaces of an enum or interface.
    parents: BTreeMap<String, BTreeSet<String>>,
    extended: BTreeSet<String>,
    enums: BTreeSet<String>,
    /// Concrete classes and enums in the app, including those another
    /// generator owns. An interface dispatch must account for all of them.
    implementors: BTreeMap<String, BTreeSet<String>>,
    /// Changed receivers and the types that can hold one, computed once.
    pub(super) changed: BTreeSet<String>,
}

impl ObjectFacts {
    pub(super) fn collect<'a>(classes: impl Iterator<Item = &'a php::Class>) -> Self {
        let mut facts = Self::default();
        let mut concrete = Vec::new();
        for class in classes {
            facts.declare(class);
            if (class.kind == ClassKind::Enum
                || (class.kind == ClassKind::Class
                    && !class.modifiers.iter().any(|m| m == "abstract")))
                && facts.parents.contains_key(&class.fqn)
            {
                concrete.push(&class.fqn);
            }
        }
        for class in concrete {
            for ancestor in facts.ancestors(class) {
                if let Some(set) = facts.implementors.get_mut(&ancestor) {
                    set.insert(class.clone());
                }
            }
        }
        facts
    }

    fn ancestors(&self, class: &str) -> BTreeSet<String> {
        let mut ancestors = BTreeSet::new();
        let mut todo = vec![class];
        while let Some(name) = todo.pop() {
            if let Some(parents) = self.parents.get(name) {
                for parent in parents {
                    if ancestors.insert(parent.clone()) {
                        todo.push(parent);
                    }
                }
            }
        }
        ancestors
    }

    fn declare(&mut self, class: &php::Class) {
        if class.kind == ClassKind::Interface {
            self.implementors.entry(class.fqn.clone()).or_default();
        }
        if class.kind == ClassKind::Enum {
            self.enums.insert(class.fqn.clone());
        }
        for parent in class
            .extends
            .iter()
            .chain(&class.implements)
            .chain(&class.parents)
            .chain(&class.enum_implements)
        {
            self.extended.insert(parent.clone());
            self.parents
                .entry(class.fqn.clone())
                .or_default()
                .insert(parent.clone());
        }
    }
}

impl World {
    /// Includes a parent or interface declared outside the application.
    pub(crate) fn is_extended(&self, target: &str) -> bool {
        self.objects.extended.contains(target)
    }

    /// The known PHP ancestry of a typed object, before flattening.
    pub(crate) fn is_instance_of(&self, class: &str, target: &str) -> bool {
        if class == target {
            return true;
        }
        if !self.is_extended(target) {
            return false;
        }
        self.objects.ancestors(class).contains(target)
    }

    /// None for an interface outside the translated service world.
    pub(crate) fn implementing_classes(&self, interface: &str) -> Option<&BTreeSet<String>> {
        if self.is_interface(interface) {
            self.objects.implementors.get(interface)
        } else {
            None
        }
    }

    /// Whether the class or any object it may contain changes in a translated body.
    pub(crate) fn changes(&self, class: &str) -> bool {
        self.objects.changed.contains(class)
    }

    /// Reuse the typed receiver of each method or nullsafe call collected by
    /// php_ir. Neither untyped source calls nor synthetic dispatch edges count.
    pub(super) fn changed_receivers(&self, runs: &[String], changed: &mut BTreeSet<String>) {
        for key in runs {
            let Some((receiver, method)) = key.rsplit_once("::") else {
                continue;
            };
            let mutates = |class: &str| {
                self.class(class)
                    .and_then(|c| c.method(method))
                    .is_some_and(|m| m.mut_self && !m.is_static)
            };
            if let Some(classes) = self.implementing_classes(receiver) {
                if mutates(receiver) || classes.iter().any(|c| mutates(c)) {
                    changed.insert(receiver.to_owned());
                    changed.extend(classes.iter().cloned());
                }
            } else if mutates(receiver) {
                changed.insert(receiver.to_owned());
            }
        }
    }

    /// Follow changes back to the types that can hold the receiver: owners of
    /// typed properties, base classes and interfaces. A cycle adds each type
    /// once. The first translation supplies a conservative set for a later
    /// pass, since refusing a body can only remove calls.
    pub(super) fn record_changes(&mut self, mut todo: BTreeSet<String>) {
        if todo.is_empty() {
            return;
        }
        let mut owners: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for class in self.classes.values() {
            for prop in &class.props {
                let mut ty = &prop.ty;
                while let T::Opt(inner) = ty {
                    ty = inner;
                }
                if let T::Obj(held) = ty {
                    owners.entry(held).or_default().push(&class.fqn);
                }
            }
        }
        while let Some(class) = todo.pop_first() {
            if self.objects.enums.contains(&class) || self.changes(&class) {
                continue;
            }
            if let Some(parents) = self.objects.parents.get(&class) {
                todo.extend(parents.iter().cloned());
            }
            if let Some(held_by) = owners.get(class.as_str()) {
                todo.extend(held_by.iter().map(|s| (*s).to_owned()));
            }
            self.objects.changed.insert(class);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::Facts;
    use crate::php_ir::{Expr, ExprKind, Member, Ty};
    use crate::services::analyze;

    fn world(source: &str) -> World {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("php-facts.json");
        std::fs::create_dir(root.join("app")).unwrap();
        std::fs::write(
            root.join("app/Example.php"),
            format!("<?php\nnamespace App;\n{source}"),
        )
        .unwrap();
        std::fs::write(
            &path,
            r#"{"schema": "cognate.php-facts/1", "laravel": {"routes": [], "models": []}}"#,
        )
        .unwrap();
        let facts = Facts::load(root, &path, None).unwrap();
        let out = analyze(&facts, &BTreeSet::from([r"App\External".to_owned()]));
        std::rc::Rc::try_unwrap(out.catalog.world.unwrap()).unwrap()
    }

    #[test]
    fn ancestry_includes_inherited_interfaces_enums_and_other_generators() {
        let w = world(
            r"
            interface Root {}
            interface Child extends Root {}
            abstract class Base implements Child {}
            final class Leaf extends Base {}
            enum Badge implements Child { case Ready; }
            final class External extends \Framework\ParentClass implements Root {}
            ",
        );
        assert!(w.is_extended(r"App\Base"));
        assert!(w.is_extended(r"App\Root"));
        assert!(w.is_extended(r"Framework\ParentClass"));
        assert!(!w.is_extended(r"App\Leaf"));
        assert!(w.is_instance_of(r"App\Leaf", r"App\Leaf"));
        assert!(w.is_instance_of(r"App\Leaf", r"App\Base"));
        assert!(w.is_instance_of(r"App\Leaf", r"App\Root"));
        assert!(w.is_instance_of(r"App\Badge", r"App\Root"));
        assert!(!w.is_instance_of(r"App\Base", r"App\Leaf"));
        assert!(w.class(r"App\External").is_none());
        assert_eq!(
            w.implementing_classes(r"App\Root").unwrap(),
            &BTreeSet::from([
                r"App\Badge".to_owned(),
                r"App\External".to_owned(),
                r"App\Leaf".to_owned(),
            ])
        );
        assert!(w.implementing_classes(r"App\Leaf").is_none());
        assert!(w.implementing_classes(r"Vendor\Root").is_none());
    }

    #[test]
    fn only_called_mutators_reach_base_classes_and_nested_property_owners() {
        let w = world(
            r"
            class BaseCounter {
                public int $n = 0;
                public function bump(): int { $this->n++; return $this->n; }
            }
            class Counter extends BaseCounter {}
            class Holder { public function __construct(public ?BaseCounter $value) {} }
            class Envelope { public function __construct(public Holder $holder) {} }
            class Idle {
                public int $n = 0;
                public function unused(): void { $this->n++; }
            }
            class Calls {
                public function hit(Counter $c): int { return $c->bump(); }
            }
            ",
        );
        assert!(w.changes(r"App\Counter"));
        assert!(w.changes(r"App\BaseCounter"));
        assert!(w.changes(r"App\Holder"));
        assert!(w.changes(r"App\Envelope"));
        assert!(w.mutable(r"App\Idle"));
        assert!(!w.changes(r"App\Idle"));
        assert!(!w.changes(r"App\Calls"));
    }

    #[test]
    fn a_nullsafe_interface_call_reaches_concrete_implementors_but_never_enums() {
        let mut w = world(
            r"
            interface Meter { public function bump(): int; }
            class Counter implements Meter {
                public int $n = 0;
                public function bump(): int { $this->n++; return $this->n; }
            }
            class Fixed implements Meter { public function bump(): int { return 1; } }
            enum Badge implements Meter {
                case Ready;
                public function bump(): int { return 2; }
            }
            ",
        );
        assert!(!w.changes(r"App\Meter"));
        let call = Expr {
            kind: ExprKind::NullsafeCall {
                object: Box::new(Expr {
                    kind: ExprKind::Var("meter".to_owned()),
                    ty: Ty::Opt(Box::new(Ty::Obj(w.cref(r"App\Meter")))),
                }),
                method: Member {
                    php: "bump".to_owned(),
                    name: "bump".to_owned(),
                },
                args: Vec::new(),
                ret: Ty::Int,
            },
            ty: Ty::Opt(Box::new(Ty::Int)),
        };
        let mut changed = BTreeSet::new();
        w.changed_receivers(&call.callees(), &mut changed);
        w.record_changes(changed);
        assert!(w.changes(r"App\Meter"));
        assert!(w.changes(r"App\Counter"));
        assert!(w.changes(r"App\Fixed"));
        assert!(!w.changes(r"App\Badge"));
    }
}
