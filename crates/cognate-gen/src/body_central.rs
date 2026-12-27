//! Models PHP reads and writes on a connection of their own (`ir::Model::pinned`), whatever the
//! current one is: a tenant's rows in the application's own database (stancl/tenancy's central
//! connection), a model with `$connection` or `getConnectionName()`. `body_named.rs` has the ones a
//! query took from another connection.
//!
//! A generated query names that connection (`AppQuery::connection`, `Upsert::connection`); no
//! other read or write does. One of those would use the current database, so each translated
//! statement is walked, and one that has it is a gap.
//!
//! What such a query holds (a value of its clauses, of a row it writes) is run where the query is,
//! on both targets, where PHP reads it on the current connection first: another query there is a
//! gap too, on every database. The model's observers are not: PHP runs them with the connection that
//! was current, and so do both targets (`target::upsert`, `php.InCurrent`).

use super::app::{AppE, AppS};
use super::walk::{Visit, each_call_in_stmts};
use super::{E, S, T};
use crate::models::OwnConnection;
use crate::php::{Arg, Expr};
use crate::report::GapClass;

const NOT_SET_UP: &str = "query on a connection the generated application doesn't set up";

/// `Model::query()->find($id)` for `Model::find($id)`, and `get()` for `all()`: a query, which
/// names the connection.
pub(super) fn query(class: &str, method: &str, args: &[Arg]) -> Expr {
    let all = method == "all";
    Expr::MethodCall {
        object: Box::new(Expr::StaticCall {
            class: class.to_owned(),
            method: "query".to_owned(),
            args: Vec::new(),
        }),
        method: if all { "get" } else { method }.to_owned(),
        args: args.to_vec(),
        nullsafe: false,
    }
}

impl T<'_, '_> {
    pub(super) fn central(&self, model: &str) -> bool {
        self.ctx
            .app
            .and_then(|a| a.model(model))
            .is_some_and(|m| m.central)
    }

    /// Whether PHP uses a connection of the model's own.
    pub(super) fn pinned(&self, model: &str) -> bool {
        self.policy_pinned.contains(model)
            || (self.ctx.app)
                .and_then(|a| a.model(model))
                .is_some_and(|m| m.pinned)
    }

    /// A gap where the generated application doesn't set the connection up (`config::sets_up`):
    /// the query would fail when it runs, after what the action wrote before it.
    pub(super) fn is_set_up(&mut self, line: u32, class: &str, connection: &str) -> Option<()> {
        let set_up = self.app().is_some_and(|a| {
            a.driver
                .is_some_and(|driver| crate::config::sets_up(a.facts, driver, connection))
        });
        if set_up {
            return Some(());
        }
        let named = match connection.strip_prefix("config:") {
            Some(key) => format!("`config('{key}')`"),
            None => format!("`{connection}`"),
        };
        self.gap(
            line,
            GapClass::NotYet,
            NOT_SET_UP,
            format!("`{}` on {named}", crate::names::basename(class)),
        );
        None
    }

    /// The connection `Model::on($name)` reads: the one its `getConnectionName()` answers, whatever
    /// the name. `on()` sets the model's `$connection`, and that method doesn't read it.
    /// Without a name PHP reads the current connection: a gap.
    pub(super) fn connection_read(&mut self, line: u32, class: &str, name: &str) -> Option<String> {
        let own = self
            .app()
            .and_then(|a| crate::models::own_connection(a.facts, class));
        let read = if matches!(own, None | Some(OwnConnection::Property(_))) {
            name.to_owned()
        } else {
            self.connection_is_known(line, class)?;
            self.pinned_connection(class).unwrap_or_default()
        };
        if read.is_empty() {
            let what = "Model::on() without a name";
            self.gap(line, GapClass::NotYet, what, format!("`{class}`"));
            return None;
        }
        self.is_set_up(line, class, &read)?;
        Some(read)
    }

    /// Whether the body of the app's function shows that it uses no database: it has only what
    /// [`computes`].
    fn reads_no_rows(&self, function: &str) -> bool {
        self.has_only(function, &computes)
    }

    /// Whether an observer of `model`, written on a named connection, does on the current one what
    /// PHP does: not one that starts or ends a tenant (inside one the generated `end()` answers
    /// 501, here after the row is written), nor one that sends a job, which waits for the
    /// transaction of either connection, nor one that runs a method of a service whose whole code
    /// isn't known (`World::only_computes`), which may do both. A model that isn't a central one
    /// keeps the connection `on()` gave it, and its `save()` and relations in an observer use that
    /// one: only an observer without a query is known then. So it is on another database than MySQL,
    /// for a central model too: no test asks PostgreSQL which schema has the observer's row.
    fn runs_on_current(&self, model: &str, function: &str) -> bool {
        let mysql = (self.ctx.app).is_some_and(|a| a.driver == Some(crate::ir::Driver::MySql));
        if !mysql || !self.central(model) {
            return self.reads_no_rows(function);
        }
        let world = self.ctx.services.and_then(|c| c.world.as_ref());
        self.has_only(function, &|v| match v {
            Visit::Dispatch(_)
            | Visit::Call { tenant: true, .. }
            | Visit::Stmt(S::InTenant { .. } | S::EndTenant(_)) => false,
            Visit::Service(member) => world.is_some_and(|w| w.only_computes(member)),
            _ => true,
        })
    }

