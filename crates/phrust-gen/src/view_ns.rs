//! The app's own view namespaces (generators v0.11): `$this->loadViewsFrom($path, 'ns')` in the
//! `register()` or `boot()` of a service provider the app loaded (php-facts' `laravel.providers`,
//! modules included), as Laravel's `ServiceProvider::loadViewsFrom` registers them: the app's
//! `resources/views/vendor/<ns>` first when it exists, then `$path`. A view `ns::a.b` is
//! `<dir>/a/b.blade.php` in the first of them that has it.
//!
//! The path is read from the provider's code where it is spelled out: literal text, `__DIR__`,
//! `.`, `base_path('x')`, `resource_path('x')`, a property of the provider whose default is
//! such an expression (`$this->moduleDir`), and a local variable assigned such an expression
//! once before; `parent::boot()` / `parent::register()` follow the app's provider base classes,
//! and `if (is_dir($path)) { .. }` around the call is decided by the app's files, as PHP
//! decides it when it boots. A call whose path or namespace is computed any other way, or under
//! another condition, registers nothing here; its views stay views outside the app's
//! `resources/views` (a gap where a body renders one).

use std::collections::BTreeMap;

use crate::facts::Facts;
use crate::php::{self, BinOp, Expr, Stmt};

/// Namespace -> the app-relative directories PHP searches, in order.
pub fn namespaces(facts: &Facts) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let Some(providers) = facts.providers.as_ref() else {
        return out;
    };
    for class in providers {
        for method in ["register", "boot"] {
            let mut found = Vec::new();
            walk_method(facts, class, class, method, 0, &mut found);
            for (ns, dir) in found {
                let dirs = out.entry(ns.clone()).or_default();
                // `loadViewsFrom` puts the app's `vendor/<ns>` override before the path.
                let vendor = format!("resources/views/vendor/{ns}");
                if facts.app_dir.join(&vendor).is_dir() && !dirs.contains(&vendor) {
                    dirs.push(vendor);
                }
                if !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
    }
    out
}

/// The `loadViewsFrom` calls of `class::method` (found on `owner` or the app classes it
/// extends), `$this` being `class`.
fn walk_method(
    facts: &Facts,
    class: &str,
    owner: &str,
    method: &str,
    depth: usize,
    out: &mut Vec<(String, String)>,
) {
    if depth > 8 {
        return;
    }
    let Some((file, parsed)) = facts.class(owner) else {
        return;
    };
    let Some(c) = parsed.class(owner) else {
        return;
    };
    let Some(m) = c.method(method) else {
        if let Some(parent) = app_parent(c) {
            walk_method(facts, class, &parent, method, depth + 1, out);
        }
        return;
    };
    let dir = file_dir(&file);
    let mut locals: BTreeMap<String, String> = BTreeMap::new();
    let ctx = Fold {
        facts,
        class,
        dir: &dir,
    };
    walk_stmts(&ctx, owner, &m.body, &mut locals, depth, out);
}

struct Fold<'a> {
    facts: &'a Facts,
    /// The provider `$this` is (its properties' defaults).
    class: &'a str,
    /// The directory of the file the code is in (`__DIR__`), app-relative.
    dir: &'a str,
}

fn walk_stmts(
    ctx: &Fold<'_>,
    owner: &str,
    stmts: &[Stmt],
    locals: &mut BTreeMap<String, String>,
    depth: usize,
    out: &mut Vec<(String, String)>,
) {
    for st in stmts {
        match st {
            Stmt::Expr(_, Expr::Assign { target, value, op }) if *op == php::AssignOp::Assign => {
                if let Expr::Var(v) = &**target {
                    match fold(ctx, value, locals) {
                        Some(path) => {
                            locals.insert(v.clone(), path);
                        }
                        None => {
                            locals.remove(v);
                        }
                    }
                }
            }
            Stmt::Expr(
                _,
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    ..
                },
            ) if php::is_this(object) && method == "loadViewsFrom" && args.len() == 2 => {
                let path = fold(ctx, &args[0].value, locals);
                let ns = match &args[1].value {
                    Expr::Str(s) => Some(s.clone()),
                    _ => None,
                };
                if let (Some(path), Some(ns)) = (path, ns)
                    && args.iter().all(|a| a.name.is_none() && !a.spread)
                {
                    out.push((ns, path));
                }
            }
            // `parent::boot()` / `parent::register()`: the app's base provider's method.
            Stmt::Expr(
                _,
                Expr::StaticCall {
                    class,
                    method,
                    args,
                },
            ) if class.eq_ignore_ascii_case("parent") && args.is_empty() => {
                if let Some((_, parsed)) = ctx.facts.class(owner)
                    && let Some(c) = parsed.class(owner)
                    && let Some(parent) = app_parent(c)
                {
                    walk_method(ctx.facts, ctx.class, &parent, method, depth + 1, out);
                }
            }
            // `if (is_dir($path)) { .. }`: decided by the app's files.
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                let mut taken = false;
                let mut decided = true;
                for (cond, body) in branches {
                    match is_dir(ctx, cond, locals) {
                        Some(true) => {
                            walk_stmts(ctx, owner, body, locals, depth, out);
                            taken = true;
                            break;
                        }
                        Some(false) => {}
                        None => {
                            decided = false;
                            break;
                        }
                    }
                }
                if decided
                    && !taken
                    && let Some(o) = otherwise
                {
                    walk_stmts(ctx, owner, o, locals, depth, out);
                }
            }
            _ => {}
        }
    }
}

