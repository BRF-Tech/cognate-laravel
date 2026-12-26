//! What a console command and a queued job do besides the handler rules (generators v0.9): the
//! command's arguments and output, the `File` facade (and `Illuminate\Filesystem\Filesystem`
//! injected into `handle()`), the paths helpers, a command that runs another one, and a job's
//! attempts.
//!
//! Output prints what PHP prints when the output isn't a terminal (`src/console_php.rs`):
//! Laravel's `info()`, `line()`, `comment()`, `error()`, `warn()` and `question()` write
//! `<style>text</style>` to stdout through Symfony's `OutputFormatter`, which leaves out the style
//! tags it knows and keeps the others; `table()` is Symfony's `Table` in its `default` style;
//! `$this->output->createProgressBar()` is Symfony's `ProgressBar`, which writes to stderr
//! (Symfony 8.1 `ProgressBar::__construct` takes `getErrorOutput()`) and, without decoration, a
//! new line per redraw, throttled by time as Symfony throttles it.
//!
//! The `File` facade and the path helpers run on the file system as PHP's `Filesystem` does
//! (`is_dir`, `mkdir` recursive, `glob` sorted, `copy`; Symfony Finder's `directories()` and
//! `allFiles()` skip dot files and VCS directories and sort by name). `base_path()` is the Rust
//! app's own base path (`APP_BASE_PATH`, made absolute as PHP's `dirname(__DIR__)` is), and
//! `public_path()` / `storage_path()` lie under it.

use super::{E, S, T, Ty};
use crate::names;
use crate::php::{self, BinOp, Expr, Stmt, UnOp};
use crate::report::GapClass;

/// What a job's or command's body needs from its function.
#[derive(Debug, Clone, Default)]
pub struct WorkerState {
    /// `$this->attempts()`: a job's `handle` takes `&Attempt`.
    pub attempt: bool,
    /// Inside a `foreach` over a list of paths or files: a plain Rust `for`, so `continue` and
    /// `break` are Rust's.
    pub loops: usize,
    /// What the body does, statement by statement (`late.rs`).
    pub parts: Vec<crate::late::Part>,
}

/// `Illuminate\Filesystem\Filesystem`: the `File` facade's object, which a `handle()` may take.
pub const FILESYSTEM: &str = "Illuminate\\Filesystem\\Filesystem";
/// Symfony's progress bar (`$this->output->createProgressBar()`).
pub const PROGRESS_BAR: &str = "Symfony\\Component\\Console\\Helper\\ProgressBar";
/// One file `File::allFiles()` found (Symfony Finder's `SplFileInfo`).
pub const FILE_INFO: &str = "Symfony\\Component\\Finder\\SplFileInfo";
/// A list of paths (`File::glob()`, `File::directories()`).
const PATHS: &str = "cognate:paths";
/// A list of found files (`File::allFiles()`, `File::files()`).
const FILES: &str = "cognate:files";

/// A framework class a `handle()` may take that this module translates.
pub fn injectable(class: &str) -> bool {
    class == FILESYSTEM
}

/// An expression this module translates.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkerE {
    /// `base_path($path)` and the other path helpers: (helper, the path or `None`).
    Path(&'static str, Option<E>),
    /// A file system operation of `src/console_php.rs` (`is_directory`, `glob`, ...), with its
    /// arguments; `fallible`: PHP's warning on failure is Laravel's `ErrorException`.
    Fs {
        op: &'static str,
        args: Vec<E>,
        fallible: bool,
    },
    /// A found file's `getExtension()`, `getRelativePathname()`, ...: (file, accessor).
    FileInfo(Box<E>, &'static str),
    /// `count()` of a list of paths or files.
    Count(Box<E>),
    /// A job's `$this->attempts()`.
    Attempts,
    /// A string argument as PHP's `(int)` reads it (`(int) $this->option('chunk')`).
    TextToInt(Box<E>),
    /// `hash_hmac('sha256', $data, $key)`: lowercase hex (`src/php_hash.rs`). Each argument is
    /// optional text: null is PHP's `TypeError` (the files that use it declare `strict_types`;
    /// without it PHP would read null as `""`, a gap).
    HashHmac { data: Box<E>, key: Box<E> },
    /// `now()->addSeconds($n)` and the like: the time moved by `$n * factor` seconds.
    TimeShift {
        at: Box<E>,
        seconds: Box<E>,
        factor: i64,
    },
    /// `$this->backoff()[$i] ?? $default` on a job whose `backoff()` returns a literal list: the
    /// entry, or the default (`None`: no `??`, a missing key is PHP's warning).
    IntListAt {
        list: Vec<i64>,
        index: Box<E>,
        default: Option<Box<E>>,
    },
}

/// A statement this module translates.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkerS {
    /// `$this->info($text)` and the others: Laravel's `line($text, $style)`.
    Line {
        style: Option<String>,
        text: E,
    },
    /// `$this->newLine($count)`.
    NewLine(E),
    /// `$this->table($headers, $rows)`.
    Table {
        headers: Vec<E>,
        rows: E,
    },
    /// `$bar = $this->output->createProgressBar($max)`.
    ProgressNew {
        var: String,
        max: E,
    },
    /// `$bar->advance($step)`.
    ProgressAdvance {
        var: String,
        step: E,
    },
    /// `$bar->start($max)`.
    ProgressStart {
        var: String,
        max: Option<E>,
    },
    /// `$bar->finish()`.
    ProgressFinish {
        var: String,
    },
    /// A file system operation run for its effect (`ensure_directory_exists`, `copy`).
    Fs {
        op: &'static str,
        args: Vec<E>,
    },
    /// `continue` / `break` in a `foreach` over a list of paths or files.
    Continue,
    Break,
    /// `$this->call('name', [..])` / `callSilently('name', [..])` as a statement: the other
    /// command's translated code, with its arguments (`--option` names keep their dashes).
    CallCommand {
        name: String,
        args: Vec<(String, E)>,
        silent: bool,
        /// Where PHP calls it (line).
        line: u32,
        /// The other command's module and its `run` arguments in order, once every command is
        /// translated (`classes.rs`).
        target: Option<(String, Vec<E>)>,
    },
}

