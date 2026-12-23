//! Blade views into MiniJinja templates, by rules.
//!
//! laravel-rust 0.1.4 renders views with MiniJinja (`laravel-rust-http` `src/view/jinja.rs`):
//! `resources/views/<name>.html`, read at run time. Its escaping matches Blade's `e()`
//! (`htmlspecialchars` with `&#039;`, `laravel-rust-core` `src/html.rs`), but MiniJinja prints
//! values its own way (`true`, `1.0`) and has its own truthiness ("0" is true). So every echo goes
//! through the generated `php` filter, which prints like PHP's `echo`; every condition through
//! `php_truthy`; `@json` through `php_json` (`json_encode` with Blade's flags). The filters are
//! generated in `src/views.rs` and registered in `src/app.rs`.
//!
//! Blade's whitespace is kept: a directive compiles to `<?php ... ?>` and PHP drops the newline
//! right after `?>`, so the converter drops it too; an echo keeps its newline.
//!
//! Translations (`__()`, `trans()`, `trans_choice()`, `@lang`, `@choice`) and the locale
//! (`app()->getLocale()`) call the functions `src/lang/mod.rs` registers (`php_trans`,
//! `php_trans_choice`, `php_locale`), which read the request's locale from the view data the
//! handler passes (`cognate::locale`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::php::{self, BinOp, Expr, Stmt, UnOp};
use crate::report::GapClass;

/// A converted view.
#[derive(Debug, Clone, Default)]
pub struct Converted {
    pub template: String,
    pub gaps: Vec<BladeGap>,
    /// Views it includes or extends (dot names).
    pub views: Vec<String>,
    /// `$var->relation` reads: (variable, property), so the handler can load relations first.
    pub reads: BTreeSet<(String, String)>,
    /// Every property name it reads on any value (`->name`, `?->name`) and every literal key it
    /// indexes with (`['name']`): a model the handler passes that leaves out a column of one of
    /// these names fails closed (`T::view_reads_left_out`).
    pub props: BTreeSet<String>,
    /// What each `<`, `<=`, `>` and `>=` compares, a side each ([`leaves`]).
    pub compares: BTreeSet<Compared>,
    /// It translates or reads the locale: the handler passes the request's locale.
    pub uses_locale: bool,
    /// The model method calls it makes (generators v0.12): numbers in the app's call registry
    /// ([`ViewCall`]), each read from the view data key `cognate::call::<n>`.
    pub calls: Vec<usize>,
    /// The variables this view sets for the views it includes (`@php` assignments, `@foreach`
    /// variables, `@include` data keys): a call on one of them in an included view isn't on the
    /// handler's value.
    pub sets: BTreeSet<String>,
    /// It calls `@vite` (generators v0.12): the page renders through `crate::views::render`, which
    /// raises Laravel's Vite exceptions as PHP does.
    pub uses_vite: bool,
    /// Where it reads what PHP flashed for this request: `old()` becomes laravel-rust's own
    /// `old()`, which can't see PHP's flash, so a page that shows it fails closed when PHP's flash
    /// was there (`flash.rs`). (line, what)
    pub flash: Vec<(u32, String)>,
}

/// A model method a view calls on one of the handler's values (`{{ $note->summary('x') }}`):
/// the handler computes it and passes the result as view data `cognate::call::<n>` (generators
/// v0.12). The receiver is a variable of the view's data, the arguments are literals.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewCall {
    pub var: String,
    pub method: String,
    pub args: Vec<php::Arg>,
}

/// The two sides of a comparison, by [`leaves`].
pub type Compared = (BTreeSet<String>, BTreeSet<String>);

