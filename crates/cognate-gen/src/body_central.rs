//! Models whose rows are in the application's own database while a tenant is current: PHP sends
//! their queries to stancl/tenancy's central connection (`ir::Model::central`, MySQL).
//!
//! A generated query names that connection (`AppQuery::connection`, `Upsert::connection`); no
//! other read or write does. One of those would use the tenant's database, so each translated
//! statement is walked, and one that has it is a gap.

use super::walk::{Visit, each_call_in_stmts};
use super::{S, T};
use crate::php::{Arg, Expr};
use crate::report::GapClass;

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
    /// `model`: its name, or its class.
    pub(super) fn central(&self, model: &str) -> bool {
        let name = self.ctx.structs.get(model).map_or(model, String::as_str);
        self.ctx
            .app
            .and_then(|a| a.model(name))
            .is_some_and(|m| m.central)
    }

    /// Whether a translated statement reads or writes a central model on the current
    /// connection: a gap then.
    pub(super) fn leaves_central(&mut self, line: u32, stmts: &[S]) -> bool {
        let mut found = std::collections::BTreeSet::new();
        each_call_in_stmts(stmts, &mut |v| {
            if let Visit::OwnConnection(model) = v
                && self.central(model)
            {
                found.insert(format!("`{model}`"));
            }
        });
        if found.is_empty() {
            return false;
        }
        self.gap(
            line,
            GapClass::NotYet,
            "use of a model on the central connection without a query of its own",
            found.into_iter().collect::<Vec<_>>().join(", "),
        );
        true
    }
}
