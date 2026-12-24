//! The uploaded files a handler validates: `$request->hasFile('cover')` and
//! `$request->file('cover')->store('covers', 'public')`.
//!
//! The file is the one the handler's own `validate()` read, on a local disk of
//! config/filesystems.php. PHP's `all()` holds the files beside the input, so a handler that also
//! takes the whole request, or a key of it without `input()`, isn't translated here.

use super::app::AppE;
use super::{E, GapClass, Mode, T, Ty};
use crate::disks::LocalDisk;
use crate::inputs::is_request;
use crate::ir;
use crate::php::{self, Arg, Expr, Stmt};

/// An uploaded file under `key` of the validated input `of`.
#[derive(Debug, Clone, PartialEq)]
pub struct Upload {
    pub of: Box<E>,
    pub key: String,
    /// `store($directory, $disk)`; without it, whether there is a file.
    pub store: Option<(Box<E>, LocalDisk)>,
}

/// Methods of the request that don't read its files.
const APART: &[&str] = &[
    "bearerToken",
    "boolean",
    "cookie",
    "expectsJson",
    "file",
    "fullUrl",
    "hasFile",
    "header",
    "input",
    "integer",
    "ip",
    "isMethod",
    "method",
    "path",
    "query",
    "route",
    "routeIs",
    "session",
    "url",
    "user",
    "userAgent",
    "validate",
    "wantsJson",
];

/// The keys of the input whose rules ask for a file, for a body that reads the request's files by
/// those keys alone.
pub fn files(input: &ir::Input, body: &[Stmt]) -> Vec<String> {
    let mut whole = false;
    let given = |args: &[Arg]| args.iter().any(|a| is_request(&a.value));
    for s in body {
        php::visit_stmt(s, &mut |e| {
            whole |= match e {
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    ..
                } => given(args) || is_request(object) && !APART.contains(&method.as_str()),
                Expr::Prop { object, .. } => is_request(object),
                Expr::Index(object, _) => is_request(object),
                Expr::Call(name, args) => given(args) || name == "request" && !args.is_empty(),
                Expr::StaticCall { args, .. } | Expr::New { args, .. } => given(args),
                _ => false,
            };
        });
    }
    if whole {
        return Vec::new();
    }
    input
        .fields
        .iter()
        .filter(|f| f.ty == ir::InputType::File)
        .map(|f| f.key.clone().unwrap_or_else(|| f.name.clone()))
        .collect()
}

/// `$request->file('key')`.
fn file_of(e: &Expr) -> Option<&str> {
    match e {
        Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } if method == "file" && args.len() == 1 && is_request(object) => {
            Expr::positional(args, 0)?.as_str()
        }
        _ => None,
    }
}

impl T<'_, '_> {
    pub(super) fn upload_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        if self.ctx.mode != Mode::Handler {
            return None;
        }
        if method == "hasFile" && args.len() == 1 && is_request(object) {
            let key = Expr::positional(args, 0)?.as_str()?.to_owned();
            let of = self.uploaded(line, "$request->hasFile()", &key);
            return Some(of.map(|of| (upload(of, key, None), Ty::Bool)));
        }
        if method == "store"
            && let Some(key) = file_of(object)
        {
            return Some(self.store(line, key, args));
        }
        None
    }

    fn store(&mut self, line: u32, key: &str, args: &[Arg]) -> Option<(E, Ty)> {
        const WHAT: &str = "->store() of an uploaded file";
        let of = self.uploaded(line, WHAT, key)?;
        let (Some(directory), Some(Expr::Str(disk)), 2) = (
            Expr::positional(args, 0),
            Expr::positional(args, 1),
            args.len(),
        ) else {
            self.gap(
                line,
                GapClass::NotYet,
                WHAT,
                "on a disk that isn't named: the environment chooses the default one".to_owned(),
            );
            return None;
        };
        let local = match crate::disks::local(self.ctx.app?.facts, disk) {
            Ok(local) => local,
            Err(why) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    WHAT,
                    format!("disk `{disk}`: {why}"),
                );
                return None;
            }
        };
        let (directory, ty) = self.expr(line, directory)?;
        if ty != Ty::Str {
            self.gap(
                line,
                GapClass::NotYet,
                WHAT,
                "its directory isn't text".to_owned(),
            );
            return None;
        }
        let store = Some((Box::new(directory), local));
        Some((upload(of, key.to_owned(), store), Ty::Str))
    }

    /// The validated input that holds the file `key`.
    fn uploaded(&mut self, line: u32, what: &str, key: &str) -> Option<E> {
        let files = self.ctx.app?.input_files.borrow();
        let found = self.vars.iter().find_map(|(var, ty)| match ty {
            Ty::Input(name)
                if files
                    .get(name)
                    .is_some_and(|keys| keys.iter().any(|k| k == key)) =>
            {
                Some(E::Var(var.clone(), ty.clone()))
            }
            _ => None,
        });
        drop(files);
        if found.is_none() {
            self.gap(
                line,
                GapClass::NotYet,
                what,
                format!(
                    "`{key}`: only a file the handler validates by its key, in a handler that doesn't take the whole request"
                ),
            );
        }
        found
    }
}

fn upload(of: E, key: String, store: Option<(Box<E>, LocalDisk)>) -> E {
    E::App(Box::new(AppE::Upload(Upload {
        of: Box::new(of),
        key,
        store,
    })))
}
