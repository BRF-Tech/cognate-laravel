//! The stops that neither an operation (`late::why`) nor the services' analysis names: what a read
//! row may hold, what the answer's JSON may not, a page's links, PHP's cache, a disk. Only an app
//! that leaves its routes to PHP counts them.

use std::collections::{BTreeMap, BTreeSet};

use crate::body::app::{AppE, AppS, QEnd};
use crate::body::console::ConsoleE;
use crate::body::try_::ExcE;
use crate::body::walk::{Visit, each_call_in_stmts};
use crate::body::{E, QueryEnd, S, Ty};
use crate::ir::{App, Driver, Field, FieldType, Model};
use crate::late::{self, Step};
use crate::reach::Reach;

/// What a query reads of its model's rows.
enum Columns {
    All,
    None,
    These(BTreeSet<String>),
}

/// The look at a body's places, in the walk's order.
pub(crate) struct Open<'a> {
    app: &'a App,
    /// What the read that comes next takes.
    next: Option<Columns>,
    /// The code of the whole route: a stored date or JSON none of it looks at stops nothing.
    reach: Option<&'a Reach<'a>>,
    /// A read had such a value.
    pub untaken: bool,
    /// The columns of JSON a read had that the code looks at, as `table.column`.
    pub json: BTreeSet<String>,
}

impl<'a> Open<'a> {
    pub fn new(app: &'a App) -> Self {
        Self {
            app,
            next: None,
            reach: None,
            untaken: false,
            json: BTreeSet::new(),
        }
    }

    /// The same for code of a route that leaves its stops to PHP.
    pub fn of_route(app: &'a App, reach: Option<&'a Reach<'a>>) -> Self {
        Self {
            reach,
            ..Self::new(app)
        }
    }