/// The values an expression can be, by name: `$x` a variable, `x` a property or a literal key, `?`
/// anything else; nothing for `null`.
fn leaves(e: &Expr) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    match e {
        Expr::Null => {}
        Expr::Var(v) => {
            out.insert(format!("${v}"));
        }
        Expr::Prop { name, .. } => {
            out.insert(name.clone());
        }
        Expr::Index(_, Some(key)) if matches!(&**key, Expr::Str(_)) => {
            if let Expr::Str(k) = &**key {
                out.insert(k.clone());
            }
        }
        Expr::Binary(BinOp::Coalesce, l, r) => {
            out.extend(leaves(l));
            out.extend(leaves(r));
        }
        Expr::Ternary {
            cond,
            then,
            otherwise,
        } => {
            out.extend(leaves(then.as_deref().unwrap_or(cond)));
            out.extend(leaves(otherwise));
        }
        _ => {
            out.insert("?".to_owned());
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct BladeGap {
    pub line: u32,
    pub class: GapClass,
    pub construct: String,
    pub evidence: String,
}

/// Blade's built-in directives (Illuminate\View\Compilers\Concerns), the names Blade compiles.
const DIRECTIVES: &[&str] = &[
    "if",
    "elseif",
    "else",
    "endif",
    "unless",
    "endunless",
    "isset",
    "endisset",
    "empty",
    "endempty",
    "foreach",
    "endforeach",
    "forelse",
    "endforelse",
    "for",
    "endfor",
    "while",
    "endwhile",
    "continue",
    "break",
    "switch",
    "case",
    "default",
    "endswitch",
    "php",
    "endphp",
    "csrf",
    "method",
    "json",
    "js",
    "include",
    "includeIf",
    "includeWhen",
    "includeUnless",
    "includeFirst",
    "each",
    "extends",
    "extendsFirst",
    "section",
    "endsection",
    "show",
    "stop",
    "overwrite",
    "append",
    "yield",
    "parent",
    "hasSection",
    "sectionMissing",
    "push",
    "endpush",
    "pushIf",
    "endPushIf",
    "pushOnce",
    "endPushOnce",
    "prepend",
    "endprepend",
    "prependOnce",
    "endPrependOnce",
    "stack",
    "once",
    "endonce",
    "props",
    "aware",
    "component",
    "endcomponent",
    "slot",
    "endslot",
    "componentFirst",
    "auth",
    "endauth",
    "guest",
    "endguest",
    "env",
    "endenv",
    "production",
    "endproduction",
    "can",
    "endcan",
    "cannot",
    "endcannot",
    "canany",
    "endcanany",
    "error",
    "enderror",
    "lang",
    "choice",
    "inject",
    "vite",
    "viteReactRefresh",
    "verbatim",
    "endverbatim",
    "dd",
    "dump",
    "checked",
    "selected",
    "disabled",
    "readonly",
    "required",
    "class",
    "style",
    "session",
    "endsession",
    "context",
    "endcontext",
    "use",
    "fragment",
    "endfragment",
    "livewire",
    "livewireStyles",
    "livewireScripts",
    "livewireScriptConfig",
    "filamentStyles",
    "filamentScripts",
    "persist",
    "endpersist",
    "teleport",
    "endteleport",
    "entangle",
    "this",
    "unset",
    "endunset",
    "bool",
];

pub fn is_directive(name: &str) -> bool {
    DIRECTIVES.contains(&name)
}

/// Converts a Blade template.
pub fn convert(source: &str) -> Converted {
    convert_with(source, Mode::default(), &BTreeMap::new())
}

/// Converts a Blade template of an app whose named routes are `routes` (name -> URI), for
/// `route('name')`.
pub fn convert_in_app(source: &str, routes: &BTreeMap<String, String>) -> Converted {
    convert_with(source, Mode::default(), routes)
}

/// [`convert_in_app`], with model method calls on the handler's values (generators v0.12): each
/// call the template makes is added to `calls`, the app's registry, and read by its number.
pub fn convert_with_calls(
    source: &str,
    routes: &BTreeMap<String, String>,
    calls: &mut Vec<ViewCall>,
) -> Converted {
    convert_full(source, Mode::default(), routes, Some(calls))
}

/// Converts one of Laravel's error views (`errors::404`, the app's
/// `resources/views/errors/*.blade.php`, the views they extend), which PHP renders with
/// `['errors' => new ViewErrorBag, 'exception' => $e]` (Laravel 13.45
/// `Illuminate/Foundation/Exceptions/Handler.php:1044-1047`). The page passes the exception as
/// data, so `$exception->getMessage()` reads `exception.message` and
/// `$exception->getStatusCode()` reads `exception.status`. Without language files (`lang` false)
/// `__($key)` with one argument answers its key, as Laravel's translator does when no line
/// matches (`Translator::get`: `$this->makeReplacements($line ?: $key, $replace)`).
pub fn convert_error_view(source: &str, lang: bool) -> Converted {
    convert_with(
        source,
        Mode {
            error_view: true,
            no_lang: !lang,
        },
        &BTreeMap::new(),
    )
}

/// What a converted template may read beyond the handler's data.
#[derive(Debug, Clone, Copy, Default)]
struct Mode {
    /// An error view: `$exception` is the exception PHP passes.
    error_view: bool,
    /// The app has no language files: `__($key)` is `$key`.
    no_lang: bool,
}

fn convert_with(source: &str, mode: Mode, routes: &BTreeMap<String, String>) -> Converted {
    convert_full(source, mode, routes, None)
}

fn convert_full(
    source: &str,
    mode: Mode,
    routes: &BTreeMap<String, String>,
    calls: Option<&mut Vec<ViewCall>>,
) -> Converted {
    let source = source.replace("\r\n", "\n");
    let mut c = Conv {
        src: &source,
        pos: 0,
        out: String::new(),
        result: Converted::default(),
        stack: Vec::new(),
        loop_vars: Vec::new(),
        mode,
        routes,
        calls,
        own_calls: BTreeMap::new(),
        php_vars: BTreeSet::new(),
        extends: false,
        php_line: None,
    };
    c.run();
    let mut result = c.result;
    result.template = c.out;
    result
}

struct Conv<'s> {
    src: &'s str,
    pos: usize,
    out: String,
    result: Converted,
    /// Open blocks: the directive that opened them.
    stack: Vec<&'static str>,
    /// `@foreach` variables in scope (for `$loop`).
    loop_vars: Vec<String>,
    mode: Mode,
    /// The app's named routes: name -> URI.
    routes: &'s BTreeMap<String, String>,
    /// The app's registry of model method calls in views; `None`: a method call is a gap.
    calls: Option<&'s mut Vec<ViewCall>>,
    /// This view's calls: the call's text -> its number in the registry.
    own_calls: BTreeMap<String, usize>,
    /// Variables an `@php` assignment sets.
    php_vars: BTreeSet<String>,
    /// The view extends a layout.
    extends: bool,
    /// The line of the first `@php` assignment.
    php_line: Option<u32>,
}

impl Conv<'_> {
    fn line(&self) -> u32 {
        self.src[..self.pos].matches('\n').count() as u32 + 1
    }

    fn gap(&mut self, class: GapClass, construct: &str, evidence: impl Into<String>) {
        let line = self.line();
        self.result.gaps.push(BladeGap {
            line,
            class,
            construct: construct.to_owned(),
            evidence: evidence.into(),
        });
    }

    fn rest(&self) -> &str {
        &self.src[self.pos..]
    }

    fn run(&mut self) {
        while self.pos < self.src.len() {
            let rest = self.rest();
            if rest.starts_with("{{--") {
                match rest.find("--}}") {
                    Some(end) => self.pos += end + 4,
                    None => {
                        self.gap(
                            GapClass::NotYet,
                            "unclosed Blade comment",
                            "`{{--` without `--}}`",
                        );
                        self.pos = self.src.len();
                    }
                }
            } else if rest.starts_with("@{{") {
                self.out.push_str("{{ \"{{\" }}");
                self.pos += 3;
            } else if rest.starts_with("{!!") {
                let Some(end) = rest.find("!!}") else {
                    self.gap(GapClass::NotYet, "unclosed `{!!`", "");
                    self.pos = self.src.len();
                    continue;
                };
                let inner = rest[3..end].trim().to_owned();
                self.pos += end + 3;
                match self.expr_source(&inner) {
                    Some(j) => self.out.push_str(&format!("{{{{ ({j})|php|safe }}}}")),
                    None => self.out.push_str("{{ \"\" }}"),
                }
            } else if rest.starts_with("{{") {
                let Some(end) = find_echo_end(rest) else {
                    self.gap(GapClass::NotYet, "unclosed `{{`", "");
                    self.pos = self.src.len();
                    continue;
                };
                let inner = rest[2..end].trim().to_owned();
                self.pos += end + 2;
                let echo = self.parse_expr(&inner).and_then(|e| match js_from_arg(&e) {
                    // `e()` prints an `Htmlable` as its `toHtml()`, unescaped.
                    Some(arg) => Some(format!("{{{{ ({})|php_js|safe }}}}", self.jinja(arg)?)),
                    None => Some(format!("{{{{ ({})|php }}}}", self.jinja(&e)?)),
                });
                self.out.push_str(echo.as_deref().unwrap_or("{{ \"\" }}"));
            } else if rest.starts_with("@@") {
                self.out.push('@');
                self.pos += 2;
            } else if rest.starts_with('@') && self.directive_here() {
                self.directive();
            } else if rest.starts_with("<x-") || rest.starts_with("<x:") {
                let tag: String = rest[1..]
                    .chars()
                    .take_while(|c| !c.is_whitespace() && *c != '>' && *c != '/')
                    .collect();
                self.gap(
                    GapClass::NotYet,
                    "Blade component tag",
                    format!("`<{tag}>`: Blade components aren't converted yet"),
                );
                self.out.push('<');
                self.pos += 1;
            } else if rest.starts_with("{%") || rest.starts_with("{#") {
                // Jinja syntax in the page's text: print it as text.
                let two = &rest[..2];
                self.out.push_str(&format!("{{{{ \"{two}\" }}}}"));
                self.pos += 2;
            } else {
                let c = rest.chars().next().unwrap_or_default();
                self.out.push(c);
                self.pos += c.len_utf8();
            }
        }
        if let Some(open) = self.stack.last() {
            let open = *open;
            self.gap(
                GapClass::NotYet,
                "unclosed Blade block",
                format!("`@{open}` isn't closed"),
            );
        }
        if self.extends
            && let Some(line) = self.php_line
        {
            self.result.gaps.push(BladeGap {
                line,
                class: GapClass::NotYet,
                construct: "@php in a view that extends a layout".to_owned(),
                evidence: "Blade makes the variable available to the layout. In the generated template, the assignment belongs to the child view and the layout cannot see it.".to_owned(),
            });
        }
        self.result.sets.extend(self.php_vars.iter().cloned());
    }

    /// `@name` here is a directive: Blade's `\B@(\w+)`, a known name.
    fn directive_here(&self) -> bool {
        let before = self.src[..self.pos].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            return false;
        }
        let name: String = self.rest()[1..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        is_directive(&name)
    }

    fn directive(&mut self) {
        let rest = self.rest();
        let name: String = rest[1..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        // `@php ... @endphp`: Blade stores every `@php(.*?)@endphp` before it compiles anything
        // else (Laravel 13 `View/Compilers/BladeCompiler.php:430-435`, `storePhpBlocks`), so an
        // `@php` with an `@endphp` after it is a block even when parentheses follow it.
        if name == "php"
            && let Some(end) = rest[4..].find("@endphp")
        {
            let code = rest[4..4 + end].to_owned();
            let converted = self.php_code(&code, true);
            self.pos += 4 + end + "@endphp".len();
            self.out.push_str(&converted);
            // `<?php ... ?>`: PHP drops the newline right after `?>`.
            if self.rest().starts_with('\n') {
                self.pos += 1;
            }
            return;
        }
        let mut end = 1 + name.len();
        // Blade allows spaces before the parenthesis.
        let after = &rest[end..];
        let spaces = after.len() - after.trim_start_matches([' ', '\t']).len();
        let mut args: Option<String> = None;
        if after[spaces..].starts_with('(')
            && let Some(close) = balanced(&after[spaces..])
        {
            args = Some(after[spaces + 1..spaces + close].to_owned());
            end += spaces + close + 1;
        }
        self.pos += end;
        let converted = self.compile(&name, args.as_deref());
        self.out.push_str(&converted);
        // PHP drops the newline right after `?>`. `@extends` compiles to nothing in place (its
        // `make()` goes to the footer: Laravel 13.45 `View/Compilers/Concerns/CompilesLayouts.php`
        // `compileExtends`, 20-29), so its newline stays.
        if self.rest().starts_with('\n') && name != "extends" {
            self.pos += 1;
        }
    }

    fn compile(&mut self, name: &str, args: Option<&str>) -> String {
        let a = args.unwrap_or("").trim().to_owned();
        match name {
            "if" | "elseif" => {
                if name == "if" {
                    self.stack.push("if");
                }
                let kw = if name == "if" { "if" } else { "elif" };
                match self.cond_source(&a) {
                    Some(c) => format!("{{% {kw} {c} %}}"),
                    None => format!("{{% {kw} false %}}"),
                }
            }
            "unless" => {
                self.stack.push("unless");
                match self.cond_source(&a) {
                    Some(c) => format!("{{% if not ({c}) %}}"),
                    None => "{% if false %}".to_owned(),
                }
            }
            "isset" => {
                self.stack.push("isset");
                match self.parse_expr(&a).and_then(|e| self.isset(&e)) {
                    Some(c) => format!("{{% if {c} %}}"),
                    None => "{% if false %}".to_owned(),
                }
            }
            "empty" if args.is_some() => {
                self.stack.push("empty");
                match self
                    .parse_expr(&a)
                    .and_then(|e| self.isset(&e).zip(self.jinja(&e)))
                {
                    Some((set, v)) => format!("{{% if not ({set}) or not ({v})|php_truthy %}}"),
                    None => "{% if false %}".to_owned(),
                }
            }
            "else" => "{% else %}".to_owned(),
            "empty" => {
                // `@empty` inside `@forelse`.
                "{% else %}".to_owned()
            }
            "endif" | "endunless" | "endisset" | "endempty" => {
                self.stack.pop();
                "{% endif %}".to_owned()
            }
            "foreach" | "forelse" => {
                self.stack.push(if name == "foreach" {
                    "foreach"
                } else {
                    "forelse"
                });
                self.foreach(&a)
            }
            "endforeach" | "endforelse" => {
                self.stack.pop();
                self.loop_vars.pop();
                "{% endfor %}".to_owned()
            }
            "csrf" => "{{ csrf_field() }}".to_owned(),
            // `@php($x = ..)`: `<?php ($x = ..); ?>`; `@php` alone (no `@endphp` after it) is
            // printed as it is (Laravel 13 `CompilesRawPhp::compilePhp`).
            "php" => match args {
                Some(code) => self.php_code(code, false),
                None => "@php".to_owned(),
            },
            "method" => match self.parse_expr(&a) {
                Some(Expr::Str(m)) => format!(
                    "<input type=\"hidden\" name=\"_method\" value=\"{}\">",
                    crate::health::php_escape(&m)
                ),
                _ => {
                    self.gap(
                        GapClass::NotYet,
                        "@method with a computed method",
                        a.clone(),
                    );
                    String::new()
                }
            },
            "json" => match self.expr_source(&a) {
                Some(j) => format!("{{{{ ({j})|php_json|safe }}}}"),
                None => String::new(),
            },
            // `Js::from($x)->toHtml()`, unescaped: a string in single quotes, other values as
            // JavaScript (`php_js`).
            "js" => match self.expr_source(&a) {
                Some(j) => format!("{{{{ ({j})|php_js|safe }}}}"),
                None => String::new(),
            },
            "include" => self.include(&a),
            "extends" => match self.parse_expr(&a) {
                Some(Expr::Str(v)) => {
                    self.extends = true;
                    self.result.views.push(v.clone());
                    format!("{{% extends {} %}}", jinja_str(&view_file(&v)))
                }
                _ => {
                    self.gap(GapClass::NotYet, "@extends with a computed view", a.clone());
                    String::new()
                }
            },
            "section" => {
                let mut items = split_args(&a);
                let Some(Expr::Str(block)) = items.first().and_then(|s| self.parse_expr(s)) else {
                    self.gap(GapClass::NotYet, "@section with a computed name", a.clone());
                    return String::new();
                };
                if items.len() == 2 {
                    let value = items.remove(1);
                    return match self.expr_source(&value) {
                        Some(j) => {
                            format!("{{% block {block} %}}{{{{ ({j})|php }}}}{{% endblock %}}")
                        }
                        None => String::new(),
                    };
                }
                self.stack.push("section");
                format!("{{% block {block} %}}")
            }
            "endsection" | "stop" | "show" => {
                self.stack.pop();
                "{% endblock %}".to_owned()
            }
            "yield" => match self.parse_expr(&a) {
                Some(Expr::Str(block)) => format!("{{% block {block} %}}{{% endblock %}}"),
                _ => {
                    self.gap(
                        GapClass::NotYet,
                        "@yield with a default or a computed name",
                        a.clone(),
                    );
                    String::new()
                }
            },
            // Laravel's `Vite::__invoke` (`src/views.rs` `php_vite`), not laravel-rust's `vite()`.
            "vite" => match self.expr_source(&a) {
                Some(j) => {
                    self.result.uses_vite = true;
                    format!("{{{{ php_vite({j}) }}}}")
                }
                None => String::new(),
            },
            // `@lang('x', [...])` echoes `app('translator')->get(...)` unescaped; `@choice` its
            // `choice(...)` (CompilesTranslations).
            "lang" | "choice" => {
                if args.is_none() || a.starts_with('[') {
                    self.gap(
                        GapClass::NotYet,
                        &format!("@{name} block (`@{name} ... @end{name}`)"),
                        "only the inline form `@lang('key', [...])` is converted",
                    );
                    return String::new();
                }
                let function = if name == "lang" { "__" } else { "trans_choice" };
                match self.expr_source(&format!("{function}({a})")) {
                    Some(j) => format!("{{{{ ({j})|php|safe }}}}"),
                    None => String::new(),
                }
            }
            "livewire"
            | "livewireStyles"
            | "livewireScripts"
            | "livewireScriptConfig"
            | "persist"
            | "endpersist"
            | "teleport"
            | "endteleport"
            | "entangle"
            | "this" => {
                self.gap(
                    GapClass::ThirdParty,
                    &format!("@{name}"),
                    "The bridge cannot embed output from `livewire/livewire` in a generated view.",
                );
                String::new()
            }
            "filamentStyles" | "filamentScripts" => {
                self.gap(
                    GapClass::ThirdParty,
                    &format!("@{name}"),
                    "The bridge cannot embed output from `filament/filament` in a generated view.",
                );
                String::new()
            }
            other => {
                self.gap(
                    GapClass::NotYet,
                    &format!("@{other}"),
                    "The generator does not yet support this Blade directive.",
                );
                String::new()
            }
        }
    }

    /// `$var->method(..literals)` on a value of the handler's data (generators v0.12, decision 5):
    /// `cognate_call(n)`, the value the handler computed for call `n` of the app's registry.
    /// Not on a loop variable or a variable the view sets, not with computed arguments.
    fn view_call(
        &mut self,
        object: &Expr,
        method: &str,
        args: &[php::Arg],
        described: &str,
    ) -> Option<String> {
        let why = match object {
            _ if self.calls.is_none() => {
                Some("method call in a view: the view gets the handler's data as values")
            }
            Expr::Var(v) if self.loop_vars.contains(v) || v == "loop" => {
                Some("method call on a loop variable in a view")
            }
            Expr::Var(v) if self.php_vars.contains(v) => {
                Some("method call on a variable the view's `@php` sets")
            }
            Expr::Var(v) if JINJA_RESERVED.contains(&v.as_str()) || v == "this" => {
                Some("method call on a variable whose name is reserved in the generated template")
            }
            Expr::Var(_) => args
                .iter()
                .any(|a| a.name.is_some() || a.spread || !is_literal(&a.value))
                .then_some("method call in a view with arguments that aren't literals"),
            _ => Some("method call in a view on something other than a variable of its data"),
        };
        if let Some(why) = why {
            self.gap(GapClass::NotYet, described, why);
            return None;
        }
        let (Expr::Var(var), Some(registry)) = (object, self.calls.as_deref_mut()) else {
            return None;
        };
        let call = ViewCall {
            var: var.clone(),
            method: method.to_owned(),
            args: args.to_vec(),
        };
        let key = format!("{var}->{method}({args:?})");
        let n = match self.own_calls.get(&key) {
            Some(n) => *n,
            None => {
                registry.push(call);
                let n = registry.len() - 1;
                self.own_calls.insert(key, n);
                self.result.calls.push(n);
                n
            }
        };
        Some(format!("cognate_call({n})"))
    }

    /// `@php(..)` (`inline`: Blade's `<?php (..); ?>`) or `@php .. @endphp` (`<?php..?>`):
    /// assignments to variables, each `{% set %}` (generators v0.12). Only at the template's top
    /// level (a MiniJinja `set` inside a block or a loop is that block's), in a view that doesn't
    /// extend a layout.
    fn php_code(&mut self, code: &str, block: bool) -> String {
        let line = self.line();
        let gap = |t: &mut Self, construct: &str, why: String| {
            t.result.gaps.push(BladeGap {
                line,
                class: GapClass::NotYet,
                construct: construct.to_owned(),
                evidence: why,
            });
            String::new()
        };
        if let Some(open) = self.stack.last() {
            let open = *open;
            return gap(
                self,
                "@php inside a Blade block",
                format!("inside `@{open}`"),
            );
        }
        // `<?php` must be followed by whitespace: `@php($x)..@endphp` doesn't compile in PHP.
        if block && !code.starts_with(char::is_whitespace) {
            return gap(
                self,
                "@php followed by code and an @endphp",
                "Blade compiles it to `<?php(..` (BladeCompiler::storePhpBlocks), which PHP doesn't read as code".to_owned(),
            );
        }
        let source = if block {
            format!("<?php{code}")
        } else {
            format!("<?php {code};")
        };
        let file = php::parse(source.as_bytes());
        if file.parse_errors > 0 || !file.classes.is_empty() || !file.functions.is_empty() {
            return gap(
                self,
                "@php code the parser rejects",
                format!("`{}`", code.trim()),
            );
        }
        let mut out = String::new();
        for s in &file.statements {
            let Stmt::Expr(
                _,
                Expr::Assign {
                    op: php::AssignOp::Assign,
                    target,
                    value,
                },
            ) = s
            else {
                return gap(
                    self,
                    "@php code other than assignments to variables",
                    format!("`{}`", code.trim()),
                );
            };
            let Expr::Var(name) = &**target else {
                return gap(
                    self,
                    "@php assignment to something other than a variable",
                    format!("`{}`", code.trim()),
                );
            };
            if JINJA_RESERVED.contains(&name.as_str())
                || self.loop_vars.contains(name)
                || name == "this"
            {
                return gap(
                    self,
                    "@php assignment to a variable whose name is reserved in this scope",
                    format!("`${name}`"),
                );
            }
            let Some(v) = self.jinja(value) else {
                return String::new();
            };
            let _ = write!(out, "{{% set {name} = {v} %}}");
            self.php_vars.insert(name.clone());
            self.php_line.get_or_insert(line);
        }
        out
    }

    fn foreach(&mut self, a: &str) -> String {
        // `$items as $item` or `$items as $key => $item`.
        let Some((subject, vars)) = a.split_once(" as ") else {
            self.gap(GapClass::NotYet, "@foreach", format!("`{a}`"));
            return "{% for _ in [] %}".to_owned();
        };
        let subject = self.expr_source(subject.trim());
        let vars = vars.trim();
        let (key, value) = match vars.split_once("=>") {
            Some((k, v)) => (Some(k.trim()), v.trim()),
            None => (None, vars),
        };
        let var = |s: &str| s.trim_start_matches('$').to_owned();
        let value = var(value);
        self.loop_vars.push(value.clone());
        self.result.sets.insert(value.clone());
        if let Some(k) = key {
            self.result.sets.insert(var(k));
        }
        let Some(subject) = subject else {
            return "{% for _ in [] %}".to_owned();
        };
        match key {
            // PHP iterates lists and maps alike; `php_items` gives (key, value) pairs for both.
            Some(k) => format!("{{% for {}, {value} in ({subject})|php_items %}}", var(k)),
            None => format!("{{% for {value} in ({subject})|php_values %}}"),
        }
    }

    fn include(&mut self, a: &str) -> String {
        let items = split_args(a);
        let Some(Expr::Str(view)) = items.first().and_then(|s| self.parse_expr(s)) else {
            self.gap(
                GapClass::NotYet,
                "@include with a computed view",
                a.to_owned(),
            );
            return String::new();
        };
        self.result.views.push(view.clone());
        let file = jinja_str(&view_file(&view));
        if items.len() == 1 {
            return format!("{{% include {file} %}}");
        }
        let Some(Expr::Array(entries)) = self.parse_expr(&items[1]) else {
            self.gap(
                GapClass::NotYet,
                "@include with computed data",
                a.to_owned(),
            );
            return String::new();
        };
        let mut sets = Vec::new();
        for e in entries {
            let Some(Expr::Str(k)) = &e.key else {
                self.gap(
                    GapClass::NotYet,
                    "@include with computed data",
                    a.to_owned(),
                );
                return String::new();
            };
            self.result.sets.insert(k.clone());
            match self.jinja(&e.value) {
                Some(v) => sets.push(format!("{k} = {v}")),
                None => return String::new(),
            }
        }
        format!(
            "{{% with {} %}}{{% include {file} %}}{{% endwith %}}",
            sets.join(", ")
        )
    }

    fn parse_expr(&mut self, src: &str) -> Option<Expr> {
        let code = format!("<?php return ({src});");
        let file = php::parse(code.as_bytes());
        if file.parse_errors > 0 {
            self.gap(
                GapClass::NotYet,
                "PHP expression the parser rejects",
                format!("`{src}`"),
            );
            return None;
        }
        match file.statements.first() {
            Some(Stmt::Return(_, Some(e))) => Some(e.clone()),
            _ => {
                self.gap(
                    GapClass::NotYet,
                    "PHP expression the parser rejects",
                    format!("`{src}`"),
                );
                None
            }
        }
    }

    fn expr_source(&mut self, src: &str) -> Option<String> {
        let e = self.parse_expr(src)?;
        self.jinja(&e)
    }

    /// A condition: PHP truthiness.
    fn cond_source(&mut self, src: &str) -> Option<String> {
        let e = self.parse_expr(src)?;
        self.cond(&e)
    }

    fn cond(&mut self, e: &Expr) -> Option<String> {
        let j = self.jinja(e)?;
        Some(if is_boolean(e) {
            j
        } else {
            format!("({j})|php_truthy")
        })
    }

    /// `isset(...)`: defined and not null.
    fn isset(&mut self, e: &Expr) -> Option<String> {
        let j = self.jinja(e)?;
        Some(format!("({j} is defined and {j} is not none)"))
    }

    /// A PHP expression as a MiniJinja expression.
    fn jinja(&mut self, e: &Expr) -> Option<String> {
        Some(match e {
            Expr::Str(s) => jinja_str(s),
            Expr::Int(i) => i.to_string(),
            Expr::Float(f) => format!("{f:?}"),
            Expr::Bool(b) => b.to_string(),
            Expr::Null => "none".to_owned(),
            Expr::Var(v) => {
                if v == "loop" && !self.loop_vars.is_empty() {
                    "loop".to_owned()
                } else if JINJA_RESERVED.contains(&v.as_str()) {
                    self.gap(
                        GapClass::NotYet,
                        "variable whose name is reserved in the generated template",
                        format!("`${v}`"),
                    );
                    return None;
                } else {
                    v.clone()
                }
            }
            Expr::Prop { object, name, .. } => {
                if matches!(&**object, Expr::Var(v) if v == "loop") && !self.loop_vars.is_empty() {
                    return match name.as_str() {
                        "index" => Some("loop.index0".to_owned()),
                        "iteration" => Some("loop.index".to_owned()),
                        "first" => Some("loop.first".to_owned()),
                        "last" => Some("loop.last".to_owned()),
                        "count" => Some("loop.length".to_owned()),
                        "remaining" => Some("loop.revindex0".to_owned()),
                        "even" => Some("(loop.index is even)".to_owned()),
                        "odd" => Some("(loop.index is odd)".to_owned()),
                        other => {
                            self.gap(
                                GapClass::NotYet,
                                "$loop property",
                                format!("`$loop->{other}`"),
                            );
                            None
                        }
                    };
                }
                if let Expr::Var(v) = &**object {
                    self.result.reads.insert((v.clone(), name.clone()));
                }
                self.result.props.insert(name.clone());
                let o = self.jinja(object)?;
                format!("{o}.{name}")
            }
            Expr::Index(arr, Some(key)) => {
                if let Expr::Str(k) = &**key {
                    self.result.props.insert(k.clone());
                }
                let o = self.jinja(arr)?;
                let k = self.jinja(key)?;
                format!("{o}[{k}]")
            }
            Expr::Interp(parts) => {
                let mut out = Vec::new();
                for p in parts {
                    out.push(format!("({})|php", self.jinja(p)?));
                }
                format!("({})", out.join(" ~ "))
            }
            Expr::Binary(BinOp::Concat, l, r) => {
                let l = self.jinja(l)?;
                let r = self.jinja(r)?;
                format!("(({l})|php ~ ({r})|php)")
            }
            Expr::Binary(BinOp::Coalesce, l, r) => {
                let set = self.isset(l)?;
                let l = self.jinja(l)?;
                let r = self.jinja(r)?;
                format!("({l} if {set} else {r})")
            }
            Expr::Binary(op @ (BinOp::Identical | BinOp::NotIdentical), l, r) => {
                let o = if *op == BinOp::Identical { "==" } else { "!=" };
                let l2 = self.jinja(l)?;
                let r2 = self.jinja(r)?;
                format!("({l2} {o} {r2})")
            }
            Expr::Binary(op @ (BinOp::Eq | BinOp::NotEq), l, r)
                if is_plain_string(l) || is_plain_string(r) =>
            {
                let o = if *op == BinOp::Eq { "==" } else { "!=" };
                let l2 = self.jinja(l)?;
                let r2 = self.jinja(r)?;
                format!("(({l2})|php {o} ({r2})|php)")
            }
            Expr::Binary(op @ (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), l, r) => {
                let o = match op {
                    BinOp::Lt => "<",
                    BinOp::Le => "<=",
                    BinOp::Gt => ">",
                    _ => ">=",
                };
                self.result.compares.insert((leaves(l), leaves(r)));
                format!(
                    "php_compare(\"{o}\", {}, {})",
                    self.jinja(l)?,
                    self.jinja(r)?
                )
            }
            Expr::Binary(op @ (BinOp::And | BinOp::Or), l, r) => {
                let o = if *op == BinOp::And { "and" } else { "or" };
                format!("({} {o} {})", self.cond(l)?, self.cond(r)?)
            }
            Expr::Binary(op @ (BinOp::Add | BinOp::Sub | BinOp::Mul), l, r) => {
                let o = match op {
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    _ => "*",
                };
                format!("({} {o} {})", self.jinja(l)?, self.jinja(r)?)
            }
            Expr::Unary(UnOp::Not, x) => format!("(not {})", self.cond(x)?),
            Expr::Ternary {
                cond,
                then,
                otherwise,
            } => {
                let c = self.cond(cond)?;
                let t = match then {
                    Some(t) => self.jinja(t)?,
                    None => self.jinja(cond)?,
                };
                let o = self.jinja(otherwise)?;
                format!("({t} if {c} else {o})")
            }
            Expr::Isset(items) => {
                let mut parts = Vec::new();
                for i in items {
                    parts.push(self.isset(i)?);
                }
                format!("({})", parts.join(" and "))
            }
            Expr::Empty(x) => {
                let set = self.isset(x)?;
                let v = self.jinja(x)?;
                format!("(not {set} or not ({v})|php_truthy)")
            }
            Expr::Array(items) => {
                if items.iter().all(|i| i.key.is_none() && !i.spread) {
                    let mut out = Vec::new();
                    for i in items {
                        out.push(self.jinja(&i.value)?);
                    }
                    format!("[{}]", out.join(", "))
                } else if items
                    .iter()
                    .all(|i| matches!(i.key, Some(Expr::Str(_))) && !i.spread)
                {
                    let mut out = Vec::new();
                    for i in items {
                        let Some(Expr::Str(k)) = &i.key else {
                            return None;
                        };
                        out.push(format!("{}: {}", jinja_str(k), self.jinja(&i.value)?));
                    }
                    format!("{{{}}}", out.join(", "))
                } else {
                    self.gap(
                        GapClass::NotYet,
                        "array with computed keys in a view",
                        String::new(),
                    );
                    return None;
                }
            }
            Expr::Call(name, args) => return self.call(name, args),
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => {
                let described = crate::body::describe(e);
                if self.mode.error_view
                    && args.is_empty()
                    && matches!(&**object, Expr::Var(v) if v == "exception")
                {
                    match method.as_str() {
                        "getMessage" => return Some("exception.message".to_owned()),
                        "getStatusCode" => return Some("exception.status".to_owned()),
                        _ => {}
                    }
                }
                if matches!(&**object, Expr::Call(f, a) if f == "app" && a.is_empty())
                    && matches!(method.as_str(), "getLocale" | "currentLocale" | "isLocale")
                {
                    return self.locale_call(method, args);
                }
                match (method.as_str(), args.len()) {
                    ("toIso8601String", 0) => format!("({})|php_iso8601", self.jinja(object)?),
                    ("format", 1) => match crate::php::Expr::positional(args, 0) {
                        Some(Expr::Str(f)) => {
                            format!("({})|php_date({})", self.jinja(object)?, jinja_str(f))
                        }
                        _ => {
                            self.gap(
                                GapClass::NotYet,
                                "->format() with a computed format",
                                described,
                            );
                            return None;
                        }
                    },
                    _ => return self.view_call(object, method, args, &described),
                }
            }
            Expr::StaticCall { .. } if js_from_arg(e).is_some() => {
                let arg = js_from_arg(e)?;
                format!("({})|php_js", self.jinja(arg)?)
            }
            Expr::StaticCall {
                class,
                method,
                args,
            } if (class == "App" || class == "Illuminate\\Support\\Facades\\App")
                && matches!(method.as_str(), "getLocale" | "currentLocale" | "isLocale") =>
            {
                return self.locale_call(method, args);
            }
            Expr::StaticCall { class, method, .. } => {
                self.gap(
                    GapClass::NotYet,
                    &format!("{}::{method}() in a view", crate::names::basename(class)),
                    String::new(),
                );
                return None;
            }
            other => {
                let d = crate::body::describe(other);
                self.gap(GapClass::NotYet, &d, "in a view");
                return None;
            }
        })
    }

    fn call(&mut self, name: &str, args: &[php::Arg]) -> Option<String> {
        let mut vals = Vec::new();
        for a in args {
            if a.name.is_some() || a.spread {
                self.gap(
                    GapClass::NotYet,
                    &format!("{name}() with named arguments in a view"),
                    String::new(),
                );
                return None;
            }
        }
        match name {
            "__" | "trans" | "trans_choice" => return self.trans(name, args),
            "str_replace" => {
                // `str_replace('_', '-', app()->getLocale())`: literal search and replace.
                return match args {
                    [s, r, subject] => match (&s.value, &r.value) {
                        (Expr::Str(s), Expr::Str(r)) => {
                            let subject = self.jinja(&subject.value)?;
                            Some(format!(
                                "({subject})|php_str_replace({}, {})",
                                jinja_str(s),
                                jinja_str(r)
                            ))
                        }
                        _ => {
                            self.gap(
                                GapClass::NotYet,
                                "str_replace() with computed or array search in a view",
                                String::new(),
                            );
                            None
                        }
                    },
                    _ => {
                        self.gap(
                            GapClass::NotYet,
                            "str_replace() with a count in a view",
                            String::new(),
                        );
                        None
                    }
                };
            }
            // `route('name')` of a route without parameters: its absolute URL, as `url()` gives
            // it for the route's path.
            "route" => {
                let Some(Expr::Str(n)) = php::Expr::positional(args, 0) else {
                    self.gap(
                        GapClass::NotYet,
                        "route() with a computed name in a view",
                        String::new(),
                    );
                    return None;
                };
                let Some(uri) = self.routes.get(n.as_str()) else {
                    self.gap(
                        GapClass::NotYet,
                        "route() of a name the app doesn't have",
                        format!("`{n}`"),
                    );
                    return None;
                };
                if args.len() > 1 || uri.contains('{') {
                    self.gap(
                        GapClass::NotYet,
                        "route() with parameters in a view",
                        format!("`{n}`: `{uri}`"),
                    );
                    return None;
                }
                let path = format!("/{}", uri.trim_start_matches('/'));
                return Some(format!("url({})", jinja_str(&path)));
            }
            "csrf_token" if args.is_empty() => return Some("csrf_token()".to_owned()),
            "csrf_field" if args.is_empty() => return Some("csrf_field()".to_owned()),
            "config" => {
                return match php::Expr::positional(args, 0) {
                    Some(Expr::Str(k)) if k == "app.name" => Some("app_name".to_owned()),
                    // `App::setLocale()` sets `app.locale` too: it is the current locale.
                    Some(Expr::Str(k)) if k == "app.locale" && args.len() == 1 => {
                        self.result.uses_locale = true;
                        Some("php_locale()".to_owned())
                    }
                    Some(Expr::Str(k)) if k == "app.url" => Some("app_url".to_owned()),
                    _ => {
                        self.gap(
                            GapClass::NotYet,
                            "config() in a view",
                            "only `app.name`, `app.url` and `app.locale` are converted",
                        );
                        None
                    }
                };
            }
            _ => {}
        }
        for a in args {
            vals.push(self.jinja(&a.value)?);
        }
        Some(match (name, vals.as_slice()) {
            ("url" | "asset", [p]) => format!("url({p})"),
            ("count", [x]) => format!("({x})|length"),
            ("json_encode", [x]) => format!("({x})|php_json_plain"),
            ("e", [x]) => format!("({x})|php"),
            ("old", [k]) => {
                let line = self.line();
                self.result.flash.push((line, format!("old({k})")));
                format!("old({k})")
            }
            ("old", [k, d]) => {
                let line = self.line();
                self.result.flash.push((line, format!("old({k}, {d})")));
                format!("old({k}, {d})")
            }
            _ => {
                self.gap(
                    GapClass::NotYet,
                    &format!("{name}() in a view"),
                    String::new(),
                );
                return None;
            }
        })
    }

    /// `__($key, $replace, $locale)`, `trans()`, `trans_choice($key, $n, $replace, $locale)`:
    /// `php_trans(key, replace, locale)` and `php_trans_choice(key, n, replace, locale)`. An
    /// array literal of replacements becomes a map literal, whose order MiniJinja keeps.
    fn trans(&mut self, name: &str, args: &[php::Arg]) -> Option<String> {
        let choice = name == "trans_choice";
        let max = if choice { 4 } else { 3 };
        if args.is_empty() || args.len() > max || (choice && args.len() < 2) {
            self.gap(
                GapClass::NotYet,
                &format!("{name}() with these arguments in a view"),
                String::new(),
            );
            return None;
        }
        if self.mode.no_lang {
            // No language files: a key with no replacements answers itself.
            if !choice && args.len() == 1 {
                return self.jinja(&args[0].value);
            }
            self.gap(
                GapClass::NotYet,
                &format!("{name}() with replacements or a count, in an app without language files"),
                String::new(),
            );
            return None;
        }
        let mut out = Vec::new();
        for a in args {
            out.push(self.jinja(&a.value)?);
        }
        self.result.uses_locale = true;
        let function = if choice {
            "php_trans_choice"
        } else {
            "php_trans"
        };
        Some(format!("{function}({})", out.join(", ")))
    }

    /// `app()->getLocale()`, `currentLocale()`, `isLocale($x)`.
    fn locale_call(&mut self, method: &str, args: &[php::Arg]) -> Option<String> {
        match (method, args) {
            ("getLocale" | "currentLocale", []) => {
                self.result.uses_locale = true;
                Some("php_locale()".to_owned())
            }
            ("isLocale", [a]) if a.name.is_none() && !a.spread => {
                let v = self.jinja(&a.value)?;
                self.result.uses_locale = true;
                Some(format!("(php_locale() == ({v})|php)"))
            }
            _ => {
                self.gap(
                    GapClass::NotYet,
                    &format!("app()->{method}() with these arguments in a view"),
                    String::new(),
                );
                None
            }
        }
    }
}

const JINJA_RESERVED: &[&str] = &[
    "true", "false", "none", "True", "False", "None", "and", "or", "not", "in", "is", "if", "else",
    "elif", "for", "endfor", "endif", "block", "extends", "include", "import", "macro", "set",
    "with", "self", "loop", "super", "caller", "varargs", "kwargs",
];

/// `Js::from($x)` (`Illuminate\Support\Js`, aliased `Js`) with one argument: `$x`.
fn js_from_arg(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::StaticCall {
            class,
            method,
            args,
        } if matches!(
            class.trim_start_matches('\\'),
            "Js" | "Illuminate\\Support\\Js"
        ) && method.eq_ignore_ascii_case("from")
            && args.len() == 1
            && args[0].name.is_none()
            && !args[0].spread =>
        {
            Some(&args[0].value)
        }
        _ => None,
    }
}

