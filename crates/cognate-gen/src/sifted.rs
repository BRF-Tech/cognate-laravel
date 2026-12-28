//! The stops of a route's code that the look at its request settles first (docs/generate.md,
//! "Routes left to PHP").
//!
//! Some operations stop only for a value written in a form PHP or the database reads in its own
//! way: an id like `0x1F`, text that is no case of an enum, a password over 72 bytes. When that
//! value is the request's own, the look runs the same check before the route's code: PHP gets the
//! request with such a value, and the code never meets it. Any other operation still counts as one
//! that may stop ([`crate::late::anywhere`]).

use std::collections::{BTreeMap, BTreeSet};

use crate::body::app::AppE;
use crate::body::walk::Visit;
use crate::body::{E, HParam, S, Ty};
use crate::ir::Driver;

/// Where the look finds the value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// A field of the validated input.
    Valid(String),
    /// `$request->input('key')`, null when it isn't there.
    Input(String),
    /// `$request->query('key')`, null when it isn't there.
    Query(String),
    /// A parameter of the route's path, null when the request leaves it out.
    Route(String),
}

/// What the code does with it. Each has the values that never stop it; PHP gets the others.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Check {
    /// Text of one of the enum's cases, or null.
    Case(String),
    /// The ids of a many-to-many write: each a whole number or its plain text.
    Ids,
    /// Text of at most 72 bytes, or a whole number, for bcrypt.
    Password,
    /// Text for a column with the `hashed` cast, or null.
    Hashed,
    /// Text for an integer column that spells a whole number the plain way, or null.
    Whole,
    /// A value compared with an integer column of so many bits, by this comparison.
    Key(i64, String),
}

/// A check of the look.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Probe {
    pub of: Source,
    pub check: Check,
    /// The code does it only once the input is valid.
    pub valid: bool,
}

/// Whether comparing a value with an integer column of `bits` bits may stop. `text`: it is text,
/// so no list.
pub(crate) fn key_stops(driver: Driver, text: bool, bits: i64) -> bool {
    // SQLite reads any text itself, but for its one-byte integer.
    driver != Driver::Sqlite || !text || bits == 8
}

/// The comparison of a value with an integer column, where `v` is one: the value, the column's
/// width and the comparison. MySQL reads a bound route parameter itself (`mysql_text`).
pub(crate) fn key(v: Visit<'_>) -> Option<(&E, i64, &str)> {
    match v {
        Visit::Expr(E::Bind {
            key,
            column: None,
            bits: Some(bits),
            mysql_text: false,
            ..
        })
        | Visit::Expr(E::FindJson {
            key,
            int: Some(bits),
            ..
        }) => Some((key, *bits, "eq")),
        Visit::Op {
            op: "int_key",
            args: [value, E::Int(bits), E::Str(op)],
        } => Some((value, *bits, op)),
        Visit::Op {
            op: "text_int_key" | "where_opt_int_text",
            args: [value],
        } => Some((value, 8, "eq")),
        _ => None,
    }
}

/// Whether `e` is text, or null.
pub(crate) fn is_text(e: &E) -> bool {
    match e {
        E::Str(_) | E::Format(_) | E::Input(_) => true,
        E::Var(_, ty) => match ty {
            Ty::Str => true,
            Ty::Opt(ty) => **ty == Ty::Str,
            _ => false,
        },
        E::App(a) => matches!(&**a, AppE::QueryParam(_) | AppE::RouteParam(_)),
        _ => false,
    }
}

/// What the body of one route's handler takes from its request.
pub(crate) struct Sift<'a> {
    driver: Driver,
    /// The variables of the route's parameters, with the parameters' names.
    route: BTreeMap<&'a str, String>,
    /// The variables bound once, in the body's own statements.
    lets: BTreeMap<&'a str, &'a E>,
}

/// The names of the parameters in a route's ID, in the order PHP binds them.
fn parameters(id: &str) -> Vec<String> {
    id.split('{')
        .skip(1)
        .filter_map(|p| p.split_once('}'))
        .map(|(p, _)| {
            let name = p.split(':').next().unwrap_or(p);
            name.trim_end_matches('?').to_owned()
        })
        .collect()
}

impl<'a> Sift<'a> {
    /// For the route `id`, whose handler has these parameters and statements.
    pub fn new(driver: Driver, id: &str, params: &'a [HParam], stmts: &'a [S]) -> Self {
        // A name bound again, wherever in a statement, isn't followed.
        let shown = format!("{stmts:?}");
        let bound = |name: &str| {
            shown.matches(&format!("name: {name:?}")).count()
                + shown.matches(&format!("var: {name:?}")).count()
        };
        let mut route = BTreeMap::new();
        for p in params {
            let HParam::Params(list) = p else {
                continue;
            };
            let names = parameters(id);
            if names.len() != list.len() {
                continue;
            }
            for ((var, ty, _), name) in list.iter().zip(names) {
                let text = *ty == Ty::Str || *ty == Ty::Opt(Box::new(Ty::Str));
                if let Some(var) = var.as_deref().filter(|v| text && bound(v) == 0) {
                    route.insert(var, name);
                }
            }
        }
        let lets = stmts
            .iter()
            .filter_map(|s| match s {
                S::Let {
                    name,
                    value,
                    mutable: false,
                } if bound(name) == 1 => Some((name.as_str(), value)),
                _ => None,
            })
            .collect();
        Self {
            driver,
            route,
            lets,
        }
    }