    /// Why the place `v` may stop.
    pub fn why(&mut self, v: Visit<'_>) -> Vec<String> {
        match v {
            Visit::Expr(E::Query { terminal, .. }) => {
                self.next = Some(match terminal {
                    QueryEnd::Count | QueryEnd::Exists => Columns::None,
                    QueryEnd::GetFields(f) => {
                        Columns::These(f.iter().map(|(f, _)| f.clone()).collect())
                    }
                    _ => Columns::All,
                });
            }
            Visit::Query(q) => {
                self.next = Some(match &q.end {
                    QEnd::Count
                    | QEnd::Exists
                    | QEnd::Delete
                    | QEnd::Update(_)
                    | QEnd::MySqlUpsert(_) => Columns::None,
                    QEnd::Pluck(f) | QEnd::PluckCast(f, _) | QEnd::PluckList(f) => {
                        Columns::These(BTreeSet::from([f.clone()]))
                    }
                    QEnd::GetFields(f, _) => {
                        Columns::These(f.iter().map(|(f, _, _)| f.clone()).collect())
                    }
                    _ => Columns::All,
                });
            }
            Visit::Reads(model) | Visit::Rows(model) => {
                let columns = self.next.take().unwrap_or(Columns::All);
                return self.read(model, "", &columns);
            }
            Visit::Loads { model, path } | Visit::RowsOf { model, path } => {
                return self.read(model, path, &Columns::All);
            }
            // `refresh()` loads the relations again that were loaded. The row is `Visit::Rows`.
            Visit::Stmt(S::App(a)) if matches!(&**a, AppS::Refresh { .. }) => {
                let AppS::Refresh { model, .. } = &**a else {
                    return Vec::new();
                };
                let mut whys = BTreeSet::new();
                for r in self.model(model).iter().flat_map(|m| &m.relations) {
                    if self.reach.is_none_or(|reach| reach.loads(r)) {
                        whys.extend(self.read(model, &r.field, &Columns::All));
                    }
                }
                return whys.into_iter().collect();
            }
            // A float bound to a statement: SQLite holds no NaN or infinity as a number, and PHP
            // versions make text of NaN or refuse to.
            Visit::OwnConnection(m) | Visit::Moved(m)
                if self.app.driver == Driver::Sqlite || self.app.php_versions.minors.len() != 1 =>
            {
                let float = |f: &Field| matches!(f.ty, FieldType::F32 | FieldType::F64);
                if self.model(m).is_some_and(|m| m.fields.iter().any(float)) {
                    return vec!["a stored NaN or infinity".to_owned()];
                }
            }
            Visit::Expr(e) => return self.expr(e).into_iter().collect(),
            Visit::Stmt(S::EndTenant(_)) => {
                return vec!["the end of a tenant inside it".to_owned()];
            }
            Visit::Stmt(S::App(a)) => {
                if let AppS::Try(t) = &**a
                    && t.catches.iter().any(|c| c.foreign_fails_closed)
                {
                    return vec![CATCH.to_owned()];
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn model(&self, name: &str) -> Option<&'a Model> {
        self.app.models.iter().find(|m| m.name == name)
    }

    fn read(&mut self, model: &str, path: &str, columns: &Columns) -> Vec<String> {
        let Some(mut at) = self.model(model) else {
            return Vec::new();
        };
        let mut models = vec![at];
        for step in path.split('.').filter(|s| !s.is_empty()) {
            let target = at.relations.iter().find(|r| r.field == step);
            let Some(next) = target.and_then(|r| self.model(&r.target)) else {
                break;
            };
            models.push(next);
            at = next;
        }
        let mut out = BTreeSet::new();
        for m in models.iter().skip(usize::from(models.len() > 1)) {
            for f in &m.fields {
                let read = match columns {
                    Columns::All => true,
                    Columns::None => false,
                    Columns::These(names) => names.contains(&f.name),
                };
                let Some(what) = column(self.app.driver, &f.ty).filter(|_| read) else {
                    continue;
                };
                // PHP casts a column when the code asks for it.
                let late = matches!(what, FAR | JSON);
                if late && self.reach.is_some_and(|reach| !reach.takes(m, &f.name)) {
                    self.untaken |= what == FAR;
                } else {
                    if what == JSON {
                        let column = f.column.as_ref().unwrap_or(&f.name);
                        self.json.insert(format!("{}.{column}", m.table));
                    }
                    out.insert(what.to_owned());
                }
            }
        }
        out.into_iter().collect()
    }

    fn expr(&self, e: &E) -> Option<String> {
        Some(
            match e {
                E::ToJson(x) if self.float(x) => "the JSON of NaN or infinity",
                E::App(a) => match &**a {
                    AppE::PageState { .. } => "a page past the integers or its links",
                    AppE::Upload(_) => "a file its disk refuses",
                    AppE::Exc(x) if matches!(**x, ExcE::Message(_)) => "a caught error's message",
                    _ => return None,
                },
                E::Console(c)
                    if matches!(
                        **c,
                        ConsoleE::CacheRemember { .. } | ConsoleE::CacheForget(_)
                    ) =>
                {
                    "PHP's cache"
                }
                _ => return None,
            }
            .to_owned(),
        )
    }

    /// Whether the JSON of `e` may hold a number that isn't finite.
    fn float(&self, e: &E) -> bool {
        match e {
            E::Float(x) => !x.is_finite(),
            E::Var(_, ty) | E::Field(_, _, ty) | E::Binary(_, _, _, ty) => self.holds(ty),
            _ => false,
        }
    }

    fn holds(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Float => true,
            Ty::Opt(ty) => self.holds(ty),
            Ty::Model(m)
            | Ty::OptModel(m)
            | Ty::Models(m)
            | Ty::KeyedModels(m)
            | Ty::Groups(m)
            | Ty::Page(m) => {
                self.app.driver != Driver::MySql
                    && self.model(m).is_some_and(|m| {
                        m.fields
                            .iter()
                            .any(|f| !f.hidden && matches!(f.ty, FieldType::F32 | FieldType::F64))
                    })
            }
            _ => false,
        }
    }
}

/// Of a stored date the generated code can't hold.
pub(crate) const FAR: &str = "a stored far date";
/// Of a stored JSON text.
const JSON: &str = "a stored JSON text too deep or with a number too large";

/// What a stored value of a column of this type may be that the generated code doesn't read.
pub(crate) fn column(driver: Driver, ty: &FieldType) -> Option<&'static str> {
    Some(match ty {
        FieldType::Json => JSON,
        FieldType::Decimal if driver == Driver::Postgres => "a stored NaN or infinity",
        FieldType::F32 | FieldType::F64 if driver == Driver::Sqlite => "a stored NaN or infinity",
        FieldType::Timestamp | FieldType::DateTime | FieldType::Date => FAR,
        _ => return None,
    })
}

/// These stops wherever they are in a route's code, by `connector::route_id`: PHP can't answer
/// instead where the app has a session of its own.
pub(crate) fn anywhere(app: &App) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    late::visit_routes(app, |id, module, function, r, _| {
        let (mut open, mut found) = (BTreeSet::new(), BTreeSet::new());
        for m in late::translated_middleware(app, r) {
            let body = m.body.as_deref().unwrap_or_default();
            let source = m.source.as_deref().unwrap_or(&m.php_class);
            of_body(app, source, body, &mut open, &mut found);
        }
        if let Some((h, t)) = late::translated_handler(app, module, function) {
            let source = h.source.as_deref().unwrap_or(&h.php);
            of_body(app, source, &t.stmts, &mut open, &mut found);
        }
        if !found.is_empty() {
            out.entry(id).or_default().extend(found);
        }
    });
    let list = |(id, whys): (String, BTreeSet<String>)| (id, whys.into_iter().collect());
    out.into_iter().map(list).collect()
}

/// The stops of a body and of what it calls. `open`: the functions and jobs looked at.
fn of_body(
    app: &App,
    source: &str,
    body: &[S],
    open: &mut BTreeSet<String>,
    found: &mut BTreeSet<String>,
) {
    let mut look = Open::new(app);
    let mut calls = Vec::new();
    each_call_in_stmts(body, &mut |v| {
        let whys = look.why(v).into_iter();
        found.extend(whys.map(|why| format!("{source}: {why}")));
        match crate::body::step_of(v) {
            Some(Step::Call(name)) => calls.push((name, false)),
            Some(Step::Job(name)) => calls.push((name, true)),
            _ => {}
        }
    });
    for (name, job) in calls {
        if !open.insert(format!("{job} {name}")) {
            continue;
        }
        if job {
            for j in app.jobs.iter().filter(|j| j.name == name) {
                let failed = j.failed.iter().map(|(_, body)| body);
                for body in j.body.iter().chain(failed) {
                    of_body(app, &j.source, body, open, found);
                }
            }
        } else {
            for f in app.app_fns.iter().filter(|f| f.rust == name) {
                let body = f.body.as_deref().unwrap_or_default();
                of_body(app, &f.source, body, open, found);
            }
        }
    }
}

/// Of a `catch` whose class an error of the database may be.
pub(crate) const CATCH: &str = "a `catch` of an error the generated code may not raise as PHP's";