/// Every `$this->call()` in `stmts`, with its command's name and arguments.
pub fn calls_mut(stmts: &mut [S], f: &mut dyn FnMut(&mut WorkerS)) {
    for s in stmts {
        match s {
            S::Worker(w) => f(w),
            S::If {
                branches,
                otherwise,
            } => {
                for (_, b) in branches {
                    calls_mut(b, f);
                }
                if let Some(o) = otherwise {
                    calls_mut(o, f);
                }
            }
            S::ForEach { body, .. } | S::InTenant { body, .. } => calls_mut(body, f),
            S::LetSome { otherwise, .. } => calls_mut(otherwise, f),
            S::App(a) => match &mut **a {
                super::AppS::InTenant { body, .. } | super::AppS::Transaction { body, .. } => {
                    calls_mut(body, f)
                }
                super::AppS::Try(t) => {
                    calls_mut(&mut t.body, f);
                    for c in &mut t.catches {
                        calls_mut(&mut c.body, f);
                    }
                }
                super::AppS::ForEachJson(l) => calls_mut(&mut l.body, f),
                _ => {}
            },
            _ => {}
        }
    }
}

/// The `run` arguments of a command called with `args` (`--name` for options), in the order of
/// its signature, or why they don't fit (PHP's console would refuse them).
pub fn call_arguments(callee: &crate::ir::Command, args: &[(String, E)]) -> Result<Vec<E>, String> {
    use crate::ir::ArgKind;
    for (k, _) in args {
        let known = callee.args.iter().any(|a| match a.kind {
            ArgKind::Positional | ArgKind::OptionalPositional => *k == a.php,
            _ => *k == format!("--{}", a.php),
        });
        if !known {
            return Err(format!(
                "`{k}` isn't an argument or option of `{}`",
                callee.name
            ));
        }
    }
    let mut out = Vec::new();
    for a in &callee.args {
        let key = match a.kind {
            ArgKind::Positional | ArgKind::OptionalPositional => a.php.clone(),
            _ => format!("--{}", a.php),
        };
        let given = args.iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone());
        let value = match (a.kind, given) {
            (ArgKind::Positional, Some(v)) | (ArgKind::ValueWithDefault, Some(v)) => v,
            (ArgKind::Positional, None) => {
                return Err(format!("`{}` needs its argument `{}`", callee.name, a.php));
            }
            (ArgKind::OptionalPositional | ArgKind::Value, Some(v)) => E::Some(Box::new(v)),
            (ArgKind::OptionalPositional | ArgKind::Value, None) => {
                E::App(Box::new(super::AppE::Php {
                    op: "none",
                    args: Vec::new(),
                }))
            }
            (ArgKind::Flag, Some(E::Bool(b))) => E::Bool(b),
            (ArgKind::Flag, Some(_)) => {
                return Err(format!("the flag `--{}` is given a value", a.php));
            }
            (ArgKind::Flag, None) => E::Bool(false),
            (ArgKind::ValueWithDefault, None) => E::Str(a.default.clone().unwrap_or_default()),
        };
        out.push(value);
    }
    Ok(out)
}

/// The console's output methods and the style Laravel writes their text in.
fn output_style(method: &str) -> Option<Option<&'static str>> {
    Some(match method {
        "line" => None,
        "info" => Some("info"),
        "comment" => Some("comment"),
        "error" => Some("error"),
        "warn" => Some("warning"),
        "question" => Some("question"),
        _ => return None,
    })
}

