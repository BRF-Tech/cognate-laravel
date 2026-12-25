//! What the logged-in user may do: `Gate::authorize()`, `allows()`, `denies()`, `$this->authorize()`
//! and `$user->can()` on a model the app has a policy for.
//!
//! `body_login.rs` gives these calls the user it read. The policy's method is one of the app's own
//! methods, translated as any other (`call_app`): `authorize()` refuses with PHP's `403` where it
//! says no. A question whose answer the generator can't prove is a gap, so its handler answers
//! `501`; it is never taken for a no.

use super::login::{ALLOWS, AUTHORIZE, LoginE};
use super::{AppE, E, GapClass, S, T, Ty};
use crate::cache_store::{in_app, in_packages};
use crate::facts::Facts;
use crate::hooks;
use crate::names;
use crate::php::{Arg, Expr, Stmt, UnOp};

/// The user inside a question a guest may ask.
const USER: &str = "cognate_user";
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

    /// Whether the logged-in user has the ability (the first argument): nobody has, as in PHP.
    pub(super) fn gate_expr(&mut self, line: u32, args: &[Arg]) -> Option<(E, Ty)> {
        let (policy, method, about) = match self.ability(args) {
            Ok(found) => found,
            Err(why) => {
                self.gap(line, GapClass::NotYet, WHAT, why);
                return None;
            }
        };
        let to = |user: &str| {
            let mut to = vec![arg(Expr::Var(user.to_owned()))];
            to.extend(about.clone());
            to
        };
        let (user, ty) = self.current_user(line)?;
        if let (E::Var(v, _), Ty::Model(_)) = (&user, &ty) {
            return self.asked(line, &policy, &method, &to(v));
        }
        let Ty::OptModel(model) = ty else {
            return None;
        };
        // PHP asks a method whose user may be null about a guest too.
        if self
            .find_method(&policy, &method)
            .is_some_and(|m| m.params.first().is_none_or(|p| p.nullable))
        {
            self.gap(
                line,
                GapClass::NotYet,
                WHAT,
                format!("`{policy}::{method}()` answers for a guest too"),
            );
            return None;
        }
        let before = self.vars.insert(USER.to_owned(), Ty::Model(model));
        let allowed = self.asked(line, &policy, &method, &to(USER));
        match before {
            Some(ty) => self.vars.insert(USER.to_owned(), ty),
            None => self.vars.remove(USER),
        };
        let (allowed, ty) = allowed?;
        let may = LoginE::May {
            user: Box::new(user),
            var: USER.to_owned(),
            allowed: Box::new(allowed),
        };
        Some((E::App(Box::new(AppE::Login(may))), ty))
    }

    fn asked(&mut self, line: u32, policy: &str, method: &str, args: &[Arg]) -> Option<(E, Ty)> {
        let (e, ty) = self.call_app(line, policy, method, args, None)?;
        if ty == Ty::Bool {
            return Some((e, ty));
        }
        self.gap(
            line,
            GapClass::NotYet,
            WHAT,
            format!("`{policy}::{method}()` answers with something else than a boolean"),
        );
        None
    }

    /// The policy, its method, and what the method gets after the user.
    fn ability(&self, args: &[Arg]) -> Result<(String, String, Option<Arg>), String> {
        let app = self.ctx.app.ok_or("outside the app")?;
        let [ability, on] = args else {
            return Err("an ability that isn't asked about one model".to_owned());
        };
        if args.iter().any(|a| a.name.is_some() || a.spread) {
            return Err("named or spread arguments".to_owned());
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
        let before = hooks::Member::Method("before");
        let found = hooks::find(app.facts, &policy, before, hooks::LARAVEL);
        if let hooks::Found::Own(_) = found {
            return Err(format!("`{policy}::before()` answers first"));
        }
        if let Some(why) = found.elsewhere(before) {
            return Err(format!(
                "{why}: PHP asks `{policy}` that before the ability"
            ));
        }
        if self.find_method(&policy, ability).is_none() {
            return Err(format!("`{policy}` has no method `{ability}()`"));
        }
        Ok((policy, ability.clone(), about))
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
