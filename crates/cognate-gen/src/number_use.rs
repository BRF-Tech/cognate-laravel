//! Whether a number that may be too large for a float, in an array a service returns, can change
//! what a handler does: an array of a handler is JSON, which has no INF. The app holds a mark in
//! its place (`templates/laravel-rust/php_infinite.rs`), which is as true, as little null and as
//! much a float as INF is, and has INF's text as a key. A handler that asks nothing else of what
//! the service returns answers as PHP does.

use std::collections::BTreeSet;

use crate::body::app::AppE;
use crate::body::walk::{Visit, each_call_in_stmts};
use crate::body::{E, S};
use crate::php_ir::member_key;

/// Where such an array, or a value of it, is held.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Held {
    /// What the service's member returns.
    Member(String),
    /// A variable of one body.
    Var(String),
    /// `$request->attributes->get('name')`, in any body.
    Attribute(String),
}

impl Held {
    fn is(&self, e: &E) -> bool {
        match (self, e) {
            (
                Held::Member(m),
                E::Service {
                    class,
                    method,
                    returns: "json",
                    ..
                },
            ) => *m == member_key(&class.fqn, &method.php),
            (Held::Var(v), E::Var(name, _)) => v == name,
            (Held::Attribute(a), E::App(x)) => {
                matches!(&**x, AppE::Attribute { name, .. } if name == a)
            }
            _ => false,
        }
    }

    /// Whether `e` is what is held here, or `$held['key'] ?? null`, at any depth.
    fn read_by(&self, e: &E) -> bool {
        match e {
            E::JsonGet {
                value,
                strict: false,
                ..
            } => self.read_by(value),
            _ => self.is(e),
        }
    }
}

/// The members of the services whose numbers no body of `bodies` asks more of.
pub(crate) fn unread(bodies: &[&[S]]) -> BTreeSet<String> {
    let mut members = BTreeSet::new();
    for stmts in bodies {
        each_call_in_stmts(stmts, &mut |v| {
            if let Visit::Expr(E::Service {
                class,
                method,
                returns: "json",
                ..
            }) = v
            {
                members.insert(member_key(&class.fqn, &method.php));
            }
        });
    }
    let kept = |m: &String| {
        let of = Held::Member(m.clone());
        let mut open = BTreeSet::new();
        bodies.iter().all(|b| quiet(bodies, b, &of, &mut open))
    };
    members.into_iter().filter(kept).collect()
}

/// Whether every read of `held` in `stmts` is one that takes the mark for INF.
fn quiet(bodies: &[&[S]], stmts: &[S], held: &Held, open: &mut BTreeSet<Held>) -> bool {
    let (mut reads, mut known) = (0, 0);
    let mut next = Vec::new();
    each_call_in_stmts(stmts, &mut |v| match v {
        Visit::Expr(e) => {
            reads += usize::from(held.is(e));
            let of = match e {
                E::JsonTruthy(x)
                | E::FindJson {
                    key: x, int: None, ..
                } => Some(&**x),
                E::App(a) => match &**a {
                    AppE::Php {
                        op: "json_is_null" | "strict_text",
                        args,
                    } => args.first(),
                    _ => None,
                },
                _ => None,
            };
            known += usize::from(of.is_some_and(|x| held.read_by(x)));
        }
        Visit::Stmt(S::Let { name, value, .. } | S::Assign { name, value })
            if held.read_by(value) =>
        {
            known += 1;
            next.push(Held::Var(name.clone()));
        }
        Visit::Stmt(S::SetAttribute(name, value, _)) if held.read_by(value) => {
            known += 1;
            next.push(Held::Attribute(name.clone()));
        }
        _ => {}
    });
    reads == known
        && next.into_iter().all(|h| match h {
            Held::Attribute(_) => {
                !open.insert(h.clone())
                    || bodies
                        .iter()
                        .all(|b| quiet(bodies, b, &h, &mut open.clone()))
            }
            // A variable is one of this body: it is looked at again in another one.
            _ => {
                let mut here = open.clone();
                !here.insert(h.clone()) || quiet(bodies, stmts, &h, &mut here)
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::Ty;
    use crate::php_ir::{ClassKind, ClassRef, Member};

    fn claims() -> E {
        E::Var("claims".to_owned(), Ty::Json)
    }

    fn key(name: &str) -> E {
        E::JsonGet {
            value: Box::new(claims()),
            key: name.to_owned(),
            strict: false,
        }
    }

    fn php(op: &'static str, e: E) -> E {
        E::App(Box::new(AppE::Php { op, args: vec![e] }))
    }

    fn let_(name: &str, value: E) -> S {
        S::Let {
            name: name.to_owned(),
            value,
            mutable: false,
        }
    }

    /// Whether the claims a body reads so may hold INF.
    fn may(rest: Vec<S>, others: &[&[S]]) -> bool {
        let class = ClassRef {
            fqn: "App\\Tokens".to_owned(),
            kind: ClassKind::Class,
            module: "tokens".to_owned(),
            name: "Tokens".to_owned(),
            mutable: false,
        };
        let method = Member {
            php: "claims".to_owned(),
            name: "claims".to_owned(),
        };
        let read = E::Service {
            class,
            ctor: "new",
            method,
            args: Vec::new(),
            returns: "json",
        };
        let mut body = vec![let_("claims", read)];
        body.extend(rest);
        let mut bodies: Vec<&[S]> = vec![&body];
        bodies.extend(others);
        unread(&bodies).contains(&member_key("App\\Tokens", "claims"))
    }

    #[test]
    fn a_number_only_its_type_is_asked_of_may_be_inf() {
        let truthy = || S::Expr(E::JsonTruthy(Box::new(claims())));
        let text = || S::Expr(php("strict_text", E::Var("who".to_owned(), Ty::Json)));
        assert!(may(vec![truthy()], &[]));
        assert!(may(vec![let_("who", key("who")), text()], &[]));
        assert!(!may(vec![S::Return(claims())], &[]));
        let loose = S::Expr(php("json_text", key("who")));
        assert!(!may(vec![truthy(), loose], &[]));
        let who = vec![let_("who", key("who")), text()];
        let shown = S::Return(E::Var("who".to_owned(), Ty::Json));
        assert!(!may([who, vec![shown]].concat(), &[]));
    }

    #[test]
    fn an_attribute_is_read_by_every_body() {
        let set = || vec![S::SetAttribute("claims".to_owned(), claims(), Ty::Json)];
        let get = || {
            E::App(Box::new(AppE::Attribute {
                name: "claims".to_owned(),
                ty: Ty::Json,
            }))
        };
        let asked = [S::Expr(php("json_is_null", get()))];
        let shown = [S::Return(get())];
        assert!(may(set(), &[&asked]));
        assert!(!may(set(), &[&asked, &shown]));
    }
}