    /// Where the value of `e` comes from, when it is the request's as it is. A key it doesn't have
    /// may give an empty list.
    fn from(&self, e: &E) -> Option<Source> {
        match e {
            E::InputField(_, key, ..) => Some(Source::Valid(key.clone())),
            E::Input(key) => Some(Source::Input(key.clone())),
            E::ToJson(x) => self.from(x),
            E::Var(name, _) => match self.route.get(name.as_str()) {
                Some(parameter) => Some(Source::Route(parameter.clone())),
                None => self.from(self.lets.get(name.as_str())?),
            },
            E::App(a) => match &**a {
                AppE::InputValue(key) => Some(Source::Input(key.clone())),
                AppE::QueryParam(key) => Some(Source::Query(key.clone())),
                AppE::RouteParam(name) => Some(Source::Route(name.clone())),
                AppE::Php { op, args } => match (*op, args.as_slice()) {
                    ("sent_value" | "sent_or_list", [x]) => self.from(x),
                    ("json_or", [x, E::JsonArray(none)]) if none.is_empty() => self.from(x),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        }
    }

    /// The check of the look that has the code not stop at `v`, if there is one.
    pub fn probe(&self, v: Visit<'_>) -> Option<(Source, Check)> {
        if let Some((value, bits, op)) = key(v) {
            return Some((self.from(value)?, Check::Key(bits, op.to_owned())));
        }
        let Visit::Op { op, args } = v else {
            return None;
        };
        let check = match (op, args) {
            ("enum_from_text" | "opt_enum_from_text", [_, E::Str(name)]) => {
                Check::Case(name.clone())
            }
            ("hash_make" | "hash_check", _) => Check::Password,
            ("hashed_fits" | "opt_hashed_fits", _) => Check::Hashed,
            ("int_from_text" | "opt_int_from_text", _) => Check::Whole,
            (
                "pivot_attach" | "pivot_detach" | "pivot_sync" | "pivot_keep" | "pivot_toggle",
                [.., ids],
            ) => return Some((self.from(ids)?, Check::Ids)),
            _ => return None,
        };
        Some((self.from(args.first()?)?, check))
    }

    /// Every check of the look for `stmts`, and why the code would stop without them. `valid`: the
    /// first statement that runs only once the input is valid.
    pub fn probes(
        &self,
        stmts: &[S],
        valid: Option<usize>,
    ) -> (BTreeSet<Probe>, BTreeSet<String>) {
        let (mut probes, mut whys) = (BTreeSet::new(), BTreeSet::new());
        for (i, s) in stmts.iter().enumerate() {
            crate::body::walk::each_call_in_stmts(std::slice::from_ref(s), &mut |v| {
                let why = match (key(v), v) {
                    (Some((value, bits, _)), _) => {
                        key_stops(self.driver, is_text(value), bits).then_some(KEY)
                    }
                    (None, Visit::Op { op, .. }) => crate::late::why(op),
                    _ => None,
                };
                let Some(why) = why else {
                    return;
                };
                if let Some((of, check)) = self.probe(v) {
                    probes.insert(Probe {
                        of,
                        check,
                        valid: valid.is_some_and(|at| i >= at),
                    });
                    whys.insert(why.to_owned());
                }
            });
        }
        (probes, whys)
    }
}

/// Why a comparison with an integer column may stop.
pub(crate) const KEY: &str = "a key of another type than the code reads";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::Absent;

    fn op(op: &'static str, args: Vec<E>) -> E {
        E::App(Box::new(AppE::Php { op, args }))
    }

    fn var(name: &str) -> E {
        E::Var(name.to_owned(), Ty::Str)
    }

    fn bind(key: &str, bits: Option<i64>, mysql_text: bool) -> S {
        S::Let {
            name: "note".into(),
            value: E::Bind {
                model: "Note".into(),
                class: "App\\Models\\Note".into(),
                key: Box::new(var(key)),
                column: None,
                bits,
                mysql_text,
                soft: false,
            },
            mutable: false,
        }
    }

    fn found(driver: Driver, stmts: &[S]) -> Vec<Probe> {
        let params = [HParam::Params(vec![
            (None, Ty::Str, Absent::Required),
            (Some("note_key".into()), Ty::Str, Absent::Required),
        ])];
        let sift = Sift::new(driver, "PUT books/{book}/notes/{note:id}", &params, stmts);
        sift.probes(stmts, Some(1)).0.into_iter().collect()
    }

    #[test]
    fn a_bound_model_asks_for_its_route_parameter() {
        let stmts = [bind("note_key", Some(64), false)];
        let probe = Probe {
            of: Source::Route("note".into()),
            check: Check::Key(64, "eq".into()),
            valid: false,
        };
        assert_eq!(found(Driver::Postgres, &stmts), [probe]);
        // SQLite and MySQL read the text themselves.
        assert_eq!(found(Driver::Sqlite, &stmts), []);
        let stmts = [bind("note_key", Some(64), true)];
        assert_eq!(found(Driver::MySql, &stmts), []);
    }

    #[test]
    fn only_the_requests_own_value_is_checked_first() {
        let sent = E::App(Box::new(AppE::InputValue("tags".into())));
        let ids = op("sent_or_list", vec![sent]);
        let stmts = [
            S::Let {
                name: "ids".into(),
                value: ids,
                mutable: false,
            },
            S::Expr(op("pivot_sync", vec![var("note"), var("ids")])),
            S::Expr(op("pivot_sync", vec![var("note"), var("other")])),
        ];
        let probe = Probe {
            of: Source::Input("tags".into()),
            check: Check::Ids,
            valid: true,
        };
        assert_eq!(found(Driver::Sqlite, &stmts), [probe]);
        // Bound again, it may be another value.
        let mut twice = stmts.to_vec();
        twice.insert(1, twice[0].clone());
        assert_eq!(found(Driver::Sqlite, &twice), []);
    }
}