/// The paths helpers: PHP name -> runtime helper.
fn path_helper(name: &str) -> Option<&'static str> {
    Some(match name {
        "base_path" => "base_path",
        "public_path" => "public_path",
        "storage_path" => "storage_path",
        "resource_path" => "resource_path",
        "app_path" => "app_path",
        "database_path" => "database_path",
        "config_path" => "config_path",
        "lang_path" => "lang_path",
        _ => return None,
    })
}

/// `File::x(..)` / `$files->x(..)`: (runtime op, arity, result type, fallible).
fn fs_method(method: &str) -> Option<(&'static str, usize, &'static str, bool)> {
    Some(match method {
        "isDirectory" => ("is_directory", 1, "bool", false),
        "exists" => ("exists", 1, "bool", false),
        "isFile" => ("is_file", 1, "bool", false),
        "missing" => ("missing", 1, "bool", false),
        "ensureDirectoryExists" => ("ensure_directory_exists", 1, "unit", true),
        "copy" => ("copy", 2, "bool", true),
        "glob" => ("glob", 1, PATHS, false),
        "directories" => ("directories", 1, PATHS, true),
        "allFiles" => ("all_files", 1, FILES, true),
        "files" => ("files", 1, FILES, true),
        "basename" => ("basename", 1, "str", false),
        "dirname" => ("dirname", 1, "str", false),
        "extension" => ("extension", 1, "str", false),
        "name" => ("name", 1, "str", false),
        _ => return None,
    })
}

/// PHP's own file functions: name -> (runtime op, arity, result type).
fn php_fs_function(name: &str) -> Option<(&'static str, usize, &'static str)> {
    Some(match name {
        "is_dir" => ("is_directory", 1, "bool"),
        "is_file" => ("is_file", 1, "bool"),
        "file_exists" => ("exists", 1, "bool"),
        "basename" => ("basename", 1, "str"),
        "dirname" => ("dirname", 1, "str"),
        _ => return None,
    })
}

/// A found file's accessors (Symfony Finder's `SplFileInfo`).
fn file_info_method(method: &str) -> Option<&'static str> {
    Some(match method {
        "getExtension" => "extension",
        "getFilename" => "filename",
        "getPathname" | "__toString" => "pathname",
        "getRelativePathname" => "relative_pathname",
        "getRelativePath" => "relative_path",
        "getBasename" => "basename",
        _ => return None,
    })
}

fn is_file_facade(class: &str) -> bool {
    matches!(
        class.trim_start_matches('\\'),
        "Illuminate\\Support\\Facades\\File" | "File"
    )
}

fn result_ty(kind: &str) -> Ty {
    match kind {
        "bool" => Ty::Bool,
        "str" => Ty::Str,
        "unit" => Ty::Null,
        PATHS => Ty::Obj(PATHS.to_owned(), super::ObjTy::Paths),
        _ => Ty::Obj(FILES.to_owned(), super::ObjTy::Files),
    }
}

impl T<'_, '_> {
    /// The command's `$this->output->createProgressBar()`.
    fn is_this_output(e: &Expr) -> bool {
        matches!(e, Expr::Prop { object, name, nullsafe: false } if php::is_this(object) && name == "output")
    }

    /// A variable that holds an object of `class`.
    fn var_of(&self, e: &Expr, class: &str) -> Option<String> {
        let Expr::Var(v) = e else {
            return None;
        };
        match self.vars.get(v) {
            Some(Ty::Obj(c, _)) if c == class => Some(v.clone()),
            _ => None,
        }
    }

