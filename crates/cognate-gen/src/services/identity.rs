//! PHP retains an object's handle when it enters an array or an untyped
//! slot. Comparing the translated public fields loses that information.
//! Keep this check on the typed tree so both targets make the same decision.

use super::{K, RtFn, pi};
use std::cell::Cell;

#[derive(Debug, Default)]
pub(crate) struct Comparisons {
    direct: Cell<bool>,
    stored: Cell<bool>,
    untyped: Cell<bool>,
}

fn original(mut e: &pi::Expr) -> &pi::Ty {
    // The runtime calls box even scalar literals. Recover the source type.
    while let K::ToValue { x, .. } | K::Owned(x) | K::Cloned(x) = &e.kind {
        e = x;
    }
    let mut ty = &e.ty;
    while let pi::Ty::Opt(inner) = ty {
        ty = inner;
    }
    ty
}

fn object(ty: &pi::Ty) -> bool {
    matches!(ty, pi::Ty::Obj(c) if c.kind != pi::ClassKind::Enum)
}

impl Comparisons {
    pub(crate) fn store_object(&self) {
        self.stored.set(true);
    }

    pub(crate) fn compare_objects(&self) {
        self.direct.set(true);
    }

    pub(crate) fn compare_values(&self) {
        self.untyped.set(true);
    }

    /// The two facts must belong to this body. Callees can return unrelated
    /// scalars and a call edge alone says nothing about the value compared.
    pub(crate) fn take_gap(&self) -> Option<&'static str> {
        if self.direct.replace(false) {
            Some("comparison involving an object")
        } else if self.stored.get() && self.untyped.replace(false) {
            Some("comparison of untyped values where an object is stored")
        } else {
            None
        }
    }

    fn pair(&self, a: &pi::Expr, b: &pi::Expr) {
        let (a, b) = (original(a), original(b));
        if matches!(a, pi::Ty::Null) || matches!(b, pi::Ty::Null) {
            return;
        }
        if object(a) || object(b) {
            self.compare_objects();
        } else if matches!((a, b), (pi::Ty::Value, pi::Ty::Value)) {
            self.compare_values();
        }
    }

    pub(crate) fn expr(&self, e: &mut pi::Expr) {
        match &e.kind {
            K::ToValue {
                x,
                read_only: false,
            } if object(original(x)) => self.store_object(),
            K::Rt {
                f:
                    RtFn::Identical
                    | RtFn::LooseEq
                    | RtFn::Compare
                    | RtFn::Lt
                    | RtFn::Le
                    | RtFn::Gt
                    | RtFn::Ge
                    | RtFn::InArray,
                args,
            } => {
                if let [Some(a), Some(b), ..] = args.as_slice() {
                    self.pair(a, b);
                }
            }
            K::Match(m) => {
                for (conditions, _) in &m.arms {
                    for condition in conditions {
                        self.pair(&m.subject, condition);
                    }
                }
            }
            _ => {}
        }
        e.for_each_child_mut(&mut |s| self.stmt(s), &mut |x| self.expr(x));
    }

    pub(crate) fn stmt(&self, s: &mut pi::Stmt) {
        s.for_each_child_mut(&mut |s| self.stmt(s), &mut |x| self.expr(x));
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Facts, Island, T, analyze, island_stmts, php};
    use std::path::Path;

    #[test]
    fn comparison_gaps_use_the_operands_before_boxing() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/services-app");
        let facts = Facts::load(&dir.join("app"), &dir.join("php-facts.json"), None).unwrap();
        let world = analyze(&facts, &Default::default()).catalog.world.unwrap();
        let class = T::Obj(r"App\Services\Odds\Ladder".to_owned());
        let island = Island {
            vars: vec![
                ("obj".to_owned(), class.clone()),
                ("opt".to_owned(), T::Opt(Box::new(class))),
                ("x".to_owned(), T::Value),
                ("y".to_owned(), T::Value),
            ],
            overrides: Vec::new(),
            file: "Comparison.php",
            line: 1,
            strict: true,
            params: true,
        };
        let translate = |src: &str| {
            let file = php::parse(format!("<?php {src}").as_bytes());
            assert_eq!(file.parse_errors, 0);
            island_stmts(&world, &island, &file.statements)
        };
        for src in [
            "$obj === $obj;",
            "$obj != $obj;",
            "$opt <=> $obj;",
            "in_array($opt, [$obj], false);",
            "match ($x) { $obj => 1, default => 0 };",
            "$list = [$obj]; $list[0] !== $list[0];",
            "$list = [$obj]; in_array($list[0], $list, true);",
        ] {
            let gaps = translate(src).unwrap_err();
            assert!(
                gaps.iter().any(|g| g.construct.starts_with("comparison ")),
                "{src}: {gaps:?}"
            );
        }
        for src in [
            "$opt === null;",
            "null !== $obj;",
            "$x === $y;",
            "$a = [$obj]; $x === 1;",
            "$a = [$obj]; in_array('a', $x, true);",
            "array_keys([1, 2]);",
        ] {
            translate(src).unwrap_or_else(|gaps| panic!("{src}: {gaps:?}"));
        }
        // PHP returns [0]. Dropping the filter would quietly produce [0, 1].
        for src in ["array_keys([1, 2], 1);", "array_keys([1, 2], 1, true);"] {
            let gaps = translate(src).unwrap_err();
            assert!(
                gaps.iter()
                    .any(|g| g.construct == "array_keys() with a filter")
            );
        }
    }
}
