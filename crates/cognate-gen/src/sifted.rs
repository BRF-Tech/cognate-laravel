//! The stops of a route's code that the look at its request settles first (docs/generate.md,
//! "Routes left to PHP").
//!
//! Some operations stop only for a value written in a form PHP or the database reads in its own
//! way: an id like `0x1F`, text that is no case of an enum, a password over 72 bytes. When that
//! value is the request's own, the look runs the same check before the route's code: PHP gets the
//! request with such a value, and the code never meets it. Any other operation still counts as one
//! that may stop ([`crate::late::anywhere`]).

use std::collections::{BTreeMap, BTreeSet};

use crate::body::app::{AppE, AppS};
use crate::body::coll::CollOp;
use crate::body::login::LoginE;
use crate::body::walk::Visit;
use crate::body::{E, HParam, S, Ty};
use crate::ir::Driver;
use crate::late::Proof;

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
    /// A value compared with a text key: no list.
    Single,
    /// The email or the password of a login: text, or a whole number.
    Login,
    /// A value read as an integer: any but a number no integer holds, where PHP versions differ.
    Integer,
    /// Text whose blanks go: without a form feed at its edge, where PHP versions differ.
    Edges,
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

/// `Model::find($value)` by a text key: the value, unless it is text.
pub(crate) fn text_key(v: Visit<'_>) -> Option<&E> {
    match v {
        Visit::Expr(E::FindJson { key, int: None, .. }) if !is_text(key) => Some(key),
        _ => None,
    }
}

/// What `Auth::attempt()` looks up and compares, apart from what is text whatever is sent.
pub(crate) fn login(v: Visit<'_>) -> Option<Vec<&E>> {
    let Visit::Expr(E::App(a)) = v else {
        return None;
    };
    let AppE::Login(LoginE::Attempt {
        login, password, ..
    }) = &**a
    else {
        return None;
    };
    let values = [&**login, &**password].into_iter();
    Some(
        values
            .filter(|e| !matches!(e, E::ToJson(_) | E::Str(_) | E::Format(_)))
            .collect(),
    )
}

/// The text `trim()`, `ltrim()` or `rtrim()` reads.
pub(crate) fn trimmed(v: Visit<'_>) -> Option<&E> {
    match v {
        Visit::Expr(E::Func(name, args)) if matches!(name.as_str(), "trim" | "ltrim" | "rtrim") => {
            match args.as_slice() {
                [text] => Some(text),
                _ => None,
            }
        }
        _ => None,
    }
}

/// What else may answer 501, on either target. Only an app that leaves its routes to PHP counts
/// these: the report of one that answers 501 itself doesn't name them.
pub(crate) fn also(v: Visit<'_>) -> Option<(&'static str, Proof)> {
    if text_key(v).is_some() {
        return Some((KEY, Proof::None));
    }
    if trimmed(v).is_some() {
        return Some((
            "`trim()` of a text with a form feed at its edge, which PHP versions keep or not",
            Proof::OneVersion,
        ));
    }
    if login(v).is_some_and(|values| !values.is_empty()) {
        return Some((
            "a login with an email or a password that isn't text",
            Proof::None,
        ));
    }
    match v {
        Visit::Op {
            op: "input_integer",
            ..
        } => Some((
            "a number no integer holds, which PHP versions cast differently",
            Proof::OneVersion,
        )),
        Visit::Expr(E::App(a)) => match &**a {
            AppE::Clock {
                op: "add_days" | "sub_days" | "add_months" | "sub_months",
                args,
            } => {
                let near = args
                    .get(1)
                    .is_some_and(|n| crate::int_range::within(n, FAR));
                (!near).then_some((
                    "a date moved so far that it may leave the years 1..9999",
                    Proof::None,
                ))
            }
            AppE::ModelColl(c) if matches!(**c, CollOp::JsonUnique(_)) => Some((
                "`unique()` of values other than numbers and text",
                Proof::None,
            )),
            _ => None,
        },
        Visit::Stmt(S::App(a)) => match &**a {
            AppS::Try(t) if t.catches.iter().any(|c| c.foreign_fails_closed) => Some((
                "a `catch` of an error the generated code may not raise as PHP's",
                Proof::None,
            )),
            _ => None,
        },
        _ => None,
    }
}