    /// A text argument (a path, a line of output), or a gap.
    fn worker_text(&mut self, line: u32, e: &Expr, what: &str) -> Option<E> {
        let (v, ty) = self.expr(line, e)?;
        match ty {
            Ty::Str => Some(v),
            Ty::Int => Some(E::ToText(Box::new(v))),
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("{what} that isn't text"),
                    format!("a `{ty:?}` value"),
                );
                None
            }
        }
    }

    /// An integer argument (a count, a step).
    fn worker_int(&mut self, line: u32, e: &Expr, what: &str) -> Option<E> {
        let (v, ty) = self.expr(line, e)?;
        if ty != Ty::Int {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("{what} that isn't an integer"),
                format!("a `{ty:?}` value"),
            );
            return None;
        }
        Some(v)
    }

    /// The arguments of a file system call, as text.
    fn fs_args(&mut self, line: u32, args: &[php::Arg], arity: usize) -> Option<Vec<E>> {
        if args.len() != arity || args.iter().any(|a| a.name.is_some() || a.spread) {
            self.gap(
                line,
                GapClass::NotYet,
                "file system call with optional, named or spread arguments",
                format!("{} argument(s)", args.len()),
            );
            return None;
        }
        let mut out = Vec::new();
        for a in args {
            out.push(self.worker_text(line, &a.value, "path")?);
        }
        Some(out)
    }

    /// An expression this module translates, or `None` to leave it to the other rules.
    pub(super) fn worker_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        match e {
            // `base_path('assets')`, `public_path()`.
            Expr::Call(name, args) if path_helper(name).is_some() && args.len() <= 1 => {
                let helper = path_helper(name)?;
                let arg = match Expr::positional(args, 0) {
                    Some(a) => match self.worker_text(line, a, "path") {
                        Some(v) => Some(v),
                        None => return Some(None),
                    },
                    None => None,
                };
                Some(Some((
                    E::Worker(Box::new(WorkerE::Path(helper, arg))),
                    Ty::Str,
                )))
            }
            // `is_dir($p)`, `basename($p)`.
            Expr::Call(name, args) if php_fs_function(name).is_some() => {
                let (op, arity, kind) = php_fs_function(name)?;
                if name == "dirname" && args.len() == 2 {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "dirname() with levels",
                        String::new(),
                    );
                    return Some(None);
                }
                let args = match self.fs_args(line, args, arity) {
                    Some(a) => a,
                    None => return Some(None),
                };
                Some(Some((
                    E::Worker(Box::new(WorkerE::Fs {
                        op,
                        args,
                        fallible: false,
                    })),
                    result_ty(kind),
                )))
            }
            // `File::isDirectory($p)`, `$files->exists($p)`.
            Expr::StaticCall {
                class,
                method,
                args,
            } if is_file_facade(class) => Some(self.fs_call(line, method, args)),
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if matches!(&**object, Expr::Var(v) if self.injected_vars.get(v).is_some_and(|c| c == FILESYSTEM)) => {
                Some(self.fs_call(line, method, args))
            }
            // `$file->getExtension()` on a file `File::allFiles()` found.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if args.is_empty() && self.var_of(object, FILE_INFO).is_some() => {
                let Some(accessor) = file_info_method(method) else {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "method of a found file",
                        format!("`->{method}()`"),
                    );
                    return Some(None);
                };
                let var = self.var_of(object, FILE_INFO)?;
                Some(Some((
                    E::Worker(Box::new(WorkerE::FileInfo(
                        Box::new(E::Var(var, Ty::Null)),
                        accessor,
                    ))),
                    Ty::Str,
                )))
            }
            // `count(File::glob(..))`.
            Expr::Call(name, args) if name == "count" && args.len() == 1 => {
                let mark = self.gaps.len();
                let Some((v, ty)) = self.expr(line, &args[0].value) else {
                    self.gaps.truncate(mark);
                    return None;
                };
                match ty {
                    Ty::Obj(c, _) if c == PATHS || c == FILES => Some(Some((
                        E::Worker(Box::new(WorkerE::Count(Box::new(v)))),
                        Ty::Int,
                    ))),
                    _ => {
                        self.gaps.truncate(mark);
                        None
                    }
                }
            }
            // A command's arguments and options.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.ctx.mode == super::Mode::Command
                && php::is_this(object)
                && (method == "argument" || method == "option") =>
            {
                let Some(Expr::Str(key)) = Expr::positional(args, 0) else {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("$this->{method}() without a literal name"),
                        "all arguments or options as an array".to_owned(),
                    );
                    return Some(None);
                };
                match self.ctx.this_props.get(&format!("{method}:{key}")) {
                    Some((super::ThisProp::Var(v), ty)) => {
                        Some(Some((E::Var(v.clone(), ty.clone()), ty.clone())))
                    }
                    Some((prop, ty)) => {
                        Some(Some((E::SelfField(prop.clone(), ty.clone()), ty.clone())))
                    }
                    None => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            &format!("$this->{method}() of a name the signature doesn't declare"),
                            format!("`{key}`"),
                        );
                        Some(None)
                    }
                }
            }
            // `(int) $this->option('chunk')`.
            Expr::Unary(UnOp::CastInt, x)
                if self.ctx.mode == super::Mode::Command
                    && matches!(&**x, Expr::MethodCall { object, method, .. } if php::is_this(object) && (method == "argument" || method == "option")) =>
            {
                let Some((v, ty)) = self.expr(line, x) else {
                    return Some(None);
                };
                match ty {
                    Ty::Str => Some(Some((
                        E::Worker(Box::new(WorkerE::TextToInt(Box::new(v)))),
                        Ty::Int,
                    ))),
                    Ty::Opt(t) if *t == Ty::Str => Some(Some((
                        E::Worker(Box::new(WorkerE::TextToInt(Box::new(E::UnwrapOr(
                            Box::new(v),
                            Box::new(E::Str(String::new())),
                        ))))),
                        Ty::Int,
                    ))),
                    Ty::Bool => Some(Some((
                        E::IfElse(Box::new(v), Box::new(E::Int(1)), Box::new(E::Int(0))),
                        Ty::Int,
                    ))),
                    _ => None,
                }
            }
            // `(bool) $this->option('force')` on a flag.
            Expr::Unary(UnOp::CastBool, x)
                if self.ctx.mode == super::Mode::Command
                    && matches!(&**x, Expr::MethodCall { object, method, .. } if php::is_this(object) && method == "option") =>
            {
                let Some((v, ty)) = self.expr(line, x) else {
                    return Some(None);
                };
                (ty == Ty::Bool).then_some(Some((v, Ty::Bool)))
            }
            // `now()->addSeconds($n)` / `subSeconds` / `addMinutes` / `subMinutes`: exact
            // durations on a point in time (Carbon's mutable `now()` returns itself).
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if args.len() == 1
                && args[0].plain()
                && matches!(
                    method.as_str(),
                    "addSeconds" | "subSeconds" | "addMinutes" | "subMinutes"
                )
                && matches!(&**object, Expr::Call(n, a) if n == "now" && a.is_empty()) =>
            {
                let Some((at, ty)) = self.expr(line, object) else {
                    return Some(None);
                };
                if ty != Ty::Time {
                    return Some(None);
                }
                let Some(n) = self.worker_int(line, &args[0].value, "time shift") else {
                    return Some(None);
                };
                let unit = if method.ends_with("Minutes") { 60 } else { 1 };
                let sign = if method.starts_with("sub") { -1 } else { 1 };
                Some(Some((
                    E::Worker(Box::new(WorkerE::TimeShift {
                        at: Box::new(at),
                        seconds: Box::new(n),
                        factor: unit * sign,
                    })),
                    Ty::Time,
                )))
            }
            // `hash_hmac('sha256', $data, $key)`.
            Expr::Call(name, args)
                if name == "hash_hmac"
                    && args.len() == 3
                    && args.iter().all(|a| a.name.is_none() && !a.spread)
                    && matches!(&args[0].value, Expr::Str(a) if a.eq_ignore_ascii_case("sha256")) =>
            {
                if !self.strict_types() {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "hash_hmac() in a file without strict_types",
                        "PHP would read a null argument as \"\" (deprecated): only the strict form is translated".to_owned(),
                    );
                    return Some(None);
                }
                let mut parts = Vec::new();
                for a in &args[1..] {
                    let Some((v, ty)) = self.expr(line, &a.value) else {
                        return Some(None);
                    };
                    let v = match ty {
                        Ty::Str => E::Some(Box::new(v)),
                        Ty::Opt(t) if *t == Ty::Str => v,
                        Ty::Null => E::App(Box::new(super::AppE::Php {
                            op: "none",
                            args: Vec::new(),
                        })),
                        // A PHP value that holds a string (`json_encode()`'s `string|false`):
                        // anything else is the `strict_types` `TypeError`.
                        Ty::Json => E::Some(Box::new(E::App(Box::new(super::AppE::Php {
                            op: "strict_text",
                            args: vec![v],
                        })))),
                        other => {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "hash_hmac() of something other than text",
                                format!("a `{other:?}` value"),
                            );
                            return Some(None);
                        }
                    };
                    parts.push(v);
                }
                let key = parts.pop()?;
                let data = parts.pop()?;
                Some(Some((
                    E::Worker(Box::new(WorkerE::HashHmac {
                        data: Box::new(data),
                        key: Box::new(key),
                    })),
                    Ty::Str,
                )))
            }
            // `$this->backoff()[$i] ?? $default` on a job whose `backoff()` returns a list.
            Expr::Binary(php::BinOp::Coalesce, l, d) if matches!(&**l, Expr::Index(o, Some(_)) if self.this_int_list(o).is_some()) =>
            {
                let Expr::Index(o, Some(k)) = &**l else {
                    return None;
                };
                let list = self.this_int_list(o)?;
                let (Some(index), Some(default)) = (
                    self.worker_int(line, k, "array key"),
                    self.worker_int(line, d, "`??` default"),
                ) else {
                    return Some(None);
                };
                Some(Some((
                    E::Worker(Box::new(WorkerE::IntListAt {
                        list,
                        index: Box::new(index),
                        default: Some(Box::new(default)),
                    })),
                    Ty::Int,
                )))
            }
            Expr::Index(o, Some(k)) if self.this_int_list(o).is_some() => {
                let list = self.this_int_list(o)?;
                let Some(index) = self.worker_int(line, k, "array key") else {
                    return Some(None);
                };
                Some(Some((
                    E::Worker(Box::new(WorkerE::IntListAt {
                        list,
                        index: Box::new(index),
                        default: None,
                    })),
                    Ty::Int,
                )))
            }
            // A job's `$this->attempts()`: the attempt laravel-rust's worker runs.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.ctx.mode == super::Mode::Job
                && php::is_this(object)
                && method == "attempts"
                && args.is_empty() =>
            {
                self.worker.attempt = true;
                Some(Some((E::Worker(Box::new(WorkerE::Attempts)), Ty::Int)))
            }
            _ => None,
        }
    }

    /// Whether the body's file declares `strict_types=1`.
    pub(super) fn strict_types(&self) -> bool {
        self.ctx
            .app
            .and_then(|a| a.facts.parse(&self.ctx.file))
            .is_some_and(|f| f.strict_types)
    }

    /// `$this->m()` where the class's `m()` returns a literal list of integers (a job's
    /// `backoff()`): the list.
    fn this_int_list(&self, e: &Expr) -> Option<Vec<i64>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        if !php::is_this(object) || !args.is_empty() {
            return None;
        }
        let class = self.ctx.class.as_deref()?;
        let (_, parsed) = self.ctx.app?.facts.class(class)?;
        let m = parsed.class(class)?.method(method)?.clone();
        let [Stmt::Return(_, Some(Expr::Array(items)))] = m.body.as_slice() else {
            return None;
        };
        items
            .iter()
            .map(|i| match (&i.key, &i.value, i.spread) {
                (None, Expr::Int(n), false) => Some(*n),
                _ => None,
            })
            .collect()
    }

    /// `File::method(..)` / `$files->method(..)`.
    fn fs_call(&mut self, line: u32, method: &str, args: &[php::Arg]) -> Option<(E, Ty)> {
        let Some((op, arity, kind, fallible)) = fs_method(method) else {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("File::{method}()"),
                "this Filesystem method isn't translated yet".to_owned(),
            );
            return None;
        };
        let args = self.fs_args(line, args, arity)?;
        Some((
            E::Worker(Box::new(WorkerE::Fs { op, args, fallible })),
            result_ty(kind),
        ))
    }

    /// A statement this module translates, or `None` to leave it to the other rules.
    pub(super) fn worker_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let line = s.line();
        match s {
            Stmt::Foreach {
                subject,
                key: None,
                value: Expr::Var(var),
                body,
                ..
            } => {
                // Only a list this module makes (the `File` facade's, or a variable holding one).
                let list = match subject {
                    Expr::StaticCall { class, .. } => is_file_facade(class),
                    Expr::MethodCall { object, .. } => {
                        matches!(&**object, Expr::Var(v) if self.injected_vars.get(v).is_some_and(|c| c == FILESYSTEM))
                    }
                    Expr::Var(v) => {
                        matches!(self.vars.get(v), Some(Ty::Obj(c, _)) if c == PATHS || c == FILES)
                    }
                    _ => false,
                };
                if !list {
                    return None;
                }
                let (iter, ty) = self.expr(line, subject).unwrap_or((E::Null, Ty::Null));
                let item = match &ty {
                    Ty::Obj(c, _) if c == PATHS => Ty::Str,
                    Ty::Obj(c, _) if c == FILES => {
                        Ty::Obj(FILE_INFO.to_owned(), super::ObjTy::FileInfo)
                    }
                    Ty::Null => return Some(None),
                    _ => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "foreach over a file system value that isn't a list",
                            format!("a `{ty:?}` value"),
                        );
                        return Some(None);
                    }
                };
                let saved = self.vars.clone();
                self.vars.insert(var.clone(), item);
                self.worker.loops += 1;
                let b = self.block(body);
                self.worker.loops -= 1;
                self.vars = saved;
                let Some(b) = b else {
                    return Some(None);
                };
                // The list is a `Vec` of the items: a plain `for` over it.
                Some(Some(vec![S::ForEach {
                    var: var.clone(),
                    iter,
                    body: b,
                }]))
            }
            // `$n++`, `--$n`, `$n += $k`, `$n -= $k` on an integer variable, `$s .= $t` on text.
            Stmt::Expr(_, Expr::Unary(op, x))
                if matches!(
                    op,
                    UnOp::PostInc | UnOp::PreInc | UnOp::PostDec | UnOp::PreDec
                ) && matches!(&**x, Expr::Var(v) if self.vars.get(v) == Some(&Ty::Int)) =>
            {
                let Expr::Var(v) = &**x else {
                    return None;
                };
                let bin = if matches!(op, UnOp::PostInc | UnOp::PreInc) {
                    BinOp::Add
                } else {
                    BinOp::Sub
                };
                Some(Some(vec![S::Assign {
                    name: v.clone(),
                    value: E::Binary(
                        bin,
                        Box::new(E::Var(v.clone(), Ty::Int)),
                        Box::new(E::Int(1)),
                        Ty::Int,
                    ),
                }]))
            }
            Stmt::Expr(
                _,
                Expr::Assign {
                    op: op @ (php::AssignOp::Add | php::AssignOp::Sub | php::AssignOp::Concat),
                    target,
                    value,
                },
            ) if matches!(&**target, Expr::Var(v) if matches!(
                (op, self.vars.get(v)),
                (php::AssignOp::Add | php::AssignOp::Sub, Some(Ty::Int)) | (php::AssignOp::Concat, Some(Ty::Str))
            )) =>
            {
                let Expr::Var(v) = &**target else {
                    return None;
                };
                let value = if *op == php::AssignOp::Concat {
                    let Some(t) = self.worker_text(line, value, "`.=` operand") else {
                        return Some(None);
                    };
                    E::Format(vec![E::Var(v.clone(), Ty::Str), t])
                } else {
                    let Some(n) = self.worker_int(line, value, "`+=` / `-=` operand") else {
                        return Some(None);
                    };
                    let bin = if *op == php::AssignOp::Add {
                        BinOp::Add
                    } else {
                        BinOp::Sub
                    };
                    E::Binary(
                        bin,
                        Box::new(E::Var(v.clone(), Ty::Int)),
                        Box::new(n),
                        Ty::Int,
                    )
                };
                Some(Some(vec![S::Assign {
                    name: v.clone(),
                    value,
                }]))
            }
            Stmt::Continue(_) if self.worker.loops > 0 => {
                Some(Some(vec![S::Worker(Box::new(WorkerS::Continue))]))
            }
            Stmt::Break(_) if self.worker.loops > 0 => {
                Some(Some(vec![S::Worker(Box::new(WorkerS::Break))]))
            }
            Stmt::Expr(_, e) => self.worker_effect(line, e),
            _ => None,
        }
    }

    fn worker_effect(&mut self, line: u32, e: &Expr) -> Option<Option<Vec<S>>> {
        let one = |w: WorkerS| Some(Some(vec![S::Worker(Box::new(w))]));
        match e {
            // `$this->info('..')`, `$this->line('..', 'comment')`.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.ctx.mode == super::Mode::Command
                && php::is_this(object)
                && output_style(method).is_some() =>
            {
                let mut style = output_style(method)?.map(str::to_owned);
                let text = match Expr::positional(args, 0) {
                    Some(a) => a,
                    None => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            &format!("$this->{method}() without text"),
                            String::new(),
                        );
                        return Some(None);
                    }
                };
                if method == "line" {
                    match Expr::positional(args, 1) {
                        None | Some(Expr::Null) => {}
                        Some(Expr::Str(s)) => style = Some(s.clone()),
                        Some(_) => {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "$this->line() with a computed style",
                                String::new(),
                            );
                            return Some(None);
                        }
                    }
                }
                let max = if method == "line" { 2 } else { 1 };
                if args.len() > max || args.iter().any(|a| a.name.is_some() || a.spread) {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("$this->{method}() with a verbosity or named arguments"),
                        String::new(),
                    );
                    return Some(None);
                }
                let text = match self.worker_text(line, text, "command output") {
                    Some(t) => t,
                    None => return Some(None),
                };
                one(WorkerS::Line { style, text })
            }
            // `$this->newLine(2)`.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.ctx.mode == super::Mode::Command
                && php::is_this(object)
                && method == "newLine" =>
            {
                let count = match Expr::positional(args, 0) {
                    None => E::Int(1),
                    Some(a) => match self.worker_int(line, a, "newLine() count") {
                        Some(v) => v,
                        None => return Some(None),
                    },
                };
                one(WorkerS::NewLine(count))
            }
            // `$this->table($headers, $rows)`.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.ctx.mode == super::Mode::Command
                && php::is_this(object)
                && method == "table" =>
            {
                let (Some(Expr::Array(items)), Some(rows), 2) = (
                    Expr::positional(args, 0),
                    Expr::positional(args, 1),
                    args.len(),
                ) else {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "$this->table() with computed headers, a style or column styles",
                        String::new(),
                    );
                    return Some(None);
                };
                let mut headers = Vec::new();
                for i in items {
                    if i.key.is_some() || i.spread {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "table header with a key",
                            String::new(),
                        );
                        return Some(None);
                    }
                    match self.worker_text(line, &i.value, "table header") {
                        Some(h) => headers.push(h),
                        None => return Some(None),
                    }
                }
                let (rows, ty) = match self.expr(line, rows) {
                    Some(x) => x,
                    None => return Some(None),
                };
                if ty != Ty::Json {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "table rows that aren't an array",
                        format!("a `{ty:?}` value"),
                    );
                    return Some(None);
                }
                one(WorkerS::Table { headers, rows })
            }
            // `$this->call('name', [..])` / `$this->callSilently('name', [..])`.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.ctx.mode == super::Mode::Command
                && php::is_this(object)
                && matches!(method.as_str(), "call" | "callSilently" | "callSilent") =>
            {
                let Some(Expr::Str(name)) = Expr::positional(args, 0) else {
                    self.gap(
                        line,
                        GapClass::Dynamic,
                        "call of a command named at run time",
                        String::new(),
                    );
                    return Some(None);
                };
                let mut pairs = Vec::new();
                match Expr::positional(args, 1) {
                    None => {}
                    Some(Expr::Array(items)) => {
                        for i in items {
                            let Some(Expr::Str(k)) = &i.key else {
                                self.gap(
                                    line,
                                    GapClass::NotYet,
                                    "command arguments without a literal name",
                                    String::new(),
                                );
                                return Some(None);
                            };
                            let (v, ty) = match self.expr(line, &i.value) {
                                Some(x) => x,
                                None => return Some(None),
                            };
                            let v = match ty {
                                Ty::Str | Ty::Bool => v,
                                Ty::Int => E::ToText(Box::new(v)),
                                _ => {
                                    self.gap(
                                        line,
                                        GapClass::NotYet,
                                        "command argument that isn't text, a number or a flag",
                                        format!("`{k}`"),
                                    );
                                    return Some(None);
                                }
                            };
                            pairs.push((k.clone(), v));
                        }
                    }
                    Some(_) => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "command arguments that aren't a literal array",
                            String::new(),
                        );
                        return Some(None);
                    }
                }
                one(WorkerS::CallCommand {
                    name: name.clone(),
                    args: pairs,
                    silent: method != "call",
                    line,
                    target: None,
                })
            }
            // `$bar = $this->output->createProgressBar($max)`.
            Expr::Assign {
                op: php::AssignOp::Assign,
                target,
                value,
            } if self.ctx.mode == super::Mode::Command
                && matches!(&**target, Expr::Var(_))
                && matches!(&**value, Expr::MethodCall { object, method, .. } if Self::is_this_output(object) && method == "createProgressBar") =>
            {
                let (Expr::Var(var), Expr::MethodCall { args, .. }) = (&**target, &**value) else {
                    return None;
                };
                if self.vars.contains_key(var) {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "variable that changes type",
                        format!("`${var}`"),
                    );
                    return Some(None);
                }
                let max = match Expr::positional(args, 0) {
                    None => E::Int(0),
                    Some(a) => match self.worker_int(line, a, "progress bar maximum") {
                        Some(v) => v,
                        None => return Some(None),
                    },
                };
                self.vars.insert(
                    var.clone(),
                    Ty::Obj(PROGRESS_BAR.to_owned(), super::ObjTy::ProgressBar),
                );
                one(WorkerS::ProgressNew {
                    var: names::ident(var),
                    max,
                })
            }
            // `$bar->advance()`, `$bar->finish()`, `$bar->start()`.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.var_of(object, PROGRESS_BAR).is_some() => {
                let var = names::ident(&self.var_of(object, PROGRESS_BAR)?);
                match method.as_str() {
                    "advance" => {
                        let step = match Expr::positional(args, 0) {
                            None => E::Int(1),
                            Some(a) => match self.worker_int(line, a, "progress step") {
                                Some(v) => v,
                                None => return Some(None),
                            },
                        };
                        one(WorkerS::ProgressAdvance { var, step })
                    }
                    "finish" if args.is_empty() => one(WorkerS::ProgressFinish { var }),
                    "start" if args.len() <= 1 => {
                        let max = match Expr::positional(args, 0) {
                            None | Some(Expr::Null) => None,
                            Some(a) => match self.worker_int(line, a, "progress bar maximum") {
                                Some(v) => Some(v),
                                None => return Some(None),
                            },
                        };
                        one(WorkerS::ProgressStart { var, max })
                    }
                    other => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "progress bar method",
                            format!("`->{other}()`"),
                        );
                        Some(None)
                    }
                }
            }
            // `File::ensureDirectoryExists($dir);`, `File::copy($a, $b);`.
            Expr::StaticCall {
                class,
                method,
                args,
            } if is_file_facade(class) => self.fs_effect(line, method, args),
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if matches!(&**object, Expr::Var(v) if self.injected_vars.get(v).is_some_and(|c| c == FILESYSTEM)) => {
                self.fs_effect(line, method, args)
            }
            _ => None,
        }
    }

    /// A file system call run for its effect.
    fn fs_effect(&mut self, line: u32, method: &str, args: &[php::Arg]) -> Option<Option<Vec<S>>> {
        let Some((v, _)) = self.fs_call(line, method, args) else {
            return Some(None);
        };
        let E::Worker(w) = v else {
            return Some(None);
        };
        let WorkerE::Fs { op, args, .. } = *w else {
            return Some(None);
        };
        Some(Some(vec![S::Worker(Box::new(WorkerS::Fs { op, args }))]))
    }
}