    /// Whether the app's function, and each function it calls, is translated and has only what
    /// `fits`.
    fn has_only(&self, function: &str, fits: &dyn Fn(Visit<'_>) -> bool) -> bool {
        let Some(app) = self.ctx.app else {
            return false;
        };
        let mut seen = std::collections::BTreeSet::from([function.to_owned()]);
        let mut next = vec![function.to_owned()];
        while let Some(name) = next.pop() {
            let Some(body) = app.body_of(&name) else {
                return false;
            };
            let mut plain = true;
            each_call_in_stmts(&body, &mut |v| {
                plain &= fits(v);
                if let Visit::Call { function, .. } = v
                    && seen.insert(function.to_owned())
                {
                    next.push(function.to_owned());
                }
            });
            if !plain {
                return false;
            }
        }
        true
    }

    /// Whether a query names another connection than the one the model's `$connection` gives.
    fn moved_from_its_own(&self, q: &super::app::AppQuery) -> bool {
        self.pinned(&q.model) && q.connection != self.pinned_connection(&q.class)
    }

    /// Whether a translated statement reads or writes a model with a connection of its own on the
    /// current one, or another query inside one that names its connection: a gap then.
    pub(super) fn leaves_central(&mut self, line: u32, stmts: &[S]) -> bool {
        let mut found = std::collections::BTreeSet::new();
        let mut central = true;
        let mut moved = std::collections::BTreeSet::new();
        each_call_in_stmts(stmts, &mut |v| match v {
            Visit::OwnConnection(model) if self.pinned(model) => {
                central &= self.central(model);
                found.insert(format!("`{model}`"));
            }
            // `on()` takes the place of `$connection` for the model, not for the ones it is related
            // to: they have their own.
            Visit::Query(q) if !q.with.is_empty() && self.moved_from_its_own(q) => {
                central = false;
                found.insert(format!("`{}`", q.model));
            }
            Visit::Moved(what) => {
                moved.insert(format!("`{what}`"));
            }
            Visit::MovedCall(function) if !self.reads_no_rows(function) => {
                moved.insert(format!("`{function}`"));
            }
            Visit::HookCall { model, function } if !self.runs_on_current(model, function) => {
                moved.insert(format!("`{function}`"));
            }
            _ => {}
        });
        if !moved.is_empty() {
            self.gap(
                line,
                GapClass::NotYet,
                "query inside one on a named connection",
                moved.into_iter().collect::<Vec<_>>().join(", "),
            );
            return true;
        }
        if found.is_empty() {
            return false;
        }
        self.gap(
            line,
            GapClass::NotYet,
            if central {
                "use of a model on the central connection without a query of its own"
            } else {
                "use of a model with a connection of its own without a query of its own"
            },
            found.into_iter().collect::<Vec<_>>().join(", "),
        );
        true
    }
}

/// Whether `v` is known to use no database: values computed from other values, the request's own,
/// the configuration's and texts. Whatever isn't listed may use one.
fn computes(v: Visit<'_>) -> bool {
    match v {
        Visit::Expr(e) => match e {
            E::Str(_)
            | E::Int(_)
            | E::Float(_)
            | E::Bool(_)
            | E::Null
            | E::Var(..)
            | E::JsonObject(_)
            | E::JsonArray(_)
            | E::ToJson(_)
            | E::Format(_)
            | E::Binary(..)
            | E::Not(_)
            | E::Field(..)
            | E::Uuid
            | E::ToText(_)
            | E::IfElse(..)
            | E::UnwrapOr(..)
            | E::Func(..)
            | E::Some(_)
            | E::Trans { .. }
            | E::Locale
            | E::DefaultLocale
            | E::Header(_)
            | E::BearerToken
            | E::Elvis(..)
            | E::IsNull(..)
            | E::FieldIsNull { .. }
            | E::Now
            | E::Input(_)
            | E::JsonTruthy(_)
            | E::JsonGet { .. } => true,
            E::App(a) => matches!(
                **a,
                AppE::Call { .. }
                    | AppE::Php { .. }
                    | AppE::QueryParam(_)
                    | AppE::RouteParam(_)
                    | AppE::ClientIp
                    | AppE::Url(_)
                    | AppE::OptField { .. }
                    | AppE::MustField { .. }
                    | AppE::Widen(..)
                    | AppE::OptChain { .. }
                    | AppE::OptThen { .. }
                    | AppE::MatchSome { .. }
                    | AppE::Clock { .. }
            ),
            _ => false,
        },
        Visit::Stmt(s) => match s {
            S::Let { .. }
            | S::Assign { .. }
            | S::If { .. }
            | S::ForEach { .. }
            | S::Return(_)
            | S::ReturnUnit
            | S::ReturnValue(_)
            | S::Abort(_)
            | S::AbortWith(..)
            | S::LetSome { .. }
            | S::Expr(_) => true,
            S::App(a) => matches!(
                **a,
                AppS::Throw(_)
                    | AppS::Return(_)
                    | AppS::ReturnVoid
                    | AppS::Effect(_)
                    | AppS::Declare { .. }
                    | AppS::While { .. }
            ),
            _ => false,
        },
        Visit::Call { tenant, .. } => !tenant,
        Visit::Var(_) | Visit::Op { .. } => true,
        _ => false,
    }
}