/// How many days or months a date moves without a word about it.
const FAR: i128 = 12_000;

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

    /// The checks of the look that have the code not stop at `v`, if there are any.
    pub fn probe(&self, v: Visit<'_>) -> Option<Vec<(Source, Check)>> {
        if let Some(values) = login(v) {
            let check = |e| Some((self.from(e)?, Check::Login));
            return values.into_iter().map(check).collect();
        }
        self.one(v).map(|check| vec![check])
    }

    fn one(&self, v: Visit<'_>) -> Option<(Source, Check)> {
        if let Some((value, bits, op)) = key(v) {
            return Some((self.from(value)?, Check::Key(bits, op.to_owned())));
        }
        if let Some(value) = text_key(v) {
            return Some((self.from(value)?, Check::Single));
        }
        if let Some(text) = trimmed(v) {
            return Some((self.from(text)?, Check::Edges));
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
            ("input_integer", _) => Check::Integer,
            (
                "pivot_attach" | "pivot_detach" | "pivot_sync" | "pivot_keep" | "pivot_toggle",
                [.., ids],
            ) => return Some((self.from(ids)?, Check::Ids)),
            _ => return None,
        };
        Some((self.from(args.first()?)?, check))
    }

    /// Every check of the look for `stmts`, and why the code would stop without them. `valid`: the
    /// first statement that runs only once the input is valid. `one_version`: the app runs on one
    /// PHP version, whose answer the code gives.
    pub fn probes(
        &self,
        stmts: &[S],
        valid: Option<usize>,
        one_version: bool,
    ) -> (BTreeSet<Probe>, BTreeSet<String>) {
        let also = |v: Visit<'_>| match also(v) {
            Some((_, Proof::OneVersion)) if one_version => None,
            why => why.map(|(why, _)| why),
        };
        let (mut probes, mut whys) = (BTreeSet::new(), BTreeSet::new());
        for (i, s) in stmts.iter().enumerate() {
            crate::body::walk::each_call_in_stmts(std::slice::from_ref(s), &mut |v| {
                let why = match (key(v), v) {
                    (Some((value, bits, _)), _) => {
                        key_stops(self.driver, is_text(value), bits).then_some(KEY)
                    }
                    (None, Visit::Op { op, .. }) => crate::late::why(op).or_else(|| also(v)),
                    _ => also(v),
                };
                let Some(why) = why else {
                    return;
                };
                if let Some(checks) = self.probe(v) {
                    let valid = valid.is_some_and(|at| i >= at);
                    probes.extend(
                        checks
                            .into_iter()
                            .map(|(of, check)| Probe { of, check, valid }),
                    );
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
        sift.probes(stmts, Some(1), false).0.into_iter().collect()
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

    fn sent(key: &str) -> E {
        E::App(Box::new(AppE::InputValue(key.into())))
    }

    fn attempt(login: E, password: E) -> E {
        E::App(Box::new(AppE::Login(LoginE::Attempt {
            model: "User".into(),
            login: Box::new(login),
            password: Box::new(password),
            remember: Box::new(E::Bool(false)),
        })))
    }

    fn checks(e: E) -> Vec<(Source, Check)> {
        let found = found(Driver::Postgres, &[S::Expr(e)]);
        found.into_iter().map(|p| (p.of, p.check)).collect()
    }

    #[test]
    fn a_login_asks_for_both_its_values() {
        let of = |key: &str| (Source::Input(key.into()), Check::Login);
        let both = attempt(sent("email"), sent("word"));
        assert_eq!(checks(both.clone()), [of("email"), of("word")]);
        // Text whatever is sent.
        let typed = E::ToJson(Box::new(E::Input("email".into())));
        assert_eq!(checks(attempt(typed, sent("word"))), [of("word")]);
        // One the request doesn't have as it is: the look can't settle the login.
        let half = attempt(sent("email"), var("made"));
        assert_eq!(checks(half.clone()), []);
        let stops = |e: E, settled: bool| {
            let stmts = [S::Expr(e)];
            let sift = Sift::new(Driver::Postgres, "POST login", &[], &stmts);
            let steps = crate::body::steps_but(&stmts, &|v| settled && sift.probe(v).is_some());
            let stop = |s: &&crate::late::Step| matches!(s, crate::late::Step::Stop { .. });
            steps.iter().filter(stop).count()
        };
        assert_eq!(stops(both.clone(), true), 0);
        assert_eq!(stops(both, false), 1);
        assert_eq!(stops(half, true), 1);
    }

    #[test]
    fn what_php_versions_read_differently_is_asked_for() {
        let size = op("input_integer", vec![sent("size"), E::Int(15)]);
        let stmts = [S::Expr(size)];
        let sift = Sift::new(Driver::Sqlite, "GET books", &[], &stmts);
        let asked = |one| sift.probes(&stmts, None, one).0.len();
        assert_eq!((asked(false), asked(true)), (1, 0));
        let trim = |text| E::Func("trim".into(), vec![text]);
        let query = E::App(Box::new(AppE::QueryParam("q".into())));
        assert_eq!(
            checks(trim(query)),
            [(Source::Query("q".into()), Check::Edges)]
        );
        assert_eq!(checks(trim(E::Format(Vec::new()))), []);
    }

    #[test]
    fn a_text_key_may_not_be_a_list() {
        let find = |key| E::FindJson {
            model: "User".into(),
            key: Box::new(key),
            int: None,
        };
        let one = (Source::Input("id".into()), Check::Single);
        assert_eq!(checks(find(sent("id"))), [one]);
        assert!(also(Visit::Expr(&find(E::Str("a".into())))).is_none());
        let claim = E::Var("claim".into(), Ty::Json);
        assert!(also(Visit::Expr(&find(claim))).is_some());
    }

    #[test]
    fn a_date_moved_a_little_never_stops() {
        let moved = |by| {
            let args = vec![E::Var("at".into(), Ty::Time), by];
            let op = "sub_days";
            also(Visit::Expr(&E::App(Box::new(AppE::Clock { op, args })))).is_some()
        };
        assert!(!moved(E::Int(30)));
        assert!(moved(E::Int(4_000_000)));
        assert!(moved(E::Var("days".into(), Ty::Int)));
    }
}