/// `is_dir(<path>)` and `! is_dir(<path>)` on a path the code spells out.
fn is_dir(ctx: &Fold<'_>, cond: &Expr, locals: &BTreeMap<String, String>) -> Option<bool> {
    match cond {
        Expr::Call(name, args) if name == "is_dir" && args.len() == 1 => {
            let path = fold(ctx, &args[0].value, locals)?;
            Some(ctx.facts.app_dir.join(&path).is_dir())
        }
        Expr::Unary(php::UnOp::Not, x) => is_dir(ctx, x, locals).map(|b| !b),
        _ => None,
    }
}

/// An app-relative path the expression spells out, normalized (`a/b/../c` is `a/c`); `None`
/// when it is computed another way or leaves the app.
fn fold(ctx: &Fold<'_>, e: &Expr, locals: &BTreeMap<String, String>) -> Option<String> {
    let text = fold_text(ctx, e, locals, 0)?;
    normalize(&text)
}

/// The expression as text, with `__DIR__` as the app-relative directory (`<app>` marks the app's
/// root, so a later `..` can be checked against it).
fn fold_text(
    ctx: &Fold<'_>,
    e: &Expr,
    locals: &BTreeMap<String, String>,
    depth: usize,
) -> Option<String> {
    if depth > 8 {
        return None;
    }
    match e {
        Expr::Str(s) => Some(s.clone()),
        Expr::Const(c) if c == "__DIR__" => Some(format!("<app>/{}", ctx.dir)),
        Expr::Binary(BinOp::Concat, l, r) => {
            Some(fold_text(ctx, l, locals, depth + 1)? + &fold_text(ctx, r, locals, depth + 1)?)
        }
        Expr::Interp(parts) => {
            let mut s = String::new();
            for p in parts {
                s.push_str(&fold_text(ctx, p, locals, depth + 1)?);
            }
            Some(s)
        }
        Expr::Var(v) => locals.get(v).map(|p| format!("<app>/{p}")),
        Expr::Call(name, args) if matches!(name.as_str(), "base_path" | "resource_path") => {
            let base = if name == "base_path" {
                "<app>"
            } else {
                "<app>/resources"
            };
            match args.as_slice() {
                [] => Some(base.to_owned()),
                [a] if a.name.is_none() && !a.spread => {
                    let rest = fold_text(ctx, &a.value, locals, depth + 1)?;
                    Some(format!("{base}/{}", rest.trim_start_matches('/')))
                }
                _ => None,
            }
        }
        Expr::Prop { object, name, .. } if php::is_this(object) => {
            let (file, parsed) = ctx.facts.class(ctx.class)?;
            let c = parsed.class(ctx.class)?;
            let p = c
                .properties
                .iter()
                .find(|p| &p.name == name && !p.is_static)?;
            let default = p.default.as_ref()?;
            let sub = Fold {
                facts: ctx.facts,
                class: ctx.class,
                dir: &file_dir(&file),
            };
            fold_text(&sub, default, &BTreeMap::new(), depth + 1)
        }
        _ => None,
    }
}

/// `<app>/a/b/../c` as `a/c`; `None` when it isn't under the app's root.
fn normalize(text: &str) -> Option<String> {
    let rest = text.strip_prefix("<app>")?;
    let mut parts: Vec<&str> = Vec::new();
    for seg in rest.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// The directory of an app-relative file.
fn file_dir(file: &str) -> String {
    match file.rsplit_once('/') {
        Some((d, _)) => d.to_owned(),
        None => String::new(),
    }
}

/// The class a provider extends, when it is one of the app's own.
fn app_parent(c: &php::Class) -> Option<String> {
    let p = c.extends.as_deref()?.trim_start_matches('\\');
    (p.starts_with("App\\") || p.starts_with("Modules\\")).then(|| p.to_owned())
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn paths_are_normalized_inside_the_app() {
        assert_eq!(
            normalize("<app>/Modules/Shop/app/Providers/../../resources/views").as_deref(),
            Some("Modules/Shop/resources/views")
        );
        assert_eq!(normalize("<app>/a/./b//c").as_deref(), Some("a/b/c"));
        assert_eq!(normalize("<app>/../outside"), None);
        assert_eq!(normalize("/etc/views"), None);
    }
}