/// A literal: text, a number, a boolean or null.
fn is_literal(e: &Expr) -> bool {
    match e {
        Expr::Str(_) | Expr::Int(_) | Expr::Float(_) | Expr::Bool(_) | Expr::Null => true,
        Expr::Unary(php::UnOp::Neg, x) => matches!(&**x, Expr::Int(_) | Expr::Float(_)),
        _ => false,
    }
}

fn is_boolean(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Bool(_)
            | Expr::Isset(_)
            | Expr::Empty(_)
            | Expr::Unary(UnOp::Not, _)
            | Expr::Binary(
                BinOp::Identical
                    | BinOp::NotIdentical
                    | BinOp::Eq
                    | BinOp::NotEq
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
                    | BinOp::And
                    | BinOp::Or,
                _,
                _
            )
    )
}

/// A string literal PHP never reads as a number, so `==` with it compares strings.
fn is_plain_string(e: &Expr) -> bool {
    matches!(e, Expr::Str(s) if s.trim().parse::<f64>().is_err())
}

/// A MiniJinja string literal.
pub fn jinja_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `layouts.app` -> `layouts/app.html`, the file Laravel Rust's finder reads.
pub fn view_file(name: &str) -> String {
    format!("{}.html", name.replace('.', "/"))
}

/// The end of a `{{ ... }}` echo, skipping `}}` inside quotes.
fn find_echo_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 2;
    let mut quote: Option<u8> = None;
    while i + 1 < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == b'\\' {
                    i += 1;
                } else if b == q {
                    quote = None;
                }
            }
            None => {
                if b == b'\'' || b == b'"' {
                    quote = Some(b);
                } else if b == b'}' && bytes[i + 1] == b'}' {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

/// The index of the parenthesis that closes the one at index 0.
fn balanced(s: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => quote = Some(c),
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Top-level comma-separated arguments.
fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut cur = String::new();
    for c in s.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                cur.push(c);
            }
            '(' | '[' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => out.push(std::mem::take(&mut cur).trim().to_owned()),
            c => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_owned());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echoes_and_directives() {
        let c = convert(
            "<title>{{ $note->title }}</title>\n@if ($open)\n<b>{!! $html !!}</b>\n@endif\n{{-- note --}}<i>@@x</i>\n",
        );
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert_eq!(
            c.template,
            "<title>{{ (note.title)|php }}</title>\n{% if (open)|php_truthy %}<b>{{ (html)|php|safe }}</b>\n{% endif %}<i>@x</i>\n"
        );
        assert!(c.reads.contains(&("note".to_owned(), "title".to_owned())));
    }

    #[test]
    fn csrf_keeps_php_whitespace() {
        let c = convert("    <form>\n        @csrf\n        <label>\n");
        assert_eq!(
            c.template,
            "    <form>\n        {{ csrf_field() }}        <label>\n"
        );
    }

    #[test]
    fn comparisons_are_phps() {
        let c = convert("@if ($n->total > $limit)\na\n@endif\n{{ $a <= 3 ? 'x' : 'y' }}");
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert_eq!(
            c.template,
            "{% if php_compare(\">\", n.total, limit) %}a\n{% endif %}{{ ((\"x\" if php_compare(\"<=\", a, 3) else \"y\"))|php }}"
        );
        let side = |s: &str| BTreeSet::from([s.to_owned()]);
        assert!(c.compares.contains(&(side("total"), side("$limit"))));
        assert!(c.compares.contains(&(side("$a"), side("?"))));
    }

    #[test]
    fn coalesce_and_nullsafe() {
        let c = convert("{{ $note->user?->name ?? 'nobody' }}");
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert_eq!(
            c.template,
            "{{ ((note.user.name if (note.user.name is defined and note.user.name is not none) else \"nobody\"))|php }}"
        );
    }

    #[test]
    fn translations_call_the_lang_functions() {
        let c = convert(
            "<html lang=\"{{ str_replace('_', '-', app()->getLocale()) }}\">\n<p>{{ __('web.hi', ['name' => $user]) }}</p>\n@lang('web.raw')\n{{ trans_choice('web.n', $n) }}",
        );
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert!(c.uses_locale);
        assert_eq!(
            c.template,
            "<html lang=\"{{ ((php_locale())|php_str_replace(\"_\", \"-\"))|php }}\">\n<p>{{ (php_trans(\"web.hi\", {\"name\": user}))|php }}</p>\n{{ (php_trans(\"web.raw\"))|php|safe }}{{ (php_trans_choice(\"web.n\", n))|php }}"
        );
    }

    #[test]
    fn error_views_read_the_exception() {
        let source = "@extends('errors::minimal')\n\n@section('code', $exception->getStatusCode())\n@section('message', __($exception->getMessage() ?: 'Forbidden'))\n";
        let c = convert_error_view(source, true);
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert!(c.uses_locale);
        assert_eq!(c.views, vec!["errors::minimal".to_owned()]);
        assert_eq!(
            c.template,
            "{% extends \"errors::minimal.html\" %}\n\n{% block code %}{{ (exception.status)|php }}{% endblock %}{% block message %}{{ (php_trans((exception.message if (exception.message)|php_truthy else \"Forbidden\")))|php }}{% endblock %}"
        );
        // Without language files the key is the line.
        let c = convert_error_view(source, false);
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert!(!c.uses_locale);
        assert!(c.template.contains(
            "{{ ((exception.message if (exception.message)|php_truthy else \"Forbidden\"))|php }}"
        ));
        // Outside an error view `$exception` is the handler's data, and a method call is a gap.
        assert!(!convert("{{ $exception->getMessage() }}").gaps.is_empty());
    }

    #[test]
    fn foreach_with_keys() {
        let c = convert("@foreach ($items as $k => $v)\n{{ $loop->iteration }}\n@endforeach\n");
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert_eq!(
            c.template,
            "{% for k, v in (items)|php_items %}{{ (loop.index)|php }}\n{% endfor %}"
        );
    }

    #[test]
    fn php_assignments_become_sets() {
        // Inline: `<?php ($base = ..); ?>`, the newline after it dropped.
        let c = convert(
            "<head>\n    @php($base = $cfg['base'] ?? '/x')\n    <link href=\"{{ $base }}/a.css\">\n",
        );
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert_eq!(
            c.template,
            "<head>\n    {% set base = (cfg[\"base\"] if (cfg[\"base\"] is defined and cfg[\"base\"] is not none) else \"/x\") %}    <link href=\"{{ (base)|php }}/a.css\">\n"
        );
        assert!(c.sets.contains("base"));
        // A block: every statement an assignment.
        let c = convert("@php\n    $a = 1;\n    $b = 'x';\n@endphp\n<p>{{ $a }}{{ $b }}</p>\n");
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert_eq!(
            c.template,
            "{% set a = 1 %}{% set b = \"x\" %}<p>{{ (a)|php }}{{ (b)|php }}</p>\n"
        );
        // Blade stores `@php(.*?)@endphp` first: an inline `@php(..)` before an `@endphp` is
        // `<?php(..`, which PHP doesn't read.
        assert!(
            !convert("@php($a = 1)\n@php $b = 2; @endphp")
                .gaps
                .is_empty()
        );
        // Not inside a block, not code other than assignments, not in a view that extends.
        assert!(!convert("@if ($x)\n@php($a = 1)\n@endif\n").gaps.is_empty());
        assert!(!convert("@php(echo 'x')\n").gaps.is_empty());
        assert!(!convert("@php($a->b = 1)\n").gaps.is_empty());
        assert!(
            !convert("@extends('layouts.app')\n@php($a = 1)\n")
                .gaps
                .is_empty()
        );
        // `@php` alone is text.
        assert_eq!(convert("a @php b").template, "a @php b");
    }

    #[test]
    fn js_from_prints_its_html() {
        // `e()` of an `Htmlable` is its `toHtml()`, not escaped; `@js` is the same.
        let c = convert(
            "<script>window.x = {{ \\Illuminate\\Support\\Js::from($boot) }};\nlet y = {{ Js::from($y) }}; @js($z)\n{!! Js::from($w) !!}</script>",
        );
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert_eq!(
            c.template,
            "<script>window.x = {{ (boot)|php_js|safe }};\nlet y = {{ (y)|php_js|safe }}; {{ (z)|php_js|safe }}{{ ((w)|php_js)|php|safe }}</script>"
        );
        // Inside another expression it is text, escaped.
        let c = convert("{{ 'a'.Js::from($x) }}");
        assert_eq!(c.template, "{{ (((\"a\")|php ~ ((x)|php_js)|php))|php }}");
        // With flags: a gap.
        assert!(
            !convert("{{ Js::from($x, JSON_PRETTY_PRINT) }}")
                .gaps
                .is_empty()
        );
    }

    #[test]
    fn model_method_calls_read_the_handlers_values() {
        let mut calls = Vec::new();
        let c = convert_with_calls(
            "<title>{{ $note->summary() }}</title>{{ $note->summary() }}<b>{{ $note->tag('x', 2) }}</b>",
            &BTreeMap::new(),
            &mut calls,
        );
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert_eq!(
            c.template,
            "<title>{{ (cognate_call(0))|php }}</title>{{ (cognate_call(0))|php }}<b>{{ (cognate_call(1))|php }}</b>"
        );
        assert_eq!(c.calls, vec![0, 1]);
        assert_eq!(calls.len(), 2);
        assert_eq!(
            (
                calls[1].var.as_str(),
                calls[1].method.as_str(),
                calls[1].args.len()
            ),
            ("note", "tag", 2)
        );
        // Another view's calls get their own numbers.
        let d = convert_with_calls("{{ $note->summary() }}", &BTreeMap::new(), &mut calls);
        assert_eq!(d.template, "{{ (cognate_call(2))|php }}");
        // Not on a loop variable, a variable `@php` sets, or with computed arguments; without the
        // app's registry (an error view) a method call stays a gap.
        let mut calls = Vec::new();
        for source in [
            "@foreach ($notes as $n)\n{{ $n->summary() }}\n@endforeach\n",
            "@php($n = $note)\n{{ $n->summary() }}",
            "{{ $note->tag($x) }}",
            "{{ $note->summary()->upper() }}",
        ] {
            let c = convert_with_calls(source, &BTreeMap::new(), &mut calls);
            assert!(!c.gaps.is_empty(), "{source}");
        }
        assert!(calls.is_empty());
        assert!(!convert("{{ $note->summary() }}").gaps.is_empty());
    }
}
