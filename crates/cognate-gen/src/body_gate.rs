//! What the logged-in user may do: `Gate::authorize()`, `allows()`, `denies()`, `$this->authorize()`
//! and `$user->can()` on a model the app has a policy for.
//!
//! `body_login.rs` gives these calls the user it read. The policy's method is one of the app's own
//! methods, translated as any other (`call_app`): `authorize()` refuses with PHP's `403` where it
//! says no. A question whose answer the generator can't prove is a gap, so its handler answers
//! `501`; it is never taken for a no.

use super::login::{ALLOWS, AUTHORIZE};
use super::{E, GapClass, S, T, Ty};
use crate::cache_store::{in_app, in_packages};
use crate::facts::Facts;
use crate::names;
use crate::php::{Arg, Expr, Stmt, UnOp};

const WHAT: &str = "what the logged-in user may do";

/// Code that changes how Laravel's gate answers a policy's question: a callback before or after
/// it, or another policy than the one named after the model.
pub(crate) fn hooks(facts: &Facts) -> Option<String> {
    const CALLS: [&str; 8] = [
        "Gate::before(",
        "Gate::after(",
        "Gate::policy(",
        "guessPolicyNamesUsing(",
        "ate->before(",
        "ate->after(",
        "ate->policy(",
        "UsePolicy(",
    ];
    let find = |text: &str| {
        if !text.contains("Gate") && !text.contains("$policies") && !text.contains("UsePolicy") {
            return None;
        }
        let mut listed = false;
        text.lines().position(|l| {
            let code = l.trim_start();
            if code.starts_with("//") || code.starts_with('*') || code.starts_with("/*") {
                return false;
            }
            listed = (listed || code.contains("$policies")) && !code.starts_with("];");
            CALLS.iter().any(|c| code.contains(c)) || (listed && code.contains("=>"))
        })
    };
    in_app(facts, &find)
        .or_else(|| in_packages(facts, &find).map(|(package, at)| format!("{package}: {at}")))
}

fn arg(value: Expr) -> Arg {
    Arg {
        name: None,
        value,
        spread: false,
    }
}

impl T<'_, '_> {
    /// `authorize`: refuses with PHP's `AuthorizationException`, whose answer is this `abort()`'s.
    pub(super) fn gate_stmt(&mut self, line: u32, e: &Expr) -> Option<Option<Vec<S>>> {
        let Expr::Call(name, args) = e else {
            return None;
        };
        if name != AUTHORIZE {
            return None;
        }
        let refuse = Stmt::If {
            line,
            branches: vec![(
                Expr::Unary(
                    UnOp::Not,
                    Box::new(Expr::Call(ALLOWS.to_owned(), args.clone())),
                ),
                vec![Stmt::Expr(
                    line,
                    Expr::Call(
                        "abort".to_owned(),
                        vec![
                            arg(Expr::Int(403)),
                            arg(Expr::Str("This action is unauthorized.".to_owned())),
                        ],
                    ),
                )],
            )],
            otherwise: None,
        };
        Some(self.stmt_inner(&refuse))
    }

    /// Whether the user (the first argument) has the ability (the second).
    pub(super) fn gate_expr(&mut self, line: u32, args: &[Arg]) -> Option<(E, Ty)> {
        match self.ability(args) {
            Ok((policy, method, args)) => {
                let (e, ty) = self.call_app(line, &policy, &method, &args, None)?;
                if ty == Ty::Bool {
                    return Some((e, ty));
                }
                self.gap(
                    line,
                    GapClass::NotYet,
                    WHAT,
                    format!("`{policy}::{method}()` answers with something else than a boolean"),
                );
            }
            Err(why) => self.gap(line, GapClass::NotYet, WHAT, why),
        }
        None
    }

    /// The policy, its method and that method's arguments.
    fn ability(&self, args: &[Arg]) -> Result<(String, String, Vec<Arg>), String> {
        let app = self.ctx.app.ok_or("outside the app")?;
        let [user, ability, on] = args else {
            return Err("an ability that isn't asked about one model".to_owned());
        };
        if args.iter().any(|a| a.name.is_some() || a.spread) {
            return Err("named or spread arguments".to_owned());
        }
        if !matches!(&user.value, Expr::Var(v) if matches!(self.vars.get(v), Some(Ty::Model(_)))) {
            return Err("a guest may ask: the handler has a route without `auth`".to_owned());
        }
        let Expr::Str(ability) = &ability.value else {
            return Err("an ability whose name the generator can't read".to_owned());
        };
        if ability.contains('-') {
            return Err(format!("the ability `{ability}`"));
        }
        // A class instead of a model: PHP gives the policy's method the user alone.
        let (class, about) = match &on.value {
            Expr::ClassName(c) => (c.trim_start_matches('\\').to_owned(), None),
            Expr::Var(v) => match self.vars.get(v) {
                Some(Ty::Model(m)) => (
                    app.model(m).map(|m| m.class.clone()).unwrap_or_default(),
                    Some(on.clone()),
                ),
                _ => return Err(format!("`${v}` isn't one of the app's models")),
            },
            _ => return Err("an ability that isn't asked about one model".to_owned()),
        };
        if let Some(at) = app.gate_hooks.get_or_init(|| hooks(app.facts)) {
            return Err(format!("{at} changes how the gate answers"));
        }
        let policy = policy_of(app.facts, &class)
            .ok_or_else(|| format!("no policy is named after `{class}`"))?;
        if self.find_method(&policy, "before").is_some() {
            return Err(format!("`{policy}::before()` answers first"));
        }
        if self.find_method(&policy, ability).is_none() {
            return Err(format!("`{policy}` has no method `{ability}()`"));
        }
        let mut to = vec![user.clone()];
        to.extend(about);
        Ok((policy, ability.clone(), to))
    }
}

/// The policy Laravel finds for a model by name (`Gate::guessPolicyName`): `App\Models\Post` has
/// `App\Models\Policies\PostPolicy`, else `App\Policies\PostPolicy`.
fn policy_of(facts: &Facts, model: &str) -> Option<String> {
    let (mut namespace, base) = (model.rsplit_once('\\')?.0, names::basename(model));
    loop {
        let policy = format!("{namespace}\\Policies\\{base}Policy");
        if facts.class(&policy).is_some() {
            return Some(policy);
        }
        namespace = namespace.rsplit_once('\\')?.0;
    }
}
