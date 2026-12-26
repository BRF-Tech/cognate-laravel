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

use crate::enums::ViewEnum;
use crate::php::{self, BinOp, Expr, Stmt, UnOp};
use crate::report::GapClass;
use crate::view_origin::{self, Loop, Origin, Origins, Step, one};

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
    /// It prints a line whose key may name a group of them, for which PHP raises an error: the page
    /// renders through `crate::views::render` too.
    pub raises: bool,
    /// Where it reads what PHP flashed for this request: `old()` becomes laravel-rust's own
    /// `old()`, which can't see PHP's flash, so a page that shows it fails closed when PHP's flash
    /// was there (`flash.rs`). (line, what)
    pub flash: Vec<(u32, String)>,
    /// It reads who is logged in (`@auth`, `auth()->user()`): the handler passes the user.
    pub uses_user: bool,
    /// What it reads that only the handler can compute (`request('search')`): the handler passes
    /// each under `cognate::<key>`.
    pub asks: BTreeMap<String, AskedExpr>,
    /// The variables whose items it reads as an enum's cases (`$status->label()` in a loop over
    /// `$statuses`), with what it reads: the handler passes `X::cases()`.
    pub cases: BTreeSet<(String, String)>,
    /// What it reads through relations, from a variable of the handler (`post`, `comments.user`):
    /// a loop's variable is an item of what the loop runs over.
    pub paths: BTreeSet<(String, String)>,
    /// The properties it reads on a value whose origin isn't known here: a component's own
    /// variable, one the view sets, an item of a computed list.
    pub untraced: BTreeSet<String>,
    /// What it writes as JSON (`@json`, `Js::from()`, `json_encode()`), as [`Self::paths`] names it:
    /// `("post", "")` is the variable itself. An empty name is a value of unknown origin.
    pub written: BTreeSet<(String, String)>,
    /// The variables it reads as a paginator (`$posts->links()`): the handler passes one.
    pub pages: BTreeSet<String>,
    /// Those whose `total()` or `lastPage()` it reads, which `simplePaginate()` has none of.
    pub counted_pages: BTreeSet<String>,
    /// The variables it reads that it doesn't set itself.
    pub free: BTreeSet<String>,
    /// An anonymous component's parameters: (name, whether a tag may leave it out).
    pub params: Vec<(String, bool)>,
    /// What it reads besides its props, which only a named slot gives, the same way.
    pub slots: Vec<(String, bool)>,
    /// The variables it reads somewhere without asking whether they are set.
    bare: BTreeSet<String>,
    /// Its loops, with what each goes over.
    pub loops: Vec<Loop>,
    /// Where the variables of [`Self::sets`] come from; the views it uses read them too.
    pub given: BTreeMap<String, Origins>,
    /// What its tags give each component, by [`component_view`].
    pub tags: BTreeMap<String, BTreeMap<String, Origins>>,
    /// A component's defaults for its props.
    pub defaults: BTreeMap<String, Origins>,
}

/// An expression a view leaves to its handler.
#[derive(Debug, Clone, PartialEq)]
pub struct AskedExpr(pub Expr);

impl AskedExpr {
    /// The view's variable it is about.
    pub fn about(&self) -> Option<&str> {
        match &self.0 {
            Expr::StaticCall { args, .. } => args.iter().find_map(|a| match &a.value {
                Expr::Var(v) => Some(v.as_str()),
                _ => None,
            }),
            _ => None,
        }
    }

    /// The expression with that variable as the handler has it.
    pub fn with(&self, value: &Expr) -> Expr {
        let mut e = self.0.clone();
        if let Expr::StaticCall { args, .. } = &mut e {
            for a in args {
                if matches!(a.value, Expr::Var(_)) {
                    a.value = value.clone();
                }
            }
        }
        e
    }
}

/// What a view reads of the app it is in.
pub trait ViewApp {
    /// The converted anonymous component of a tag's name (`forms.input`), or why it has none.
    fn component(&self, tag: &str) -> Result<Component, String>;

    /// The enum the app's models cast a column of this name to; `Some(None)` where models differ.
    fn enum_column(&self, _name: &str) -> Option<Option<ViewEnum>> {
        None
    }

    /// What `app()->version()` answers: the installed Laravel's `Application::VERSION`.
    fn laravel(&self) -> Option<String> {
        None
    }

    /// Whether the installed Laravel's own compiler has a `compile..` method for `@word` (a
    /// method's name has no case); `None`: its source isn't there to read.
    fn compiles(&self, _word: &str) -> Option<bool> {
        None
    }

    /// Whether the app or a package of it registers `@word` (`Blade::directive()`, `Blade::if()`);
    /// `None`: not known.
    fn registers(&self, _word: &str) -> Option<bool> {
        None
    }

    /// Whether `__($key)` may be a group of the app's language lines in some locale.
    fn names_group(&self, _key: &str) -> bool {
        false
    }
}

impl<F: Fn(&str) -> Result<Component, String>> ViewApp for F {
    fn component(&self, tag: &str) -> Result<Component, String> {
        self(tag)
    }
}

pub type Components<'c> = &'c dyn ViewApp;

/// An anonymous component as a tag calls it.
#[derive(Debug, Clone)]
pub struct Component {
    /// Its view (`components.forms.input`).
    pub view: String,
    pub params: Vec<(String, bool)>,
    pub slots: Vec<(String, bool)>,
}

/// A named route as a view links to it.
#[derive(Debug, Clone, Default)]
pub struct RouteUrl {
    pub uri: String,
    /// The column a model stands for, for each parameter the route binds to one.
    pub keys: BTreeMap<String, String>,
}

/// The name [`Converted::views`] has for an anonymous component's view.
pub fn component_view(view: &str) -> String {
    format!("<{view}>")
}

/// The macro an anonymous component's view becomes.
fn component_macro(view: &str) -> String {
    let name = view.strip_prefix("components.").unwrap_or(view);
    let name: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("x_{name}")
}

/// `Str::camel`: `post-id` -> `postId`.
fn camel(name: &str) -> String {
    let mut out = String::new();
    for (i, part) in name
        .split(['-', '_', ' '])
        .filter(|p| !p.is_empty())
        .enumerate()
    {
        let mut chars = part.chars();
        let Some(first) = chars.next() else { continue };
        if i == 0 {
            out.extend(first.to_lowercase());
        } else {
            out.extend(first.to_uppercase());
        }
        out.push_str(chars.as_str());
    }
    out
}

/// A component tag that is open.
struct Tag {
    /// What was written before it.
    before: String,
    name: String,
    component: Option<Component>,
    /// The macro's arguments.
    args: Vec<(String, String)>,
    /// Where each argument comes from.
    from: BTreeMap<String, Origins>,
    /// The blocks open around it.
    blocks: usize,
    /// Its named slots: (name, content).
    slots: Vec<(String, String)>,
    /// The named slot being written, with the default slot's text before it.
    slot: Option<(String, String)>,
}

/// A model method a view calls on one of the handler's values (`{{ $note->summary('x') }}`):
/// the handler computes it and passes the result as view data `cognate::call::<n>` (generators
/// v0.12). The receiver is a variable of the view's data, the arguments are literals.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewCall {
    pub var: String,
    pub method: String,
    pub args: Vec<php::Arg>,
    /// The view only calls a date method on the result (`->format('Y')`) or asks whether there is
    /// one: the data has a date's ISO text, which isn't what PHP prints for the date itself.
    pub dated: bool,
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

/// Blade's built-in directives (Illuminate\View\Compilers\Concerns), the names Blade compiles in
/// some release of Laravel 12 or 13 (`fonts`, `hasStack` and `includeIsolated` not in all of them).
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
    "fonts",
    "hasStack",
    "includeIsolated",
    "elseAuth",
    "elseGuest",
    "elsecan",
    "elsecanany",
    "elsecannot",
    "elsePush",
    "elsePushIf",
    "endlang",
    "endComponentClass",
    "unset",
    "bool",
];

/// The directives Livewire and Filament register.
const PACKAGE_DIRECTIVES: &[&str] = &[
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
];

/// What PHP's `ltrim` takes off.
const BLANK: [char; 6] = [' ', '\t', '\n', '\r', '\0', '\x0B'];

/// The view data key of the logged-in user, which no template variable can name.
pub const VIEW_USER: &str = "cognate::user";
/// What a view reads of [`VIEW_USER`] when it takes the user whole (`{{ auth()->user() }}`), not
/// a property of it.
pub const WHOLE_USER: &str = "";

pub fn is_directive(name: &str) -> bool {
    DIRECTIVES.contains(&name) || PACKAGE_DIRECTIVES.contains(&name)
}

/// What Blade makes of an `@word` (`BladeCompiler::compileStatement`).
enum Word {
    /// No directive: it stays in the page, as `@media` does.
    Text,
    /// One of the compiler's own, by the name [`Conv::compile`] knows it.
    Blade(String),
    /// One the app or a package of it registers.
    Registered,
}

/// The `\w+(?:::\w+)?` at the start of `text`, as PHP reads it: bytes, so ASCII.
fn word_at(text: &str) -> &str {
    let len = |s: &str| {
        s.bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count()
    };
    let first = len(text);
    let more = text[first..].strip_prefix("::").map_or(0, len);
    match (first, more) {
        (0, _) => "",
        (_, 0) => &text[..first],
        _ => &text[..first + 2 + more],
    }
}

/// The template with what it prints first left-trimmed, as Laravel trims the output of every view
/// it renders, a page, an included one or a component's (`PhpEngine::evaluatePath`). A view that
/// starts with text is trimmed here, another when it is rendered.
pub fn trim_start(template: &str) -> String {
    let mut kept = String::new();
    let mut rest = template.trim_start_matches(BLANK);
    while let Some(len) = prints_nothing(rest) {
        kept.push_str(&rest[..len]);
        rest = rest[len..].trim_start_matches(BLANK);
    }
    // The layout trims what it prints.
    let ours = !rest.starts_with("{% extends ");
    if ours && ["{{", "{%"].iter().any(|open| rest.starts_with(open)) {
        format!("{kept}{{% filter php_ltrim %}}{rest}{{% endfilter %}}")
    } else {
        kept + rest
    }
}

/// The length of the `{% set name = value %}` that `template` starts with.
fn prints_nothing(template: &str) -> Option<usize> {
    let end = template
        .starts_with("{% set ")
        .then(|| template.find("%}"))??
        + 2;
    let tag = &template[..end];
    // An odd quote: the `%}` found is inside a text.
    (tag.contains(" = ") && tag.matches('"').count().is_multiple_of(2)).then_some(end)
}

/// Converts a Blade template.
pub fn convert(source: &str) -> Converted {
    convert_with(source, Mode::default(), &BTreeMap::new())
}

/// Converts a Blade template of an app whose named routes are `routes` (name -> URI), for
/// `route('name')`.
pub fn convert_in_app(source: &str, routes: &BTreeMap<String, RouteUrl>) -> Converted {
    convert_with(source, Mode::default(), routes)
}

/// [`convert_in_app`], with model method calls on the handler's values (generators v0.12): each
/// call the template makes is added to `calls`, the app's registry, and read by its number.
pub fn convert_with_calls(
    source: &str,
    routes: &BTreeMap<String, RouteUrl>,
    calls: &mut Vec<ViewCall>,
    components: Components<'_>,
) -> Converted {
    convert_full(
        source,
        Mode::default(),
        routes,
        Some(calls),
        Some(components),
        Some(components),
    )
}

/// Converts the view of an anonymous component (`components.alert`) into a MiniJinja macro, the
/// form laravel-rust documents for components: its `@props` (without them, the variables it
/// reads) are the macro's parameters, and `$slot` is what the tag has between its ends.
pub fn convert_component(
    source: &str,
    view: &str,
    routes: &BTreeMap<String, RouteUrl>,
    components: Components<'_>,
) -> Converted {
    let mode = Mode {
        component: true,
        ..Mode::default()
    };
    let mut c = convert_full(
        source,
        mode,
        routes,
        None,
        Some(components),
        Some(components),
    );
    let names: Vec<&str> = c
        .params
        .iter()
        .chain(&c.slots)
        .map(|(n, _)| n.as_str())
        .collect();
    c.template = format!(
        "{{% macro {}({}) %}}{{% set slot = php_slot(caller()) %}}{}{{% endmacro %}}",
        component_macro(view),
        names.join(", "),
        trim_start(&c.template)
    );
    c
}

/// Converts one of Laravel's error views (`errors::404`, the app's
/// `resources/views/errors/*.blade.php`, the views they extend), which PHP renders with
/// `['errors' => new ViewErrorBag, 'exception' => $e]` (Laravel 13.45
/// `Illuminate/Foundation/Exceptions/Handler.php:1044-1047`). The page passes the exception as
/// data, so `$exception->getMessage()` reads `exception.message` and
/// `$exception->getStatusCode()` reads `exception.status`. Without language files (`lang` false)
/// `__($key)` with one argument answers its key, as Laravel's translator does when no line
/// matches (`Translator::get`: `$this->makeReplacements($line ?: $key, $replace)`).
/// `app` says which `@words` are directives.
pub fn convert_error_view(source: &str, lang: bool, app: Option<&dyn ViewApp>) -> Converted {
    let mode = Mode {
        error_view: true,
        no_lang: !lang,
        component: false,
    };
    convert_full(source, mode, &BTreeMap::new(), None, None, app)
}

/// What a converted template may read beyond the handler's data.
#[derive(Debug, Clone, Copy, Default)]
struct Mode {
    /// An error view: `$exception` is the exception PHP passes.
    error_view: bool,
    /// The app has no language files: `__($key)` is `$key`.
    no_lang: bool,
    /// The view of an anonymous component.
    component: bool,
}

/// The view name of Laravel's own pagination links (`tailwind`, `simple-tailwind`).
pub const PAGINATION: &str = "pagination::";

/// The methods only a paginator has, as a view reads them (`total()` is also a common name of a
/// model's own).
const PAGE_METHODS: &[&str] = &[
    "links",
    "hasPages",
    "hasMorePages",
    "onFirstPage",
    "currentPage",
    "lastPage",
    "perPage",
    "firstItem",
    "lastItem",
    "previousPageUrl",
    "nextPageUrl",
    "withQueryString",
];

/// The variables a view calls a paginator's method on.
fn page_vars(source: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (at, _) in source.match_indices("->") {
        let rest = &source[at + 2..];
        if !PAGE_METHODS
            .iter()
            .any(|m| rest.strip_prefix(m).is_some_and(|r| r.starts_with('(')))
        {
            continue;
        }
        let before = &source[..at];
        let name: String = before
            .chars()
            .rev()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() && before[..before.len() - name.len()].ends_with('$') {
            out.insert(name.chars().rev().collect());
        }
    }
    out
}

fn convert_with(source: &str, mode: Mode, routes: &BTreeMap<String, RouteUrl>) -> Converted {
    convert_full(source, mode, routes, None, None, None)
}

fn convert_full(
    source: &str,
    mode: Mode,
    routes: &BTreeMap<String, RouteUrl>,
    calls: Option<&mut Vec<ViewCall>>,
    components: Option<Components<'_>>,
    words: Option<&dyn ViewApp>,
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
        dated: false,
        php_vars: BTreeSet::new(),
        extends: false,
        php_line: None,
        components,
        words,
        tags: Vec::new(),
        props: None,
        scoped: Vec::new(),
        loops: Vec::new(),
        items: Vec::new(),
        php_from: BTreeMap::new(),
        pages: if mode.component || mode.error_view {
            BTreeSet::new()
        } else {
            page_vars(&source)
        },
        asked: Vec::new(),
        quiet: false,
    };
    c.result.pages = c.pages.clone();
    c.run();
    let props = c.props.take();
    let mut result = c.result;
    if mode.component {
        for name in ["slot", "errors", "attributes", "component"] {
            result.free.remove(name);
        }
        let read = |name: &String| (name.clone(), !result.bare.contains(name));
        match props {
            // PHP takes an attribute that isn't a prop out of the view's scope, not a slot.
            Some(props) => {
                let others = result
                    .free
                    .iter()
                    .filter(|n| !props.iter().any(|(p, _)| p == *n));
                result.slots = others.map(read).collect();
                result.params = props;
            }
            None => result.params = result.free.iter().map(read).collect(),
        }
    }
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
    /// The app's named routes.
    routes: &'s BTreeMap<String, RouteUrl>,
    /// The app's registry of model method calls in views; `None`: a method call is a gap.
    calls: Option<&'s mut Vec<ViewCall>>,
    /// This view's calls: the call's text -> its number in the registry.
    own_calls: BTreeMap<String, usize>,
    /// The next model method call is the object of a date method, or a condition.
    dated: bool,
    /// Variables an `@php` assignment sets.
    php_vars: BTreeSet<String>,
    /// The view extends a layout.
    extends: bool,
    /// The line of the first `@php` assignment.
    php_line: Option<u32>,
    components: Option<Components<'s>>,
    /// The app whose directives these are.
    words: Option<&'s dyn ViewApp>,
    /// The component tags open here.
    tags: Vec<Tag>,
    /// What `@props` declares: (name, whether it has a default).
    props: Option<Vec<(String, bool)>>,
    /// Variables a loop's key or an `@error` sets here.
    scoped: Vec<String>,
    /// What each loop runs over, when that is a variable of the view's data, or what a relation
    /// of one gives: the variable and the relations.
    loops: Vec<Option<(String, String)>>,
    /// Where each loop's items come from.
    items: Vec<Origins>,
    /// Where the variables of `php_vars` come from.
    php_from: BTreeMap<String, Origins>,
    /// The variables that are paginators.
    pages: BTreeSet<String>,
    /// The variables each `isset()` open here found set (`@isset($x)`); empty for another value.
    asked: Vec<String>,
    /// Inside `isset()`, `empty()` or the left of `??`, where PHP reads through a null.
    quiet: bool,
}

/// What `?->` was written after, nearest first, in the chain `e` reads through.
fn cut(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::Prop {
            object, nullsafe, ..
        }
        | Expr::MethodCall {
            object, nullsafe, ..
        } => {
            if *nullsafe {
                Some(object)
            } else {
                cut(object)
            }
        }
        Expr::Index(object, _) => cut(object),
        _ => None,
    }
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
                let echoed = self.parse_expr(&inner);
                if let Some(links) = echoed.as_ref().and_then(|e| self.page_links(e)) {
                    self.out.push_str(&links);
                    continue;
                }
                match echoed.and_then(|e| {
                    let e = html_string_arg(&e).unwrap_or(&e);
                    Some((self.jinja(e)?, self.printer(e, "php_text")))
                }) {
                    Some((j, php)) => self.out.push_str(&format!("{{{{ ({j})|{php}|safe }}}}")),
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
                let echoed = self.parse_expr(&inner);
                if let Some(links) = echoed.as_ref().and_then(|e| self.page_links(e)) {
                    self.out.push_str(&links);
                    continue;
                }
                let echo = echoed.and_then(|e| match js_from_arg(&e) {
                    // `e()` prints an `Htmlable` as its `toHtml()`, unescaped.
                    Some(arg) => {
                        self.write_json(arg);
                        Some(format!("{{{{ ({})|php_js|safe }}}}", self.jinja(arg)?))
                    }
                    None if html_string_arg(&e).is_some() => Some(format!(
                        "{{{{ ({})|php|safe }}}}",
                        self.jinja(html_string_arg(&e)?)?
                    )),
                    // A slot is an `Htmlable` too.
                    None if self.mode.component && matches!(e, Expr::Var(_)) => {
                        Some(format!("{{{{ ({})|php_echo }}}}", self.jinja(&e)?))
                    }
                    None => {
                        let j = self.jinja(&e)?;
                        let php = self.printer(&e, "php_line");
                        Some(format!("{{{{ ({j})|{php} }}}}"))
                    }
                });
                self.out.push_str(echo.as_deref().unwrap_or("{{ \"\" }}"));
            } else if rest.starts_with("@@")
                && !self.in_word()
                && let name @ 1.. = word_at(&rest[2..]).len()
            {
                // `@@if (..)` prints `@if(..)`: Blade drops the spaces too.
                let after = &rest[2 + name..];
                let spaces = after.len() - after.trim_start_matches([' ', '\t']).len();
                let args = after[spaces..].starts_with('(') && balanced(&after[spaces..]).is_some();
                let kept = rest[1..2 + name].to_owned();
                self.pos += 2 + name + if args { spaces } else { 0 };
                self.out.push_str(&kept);
            } else if rest.starts_with('@')
                && !self.in_word()
                && let word @ (Word::Blade(_) | Word::Registered) = self.word(word_at(&rest[1..]))
            {
                self.directive(word);
            } else if ["<x-", "<x:", "</x-", "</x:"]
                .iter()
                .any(|t| rest.starts_with(t))
            {
                self.component_tag();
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
        for (name, from) in std::mem::take(&mut self.php_from) {
            self.gives(&name, from);
        }
    }

    /// `<x-name ..>`, `<x-name ../>`, `</x-name>` and the same for a named slot (`<x-slot:name>`),
    /// as Laravel 13's `ComponentTagCompiler` reads them.
    fn component_tag(&mut self) {
        let rest = self.rest().to_owned();
        let closing = rest.starts_with("</");
        let from = if closing { 4 } else { 3 };
        let name: String = rest[from..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '-' | ':' | '.' | '_'))
            .collect();
        let after = from + name.len();
        let gap = |t: &mut Self, why: String| {
            t.gap(
                GapClass::NotYet,
                "Blade component tag",
                format!("`<x-{name}>`: {why}"),
            );
            t.out.push_str(&rest[..after]);
            t.pos += after;
        };
        if closing {
            let Some(end) = rest[after..].find('>') else {
                return gap(self, "its end tag isn't closed".to_owned());
            };
            self.pos += after + end + 1;
            if name == "slot" || name.starts_with("slot:") {
                self.end_slot();
            } else {
                self.end_component(&name);
            }
        } else {
            let (attributes, end, alone) = match tag_attributes(&rest[after..]) {
                Ok(read) => read,
                Err(why) => return gap(self, why),
            };
            self.pos += after + end;
            if name == "slot" || name.starts_with("slot:") {
                self.start_slot(&name, &attributes, alone);
                return;
            }
            self.start_component(&name, &attributes);
            if !alone {
                return;
            }
            self.end_component(&name);
        }
        // The compiled tag ends in `?>`, which eats the newline after it.
        if self.rest().starts_with('\n') {
            self.pos += 1;
        }
    }

    fn start_component(&mut self, name: &str, attributes: &[(String, Attribute)]) {
        let component = match self.components {
            Some(app) => app.component(name),
            None => Err("a component in a view of the framework".to_owned()),
        };
        let component = match component {
            Ok(c) => Some(c),
            Err(why) => {
                self.gap(
                    GapClass::NotYet,
                    "Blade component tag",
                    format!("`<x-{name}>`: {why}"),
                );
                None
            }
        };
        let mut args: Vec<(String, String)> = Vec::new();
        let mut sources = BTreeMap::new();
        for (key, value) in attributes {
            let param = camel(key);
            let known = component
                .as_ref()
                .is_some_and(|c| c.params.iter().any(|(p, _)| *p == param));
            let (value, from) = match value {
                Attribute::Text(t) => (Some(jinja_str(t)), one(Origin::Plain)),
                Attribute::Flag => (Some("true".to_owned()), one(Origin::Plain)),
                Attribute::Php(e) => match self.parse_expr(e) {
                    Some(e) => (self.jinja(&e), self.origins(&e)),
                    None => (None, Origins::new()),
                },
            };
            // Another attribute only reaches `$attributes`, which the component doesn't read.
            if let Some(value) = value
                && known
                && !args.iter().any(|(n, _)| *n == param)
            {
                sources.insert(param.clone(), from);
                args.push((param, value));
            }
        }
        self.stack.push("component");
        self.tags.push(Tag {
            before: std::mem::take(&mut self.out),
            name: name.to_owned(),
            component,
            args,
            from: sources,
            blocks: self.stack.len(),
            slots: Vec::new(),
            slot: None,
        });
    }

    fn end_component(&mut self, name: &str) {
        if self
            .tags
            .last()
            .is_none_or(|t| t.name != name || t.slot.is_some() || t.blocks != self.stack.len())
        {
            self.gap(
                GapClass::NotYet,
                "Blade component tag",
                format!("`</x-{name}>` doesn't close the block open here"),
            );
            return;
        }
        let Some(mut tag) = self.tags.pop() else {
            return;
        };
        self.stack.pop();
        let slot = std::mem::replace(&mut self.out, tag.before);
        let Some(component) = tag.component else {
            return;
        };
        let mut sets = String::new();
        for (slot, text) in &tag.slots {
            let _ = write!(sets, "{{% set x_slot_{slot} %}}{text}{{% endset %}}");
            tag.args.retain(|(n, _)| n != slot);
            let mut takes = component.params.iter().chain(&component.slots);
            if takes.any(|(p, _)| p == slot) {
                tag.from.insert(slot.clone(), one(Origin::Object));
                tag.args
                    .push((slot.clone(), format!("php_slot(x_slot_{slot})")));
            }
        }
        for (param, optional) in component.params.iter().chain(&component.slots) {
            if !optional && !tag.args.iter().any(|(n, _)| n == param) {
                self.gap(
                    GapClass::NotYet,
                    "component without a variable its view reads",
                    format!("`<x-{name}>`: `${param}`"),
                );
            }
        }
        let function = component_macro(&component.view);
        let args: Vec<String> = tag.args.iter().map(|(n, v)| format!("{n}={v}")).collect();
        let view = component_view(&component.view);
        let given = self.result.tags.entry(view.clone()).or_default();
        for (param, from) in tag.from {
            given.entry(param).or_default().extend(from);
        }
        self.result.views.push(view);
        let _ = write!(
            self.out,
            "{sets}{{% from {} import {function} %}}{{% call {function}({}) %}}{slot}{{% endcall %}}",
            jinja_str(&view_file(&component.view)),
            args.join(", ")
        );
    }

    fn start_slot(&mut self, tag: &str, attributes: &[(String, Attribute)], alone: bool) {
        let name = match (tag.strip_prefix("slot:"), attributes) {
            (Some(name), []) => Some(camel(name)),
            (None, [(key, Attribute::Text(name))]) if key == "name" => Some(camel(name)),
            _ => None,
        };
        let open = self
            .tags
            .last()
            .is_some_and(|t| t.slot.is_none() && t.blocks == self.stack.len());
        let Some(name) = name.filter(|n| open && !alone && is_variable(n)) else {
            self.gap(
                GapClass::NotYet,
                "Blade slot",
                format!("`<x-{tag}>`: with attributes, a computed name or outside a component"),
            );
            return;
        };
        // Blade compiles the tag to ` @slot(..)`: the space is the default slot's.
        self.out.push(' ');
        self.stack.push("slot");
        if let Some(t) = self.tags.last_mut() {
            t.blocks += 1;
            t.slot = Some((name, std::mem::take(&mut self.out)));
        }
    }

    fn end_slot(&mut self) {
        let blocks = self.stack.len();
        if let Some(t) = self.tags.last_mut()
            && t.blocks == blocks
            && let Some((name, before)) = t.slot.take()
        {
            t.blocks -= 1;
            let text = std::mem::replace(&mut self.out, before);
            t.slots.retain(|(n, _)| *n != name);
            t.slots.push((name, text));
            self.stack.pop();
        } else {
            self.gap(
                GapClass::NotYet,
                "Blade slot",
                "`</x-slot>` doesn't close the block open here",
            );
        }
    }

    /// `@props(['type' => 'info', 'message'])`: the component's parameters. A null takes the
    /// default too (`$type = $type ?? 'info'`).
    fn read_props(&mut self, a: &str) -> String {
        let Some(Expr::Array(items)) = self.parse_expr(a) else {
            self.gap(
                GapClass::NotYet,
                "@props with a computed list",
                a.to_owned(),
            );
            return String::new();
        };
        let mut out = String::new();
        let mut props = Vec::new();
        for item in &items {
            let (name, default) = match (&item.key, &item.value) {
                (Some(Expr::Str(name)), value) => (name, Some(value)),
                (None, Expr::Str(name)) if !item.spread => (name, None),
                _ => {
                    self.gap(
                        GapClass::NotYet,
                        "@props with a computed list",
                        a.to_owned(),
                    );
                    return String::new();
                }
            };
            if !is_variable(name) {
                self.gap(
                    GapClass::NotYet,
                    "variable whose name is reserved in the generated template",
                    format!("`${name}`"),
                );
                return String::new();
            }
            if let Some(value) = default
                && let Some(default) = self.jinja(value)
            {
                let from = self.origins(value);
                self.result.defaults.insert(name.clone(), from);
                let _ = write!(
                    out,
                    "{{% set {name} = ({name} if ({name} is defined and {name} is not none) else {default}) %}}"
                );
            }
            props.push((name.clone(), default.is_some()));
        }
        self.props = Some(props);
        out
    }

    /// Whether the character before is one of a word: Blade's `\B@` isn't after one (`a@b.com`).
    fn in_word(&self) -> bool {
        let before = self.src.as_bytes()[..self.pos].last();
        before.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
    }

    /// What Blade makes of `@name` in this app: a registered directive goes before the compiler's
    /// own, and a word neither has is text.
    fn word(&self, name: &str) -> Word {
        let package = PACKAGE_DIRECTIVES.contains(&name);
        match self.words.and_then(|app| app.registers(name)) {
            Some(false) => {}
            // `compile` names the package.
            _ if package => return Word::Blade(name.to_owned()),
            Some(true) => return Word::Registered,
            None => {}
        }
        let known = DIRECTIVES.iter().find(|d| d.eq_ignore_ascii_case(name));
        // Blade takes these blocks out before it compiles a directive.
        let block = ["verbatim", "endverbatim", "php", "endphp"].contains(&name);
        let compiled = self.words.and_then(|app| app.compiles(name));
        if block || compiled.unwrap_or(known.is_some()) {
            Word::Blade((*known.unwrap_or(&name)).to_owned())
        } else {
            Word::Text
        }
    }

    fn directive(&mut self, word: Word) {
        let rest = self.rest();
        let written = word_at(&rest[1..]);
        let name = match &word {
            Word::Blade(name) => name.clone(),
            _ => written.to_owned(),
        };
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
        let mut end = 1 + written.len();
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
        if matches!(word, Word::Registered) {
            self.gap(
                GapClass::NotYet,
                &format!("@{name}"),
                "The app or a package registers this Blade directive (`Blade::directive()`, `Blade::if()`).",
            );
            return;
        }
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
                let asked = self.parse_expr(&a);
                let set = asked.as_ref().and_then(|e| self.isset(e));
                self.asked.push(match asked {
                    Some(Expr::Var(v)) => v,
                    _ => String::new(),
                });
                match set {
                    Some(c) => format!("{{% if {c} %}}"),
                    None => "{% if false %}".to_owned(),
                }
            }
            "empty" if args.is_some() => {
                self.stack.push("empty");
                match self
                    .parse_expr(&a)
                    .and_then(|e| self.isset(&e).zip(self.quietly(&e)))
                {
                    Some((set, v)) => format!("{{% if not ({set}) or not ({v})|php_truthy %}}"),
                    None => "{% if false %}".to_owned(),
                }
            }
            "else" => {
                // What `@isset` asked for isn't set there.
                if self.stack.last() == Some(&"isset")
                    && let Some(asked) = self.asked.last_mut()
                {
                    asked.clear();
                }
                "{% else %}".to_owned()
            }
            "empty" => {
                // `@empty` inside `@forelse`.
                "{% else %}".to_owned()
            }
            "endif" | "endunless" | "endisset" | "endempty" => {
                if self.stack.pop() == Some("isset") {
                    self.asked.pop();
                }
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
                self.loops.pop();
                self.items.pop();
                "{% endfor %}".to_owned()
            }
            "csrf" => "{{ csrf_field() }}".to_owned(),
            "props" if self.mode.component && self.props.is_none() && self.stack.is_empty() => {
                self.read_props(&a)
            }
            "selected" | "checked" | "disabled" | "readonly" | "required" if args.is_some() => {
                match self.cond_source(&a) {
                    Some(c) => format!("{{% if {c} %}}{name}{{% endif %}}"),
                    None => String::new(),
                }
            }
            "auth" | "guest" if a.is_empty() => {
                self.stack
                    .push(if name == "auth" { "auth" } else { "guest" });
                if !self.needs_user() {
                    return "{% if false %}".to_owned();
                }
                let is = if name == "auth" { "is not" } else { "is" };
                format!("{{% if php_user() {is} none %}}")
            }
            "endauth" | "endguest" if self.stack.last() == Some(&&name[3..]) => {
                self.stack.pop();
                "{% endif %}".to_owned()
            }
            // `@can('update', $post)`: `Gate::allows()`, which the handler asks.
            "can" | "cannot" => {
                self.stack
                    .push(if name == "can" { "can" } else { "cannot" });
                let not = if name == "can" { "" } else { "not " };
                match self.can_call(&a) {
                    Some(given) => format!("{{% if {not}{given} %}}"),
                    None => "{% if false %}".to_owned(),
                }
            }
            "endcan" | "endcannot" if self.stack.last() == Some(&&name[3..]) => {
                self.stack.pop();
                "{% endif %}".to_owned()
            }
            "error" => match self.parse_expr(&a) {
                Some(Expr::Str(field)) => {
                    self.stack.push("error");
                    self.scoped.push("message".to_owned());
                    self.reads_errors();
                    let field = jinja_str(&field);
                    format!(
                        "{{% if php_errors(\"has\", {field}) %}}{{% with message = php_errors(\"first\", {field}) %}}"
                    )
                }
                _ => {
                    self.stack.push("error");
                    self.scoped.push("message".to_owned());
                    self.gap(
                        GapClass::NotYet,
                        "@error with a computed field or a named bag",
                        a.clone(),
                    );
                    "{% if false %}{% with message = none %}".to_owned()
                }
            },
            "enderror" if self.stack.last() == Some(&"error") => {
                self.stack.pop();
                self.scoped.pop();
                "{% endwith %}{% endif %}".to_owned()
            }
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
            "json" => match self.written_source(&a) {
                Some(j) => format!("{{{{ ({j})|php_json|safe }}}}"),
                None => String::new(),
            },
            // `Js::from($x)->toHtml()`, unescaped: a string in single quotes, other values as
            // JavaScript (`php_js`).
            "js" => match self.written_source(&a) {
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
                    return match self.printed_source(&value, "php_line") {
                        Some((j, php)) => {
                            format!("{{% block {block} %}}{{{{ ({j})|{php} }}}}{{% endblock %}}")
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
            // Laravel's `Vite::fonts` (`src/views.rs` `php_fonts`): the families asked for only
            // matter to a build that has fonts.
            "fonts" => {
                self.result.uses_vite = true;
                let text = |e: &Expr| matches!(e, Expr::Str(_));
                let read = a.is_empty()
                    || self.parse_expr(&a).is_some_and(|e| match &e {
                        Expr::Array(items) => items.iter().all(|i| text(&i.value)),
                        e => text(e),
                    });
                if !read {
                    self.gap(GapClass::NotYet, "@fonts with computed families", a);
                }
                "{{ php_fonts() }}".to_owned()
            }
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
                match self.printed_source(&format!("{function}({a})"), "php_text") {
                    Some((j, php)) => format!("{{{{ ({j})|{php}|safe }}}}"),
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
        let dated = std::mem::take(&mut self.dated);
        let (Expr::Var(var), Some(registry)) = (object, self.calls.as_deref_mut()) else {
            return None;
        };
        let call = ViewCall {
            var: var.clone(),
            method: method.to_owned(),
            args: args.to_vec(),
            dated,
        };
        let key = format!("{var}->{method}({args:?})");
        let n = match self.own_calls.get(&key) {
            Some(n) => {
                registry[*n].dated &= dated;
                *n
            }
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
            let from = self.origins(value);
            self.php_from.entry(name.clone()).or_default().extend(from);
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
        let written = subject.trim().to_owned();
        let parsed = self.parse_expr(&written);
        let over = parsed.as_ref().and_then(|e| self.path_of(e));
        let from = match &parsed {
            Some(e) => self.origins(e),
            None => Origins::new(),
        };
        let items = view_origin::read(&from, &Step::Item);
        self.result.loops.push(Loop {
            line: self.line(),
            written,
            over: from,
        });
        let subject = match &parsed {
            Some(Expr::Var(v)) if self.is_page(v) => Some(self.page_read(v, "items")),
            Some(e) => self.jinja(e),
            None => None,
        };
        self.loops.push(over);
        let vars = vars.trim();
        let (key, value) = match vars.split_once("=>") {
            Some((k, v)) => (Some(k.trim()), v.trim()),
            None => (None, vars),
        };
        let var = |s: &str| s.trim_start_matches('$').to_owned();
        let value = var(value);
        self.loop_vars.push(value.clone());
        self.items.push(items.clone());
        self.result.sets.insert(value.clone());
        self.gives(&value, items);
        if let Some(k) = key {
            self.result.sets.insert(var(k));
            self.gives(&var(k), one(Origin::Plain));
            self.scoped.push(var(k));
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
            let from = self.origins(&e.value);
            self.gives(k, from);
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

    /// An expression the view prints, and the filter that prints it ([`Self::printer`]).
    fn printed_source(&mut self, src: &str, line: &'static str) -> Option<(String, &'static str)> {
        let e = self.parse_expr(src)?;
        Some((self.jinja(&e)?, self.printer(&e, line)))
    }

    /// The filter that prints `e`: `line` for `__($key)` whose key may name a group of lines, PHP's
    /// error (`php_line` where Blade escapes it, `php_text` where PHP converts it). An error page's
    /// own lines stay with `php`: the page isn't rendered through `crate::views::render`.
    fn printer(&mut self, e: &Expr, line: &'static str) -> &'static str {
        let Expr::Call(name, args) = e else {
            return "php";
        };
        let line = match (name.as_str(), args.first().map(|a| &a.value)) {
            ("__" | "trans" | "trans_choice", Some(Expr::Str(key)))
                if !self.words.is_some_and(|app| app.names_group(key)) =>
            {
                return "php";
            }
            ("__" | "trans", Some(_)) => line,
            // `php_trans_choice` raises its own.
            ("trans_choice", Some(_)) => "php",
            _ => return "php",
        };
        if self.mode.error_view || self.mode.no_lang {
            return "php";
        }
        self.result.raises = true;
        line
    }

    /// An expression the view writes as JSON.
    fn written_source(&mut self, src: &str) -> Option<String> {
        let e = self.parse_expr(src)?;
        self.write_json(&e);
        self.jinja(&e)
    }

    /// Notes each value in `e` that JSON of `e` can hold.
    fn write_json(&mut self, e: &Expr) {
        if matches!(e, Expr::Var(_) | Expr::Prop { .. }) {
            let path = self.path_of(e).unwrap_or_default();
            self.result.written.insert(path);
            return;
        }
        crate::php::for_each_child(e, &mut |c| self.write_json(c));
    }

    /// A condition: PHP truthiness.
    fn cond_source(&mut self, src: &str) -> Option<String> {
        let e = self.parse_expr(src)?;
        self.cond(&e)
    }

    fn cond(&mut self, e: &Expr) -> Option<String> {
        let j = self.date(e)?;
        Some(if is_boolean(e) {
            j
        } else {
            format!("({j})|php_truthy")
        })
    }

    /// A value whose use is right for a date too: a date method's object, a condition, what is
    /// compared with null.
    fn date(&mut self, e: &Expr) -> Option<String> {
        self.dated =
            matches!(e, Expr::MethodCall { object, .. } if matches!(&**object, Expr::Var(_)));
        let date = self.jinja(e);
        self.dated = false;
        date
    }

    /// The two sides of a comparison; a date compared with null is there or not.
    fn sides(&mut self, l: &Expr, r: &Expr) -> Option<(String, String)> {
        let left = if *r == Expr::Null {
            self.date(l)?
        } else {
            self.jinja(l)?
        };
        let right = if *l == Expr::Null {
            self.date(r)?
        } else {
            self.jinja(r)?
        };
        Some((left, right))
    }

    /// `isset(...)`: defined and not null.
    fn isset(&mut self, e: &Expr) -> Option<String> {
        self.asked.push(match e {
            Expr::Var(v) => v.clone(),
            _ => String::new(),
        });
        let j = self.quietly(e);
        self.asked.pop();
        let j = j?;
        Some(format!("({j} is defined and {j} is not none)"))
    }

    /// `e` where PHP reads through a null without an error.
    fn quietly(&mut self, e: &Expr) -> Option<String> {
        let was = std::mem::replace(&mut self.quiet, true);
        let j = self.jinja(e);
        self.quiet = was;
        j
    }

    /// `o`, what `object` converted to, before `read` is read of it: a property, a method (`x()`)
    /// or an offset (`[]`). PHP fails there when it is null, where a template goes on with nothing.
    /// An item of a loop may be null too. Where PHP reads through a null, a template still fails on
    /// what wasn't there at all (`php_quiet`).
    fn held(&self, object: &Expr, o: &str, read: &str) -> String {
        let may_be_null = match object {
            Expr::Var(v) => {
                let given = self.mode.component
                    && matches!(v.as_str(), "slot" | "attributes" | "component");
                !given
            }
            Expr::Prop { .. } => true,
            Expr::Index(..) if self.quiet => true,
            _ => o == "php_user()" || read.ends_with("()"),
        };
        if !may_be_null {
            o.to_owned()
        } else if self.quiet {
            format!("php_quiet({o})")
        } else {
            format!("php_held({o}, {})", jinja_str(read))
        }
    }

    /// `read`, which goes on from `object`: a null before a `?->` in it ends the whole chain.
    fn short(&mut self, object: &Expr, read: String) -> Option<String> {
        let start = match cut(object) {
            Some(start) if !self.quiet => self.jinja(start)?,
            _ => return Some(read),
        };
        Some(format!(
            "({read} if ({start} is defined and {start} is not none) else none)"
        ))
    }

    /// A PHP expression as a MiniJinja expression.
    fn jinja(&mut self, e: &Expr) -> Option<String> {
        // `isset()` and `??` excuse a chain of reads, not what a call or an operator in it does.
        if self.quiet && !matches!(e, Expr::Var(_) | Expr::Prop { .. } | Expr::Index(..)) {
            self.quiet = false;
            let j = self.jinja(e);
            self.quiet = true;
            return j;
        }
        Some(match e {
            Expr::Str(s) => jinja_str(s),
            Expr::Int(i) => i.to_string(),
            Expr::Float(f) => format!("{f:?}"),
            Expr::Bool(b) => b.to_string(),
            Expr::Null => "none".to_owned(),
            Expr::Var(v) if self.is_page(v) => {
                self.gap(
                    GapClass::NotYet,
                    "a paginator used as a value in a view",
                    format!("`${v}`"),
                );
                return None;
            }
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
                    if ![&self.loop_vars, &self.scoped]
                        .iter()
                        .any(|s| s.contains(v))
                        && !self.php_vars.contains(v)
                    {
                        self.result.free.insert(v.clone());
                        if !self.asked.contains(v) {
                            self.result.bare.insert(v.clone());
                        }
                    }
                    v.clone()
                }
            }
            Expr::Prop {
                object,
                name,
                nullsafe,
            } => {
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
                match self.path_of(e) {
                    Some(path) => {
                        self.result.paths.insert(path);
                    }
                    None => {
                        self.result.untraced.insert(name.clone());
                    }
                }
                // `$post->status->value` of a column cast to an enum.
                let strict = !nullsafe && !self.quiet;
                if let Some(read) = self.enum_read(object, name, strict) {
                    return self.short(object, read?);
                }
                if let Expr::Var(v) = &**object {
                    self.result.reads.insert((v.clone(), name.clone()));
                }
                self.result.props.insert(name.clone());
                let whole = (VIEW_USER.to_owned(), WHOLE_USER.to_owned());
                let whole_before = self.result.reads.contains(&whole);
                let o = self.jinja(object)?;
                if o == "php_user()" {
                    if !whole_before {
                        self.result.reads.remove(&whole);
                    }
                    self.result
                        .reads
                        .insert((VIEW_USER.to_owned(), name.clone()));
                }
                let o = if *nullsafe && !self.quiet {
                    o
                } else {
                    self.held(object, &o, name)
                };
                return self.short(object, format!("{o}.{name}"));
            }
            Expr::Index(arr, Some(key)) => {
                if let Expr::Str(k) = &**key {
                    self.result.props.insert(k.clone());
                }
                let o = self.jinja(arr)?;
                let o = self.held(arr, &o, "[]");
                let was = std::mem::replace(&mut self.quiet, false);
                let k = self.jinja(key);
                self.quiet = was;
                return self.short(arr, format!("{o}[{}]", k?));
            }
            Expr::Interp(parts) => {
                let mut out = Vec::new();
                for p in parts {
                    let j = self.jinja(p)?;
                    out.push(format!("({j})|{}", self.printer(p, "php_text")));
                }
                format!("({})", out.join(" ~ "))
            }
            Expr::Binary(BinOp::Concat, l, r) => {
                let (left, right) = (self.jinja(l)?, self.jinja(r)?);
                let (l, r) = (self.printer(l, "php_text"), self.printer(r, "php_text"));
                format!("(({left})|{l} ~ ({right})|{r})")
            }
            Expr::Binary(BinOp::Coalesce, l, r) => {
                let set = self.isset(l)?;
                self.asked.push(match &**l {
                    Expr::Var(v) => v.clone(),
                    _ => String::new(),
                });
                let l = self.quietly(l);
                self.asked.pop();
                let l = l?;
                let r = self.jinja(r)?;
                format!("({l} if {set} else {r})")
            }
            Expr::Binary(op @ (BinOp::Identical | BinOp::NotIdentical), l, r) => {
                let o = if *op == BinOp::Identical { "==" } else { "!=" };
                let (l2, r2) = self.sides(l, r)?;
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
            Expr::Binary(
                op @ (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::NotEq),
                l,
                r,
            ) => {
                let o = match op {
                    BinOp::Eq => "==",
                    BinOp::NotEq => "!=",
                    BinOp::Lt => "<",
                    BinOp::Le => "<=",
                    BinOp::Gt => ">",
                    _ => ">=",
                };
                self.result.compares.insert((leaves(l), leaves(r)));
                let (l, r) = self.sides(l, r)?;
                format!("php_compare(\"{o}\", {l}, {r})")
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
                format!("php_arith(\"{o}\", {}, {})", self.jinja(l)?, self.jinja(r)?)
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
                let v = self.quietly(x)?;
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
                nullsafe,
            } => {
                let described = crate::body::describe(e);
                if let Expr::Var(v) = &**object
                    && self.is_page(v)
                {
                    return self.page_method(v, method, args, &described);
                }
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
                if matches!(&**object, Expr::Var(v) if v == "errors")
                    && !self.loop_vars.iter().any(|v| v == "errors")
                {
                    let known = matches!(
                        (method.as_str(), args.len()),
                        (
                            "any" | "isEmpty" | "isNotEmpty" | "all" | "count" | "first",
                            0
                        ) | ("has" | "first" | "get", 1)
                    );
                    let field = match args.first() {
                        None => String::new(),
                        Some(a) if known && a.name.is_none() && !a.spread => {
                            format!(", {}", self.jinja(&a.value)?)
                        }
                        Some(_) => String::new(),
                    };
                    if known {
                        self.reads_errors();
                        return Some(format!("php_errors(\"{method}\"{field})"));
                    }
                }
                if matches!(&**object, Expr::Call(f, a) if f == "auth" && a.is_empty())
                    && args.is_empty()
                    && let Some(user) = self.user_call(method)
                {
                    return Some(user);
                }
                if matches!(&**object, Expr::Call(f, a) if f == "session" && a.is_empty())
                    && let ("get" | "has", [key]) = (method.as_str(), args.as_slice())
                    && let Expr::Str(key) = &key.value
                {
                    let value = self.session(key);
                    return Some(if method == "has" {
                        format!("({value} is not none)")
                    } else {
                        value
                    });
                }
                if matches!(&**object, Expr::Call(f, a) if f == "app" && a.is_empty())
                    && matches!(method.as_str(), "getLocale" | "currentLocale" | "isLocale")
                {
                    return self.locale_call(method, args);
                }
                if matches!(&**object, Expr::Call(f, a) if f == "app" && a.is_empty())
                    && method == "version"
                    && args.is_empty()
                    && let Some(version) = self.components.and_then(|c| c.laravel())
                {
                    return Some(jinja_str(&version));
                }
                if matches!(&**object, Expr::Call(f, a) if f == "request" && a.is_empty())
                    && matches!(method.as_str(), "input" | "query")
                    && let Some(asked) = self.request_call(method, args)
                {
                    return Some(asked);
                }
                if args.is_empty() {
                    let what = format!("{method}()");
                    if let Some(read) = self.enum_read(object, &what, !nullsafe) {
                        return self.short(object, read?);
                    }
                    if let Expr::Var(v) = &**object
                        && let Some(at) = self.loop_vars.iter().rposition(|l| l == v)
                        && let Some(Some((over, path))) = self.loops.get(at)
                        && path.is_empty()
                    {
                        self.result.cases.insert((over.clone(), what.clone()));
                        return Some(format!("{v}[{}]", jinja_str(&what)));
                    }
                }
                match (method.as_str(), args.len()) {
                    ("diffForHumans", 0) => {
                        self.result.uses_locale = true;
                        let date = self.date(object)?;
                        let read = format!("php_diff_for_humans({date}, php_locale(), {nullsafe})");
                        return self.short(object, read);
                    }
                    ("toIso8601String", 0) => {
                        let date = self.date(object)?;
                        let read = if *nullsafe {
                            format!(
                                "(({date})|php_iso8601 if ({date} is defined and {date} is not none) else none)"
                            )
                        } else {
                            let date = self.held(object, &date, "toIso8601String()");
                            format!("({date})|php_iso8601")
                        };
                        return self.short(object, read);
                    }
                    ("format", 1) => match crate::php::Expr::positional(args, 0) {
                        Some(Expr::Str(f)) => {
                            if let Some(c) = f.chars().find(|c| {
                                c.is_ascii_alphabetic()
                                    && !crate::body::app::PHP_DATE_LETTERS.contains(*c)
                            }) {
                                self.gap(
                                    GapClass::NotYet,
                                    "date format letter not translated yet",
                                    format!("`{c}` in `{f}`"),
                                );
                                return None;
                            }
                            let date = self.date(object)?;
                            let read = format!("php_date({date}, {}, {nullsafe})", jinja_str(f));
                            return self.short(object, read);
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
                self.write_json(arg);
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
            Expr::StaticCall {
                class,
                method,
                args,
            } if class
                .trim_start_matches('\\')
                .trim_start_matches("Illuminate\\Support\\Facades\\")
                == "Auth"
                && args.is_empty()
                && matches!(method.as_str(), "user" | "id" | "check" | "guest") =>
            {
                return self.user_call(method);
            }
            Expr::StaticCall {
                class,
                method,
                args,
            } if class
                .trim_start_matches('\\')
                .trim_start_matches("Illuminate\\Support\\Facades\\")
                == "Route"
                && method == "has"
                && matches!(args.as_slice(), [a] if matches!(a.value, Expr::Str(_))) =>
            {
                matches!(&args[0].value, Expr::Str(n) if self.routes.contains_key(n)).to_string()
            }
            // `Str::limit($text, $limit, $end)`.
            Expr::StaticCall {
                class,
                method,
                args,
            } if matches!(
                class.trim_start_matches('\\'),
                "Str" | "Illuminate\\Support\\Str"
            ) && method == "limit"
                && matches!(args.len(), 1..=3)
                && args.iter().all(|a| a.name.is_none() && !a.spread)
                && args
                    .get(1)
                    .is_none_or(|a| matches!(a.value, Expr::Int(n) if n >= 0))
                && args.get(2).is_none_or(|a| matches!(a.value, Expr::Str(_))) =>
            {
                let text = self.jinja(&args[0].value)?;
                let limit = match args.get(1).map(|a| &a.value) {
                    Some(Expr::Int(n)) => *n,
                    _ => 100,
                };
                let end = match args.get(2).map(|a| &a.value) {
                    Some(Expr::Str(end)) => end.as_str(),
                    _ => "...",
                };
                format!("php_limit({text}, {limit}, {})", jinja_str(end))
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

    /// `auth()->user()` and the calls that ask whether there is one, from the user the handler
    /// passes.
    fn user_call(&mut self, method: &str) -> Option<String> {
        let out = match method {
            "user" => "php_user()",
            "check" => "(php_user() is not none)",
            "guest" => "(php_user() is none)",
            _ => return None,
        };
        if !self.needs_user() {
            return None;
        }
        if method == "user" {
            // A property read of it takes this back.
            self.result
                .reads
                .insert((VIEW_USER.to_owned(), WHOLE_USER.to_owned()));
        }
        Some(out.to_owned())
    }

    /// The handler passes the user; an error page has none to read it from.
    fn needs_user(&mut self) -> bool {
        if self.mode.error_view {
            self.gap(
                GapClass::NotYet,
                "the logged-in user in an error view",
                String::new(),
            );
            return false;
        }
        self.result.uses_user = true;
        true
    }

    /// The handler's variable that `e` starts at, and the properties read from it, a loop's
    /// variable being an item of what the loop runs over.
    fn path_of(&self, e: &Expr) -> Option<(String, String)> {
        match e {
            Expr::Var(v) => {
                if let Some(at) = self.loop_vars.iter().rposition(|l| l == v) {
                    return self.loops.get(at)?.clone();
                }
                let own =
                    self.mode.component || self.scoped.contains(v) || self.php_vars.contains(v);
                (!own).then(|| (v.clone(), String::new()))
            }
            Expr::Prop { object, name, .. } => {
                let (var, path) = self.path_of(object)?;
                let dot = if path.is_empty() { "" } else { "." };
                Some((var, format!("{path}{dot}{name}")))
            }
            _ => None,
        }
    }

    /// Notes where a variable the view sets comes from.
    fn gives(&mut self, name: &str, from: Origins) {
        let given = self.result.given.entry(name.to_owned()).or_default();
        given.extend(from);
    }

    /// Where the value of `e` comes from.
    fn origins(&self, e: &Expr) -> Origins {
        match e {
            Expr::Str(_)
            | Expr::Int(_)
            | Expr::Float(_)
            | Expr::Bool(_)
            | Expr::Null
            | Expr::Interp(_)
            | Expr::Isset(_)
            | Expr::Empty(_)
            | Expr::Unary(..) => one(Origin::Plain),
            Expr::Var(v) => {
                if let Some(at) = self.loop_vars.iter().rposition(|l| l == v) {
                    return self.items.get(at).cloned().unwrap_or_default();
                }
                if self.scoped.contains(v) {
                    return one(Origin::Plain);
                }
                if let Some(from) = self.php_from.get(v) {
                    return from.clone();
                }
                let own = ["slot", "attributes", "component", "errors"].contains(&v.as_str());
                one(if self.mode.component && own {
                    Origin::Object
                } else {
                    Origin::Given(v.clone(), Vec::new())
                })
            }
            Expr::Prop { object, name, .. } => {
                view_origin::read(&self.origins(object), &Step::Property(name.clone()))
            }
            Expr::Index(of, key) => {
                let step = match key.as_deref() {
                    Some(Expr::Str(key)) => Step::Key(key.clone()),
                    _ => Step::Item,
                };
                view_origin::read(&self.origins(of), &step)
            }
            Expr::Array(items) => {
                let mut held = Origins::new();
                for i in items {
                    let from = self.origins(&i.value);
                    held.extend(if i.spread {
                        view_origin::read(&from, &Step::Item)
                    } else {
                        from
                    });
                }
                one(Origin::Items(held))
            }
            Expr::Binary(BinOp::Coalesce, l, r) => {
                let mut from = self.origins(l);
                from.extend(self.origins(r));
                from
            }
            Expr::Binary(..) => one(Origin::Plain),
            Expr::Ternary {
                cond,
                then,
                otherwise,
            } => {
                let mut from = self.origins(then.as_deref().unwrap_or(cond));
                from.extend(self.origins(otherwise));
                from
            }
            // `old($key, $default)`.
            Expr::Call(name, args) if name == "old" => {
                let mut from = one(Origin::Plain);
                if let Some(default) = args.get(1) {
                    from.extend(self.origins(&default.value));
                }
                from
            }
            Expr::MethodCall { object, method, .. }
                if method == "user"
                    && matches!(&**object, Expr::Call(f, a) if f == "auth" && a.is_empty()) =>
            {
                one(Origin::Object)
            }
            Expr::StaticCall { class, method, .. }
                if method == "user" && crate::names::basename(class) == "Auth" =>
            {
                one(Origin::Object)
            }
            // The other calls a view makes give text, a number or a list: a model's method that
            // gives a model is a gap of its own.
            Expr::Call(..) | Expr::MethodCall { .. } | Expr::StaticCall { .. } => {
                one(Origin::Plain)
            }
            // `jinja()` names what it is as a gap.
            _ => Origins::new(),
        }
    }

    /// Whether `$name` is a paginator here.
    fn is_page(&self, name: &str) -> bool {
        let own = [&self.loop_vars, &self.scoped]
            .iter()
            .any(|s| s.iter().any(|v| v == name));
        self.pages.contains(name) && !own && !self.php_vars.contains(name)
    }

    /// What the handler's paginator (`page_view`) has under `key`.
    fn page_read(&mut self, var: &str, key: &str) -> String {
        self.result.free.insert(var.to_owned());
        format!("{var}[{}]", jinja_str(key))
    }

    /// `{{ $posts->links() }}`: Laravel's own view of the links, with what
    /// `LengthAwarePaginator::render()` or `Paginator::render()` gives it.
    fn page_links(&mut self, e: &Expr) -> Option<String> {
        let Expr::MethodCall {
            object,
            method,
            args,
            ..
        } = e
        else {
            return None;
        };
        let Expr::Var(v) = &**object else {
            return None;
        };
        if method != "links" || !args.is_empty() || !self.is_page(v) {
            return None;
        }
        let elements = self.page_read(v, "elements");
        for own in ["paginator", "elements"] {
            self.result.sets.insert(own.to_owned());
            self.gives(own, one(Origin::Plain));
        }
        let mut parts = Vec::new();
        for view in ["tailwind", "simple-tailwind"] {
            let name = format!("{PAGINATION}{view}");
            parts.push(format!(
                "{{% with paginator = {v}, elements = {elements} %}}{{% include {} %}}{{% endwith %}}",
                jinja_str(&pagination_file(view))
            ));
            self.result.views.push(name);
        }
        Some(format!(
            "{{% if ({elements} is not none) %}}{}{{% else %}}{}{{% endif %}}",
            parts[0], parts[1]
        ))
    }

    fn page_method(
        &mut self,
        var: &str,
        method: &str,
        args: &[php::Arg],
        described: &str,
    ) -> Option<String> {
        let read = |c: &mut Self, key: &str| c.page_read(var, key);
        if args.is_empty() {
            match method {
                "currentPage" => return Some(read(self, "current_page")),
                "perPage" => return Some(read(self, "per_page")),
                "firstItem" => return Some(read(self, "from")),
                "lastItem" => return Some(read(self, "to")),
                "previousPageUrl" => return Some(read(self, "previous_url")),
                "nextPageUrl" => return Some(read(self, "next_url")),
                "hasPages" => return Some(read(self, "has_pages")),
                "hasMorePages" => return Some(read(self, "has_more_pages")),
                "onFirstPage" => {
                    let page = read(self, "current_page");
                    return Some(format!("php_compare(\"<=\", {page}, 1)"));
                }
                "count" => return Some(format!("({})|length", read(self, "items"))),
                "isEmpty" => return Some(format!("(({})|length == 0)", read(self, "items"))),
                "isNotEmpty" => return Some(format!("(({})|length != 0)", read(self, "items"))),
                "total" | "lastPage" => {
                    self.result.counted_pages.insert(var.to_owned());
                    let key = if method == "total" {
                        method
                    } else {
                        "last_page"
                    };
                    return Some(read(self, key));
                }
                _ => {}
            }
        }
        self.gap(
            GapClass::NotYet,
            "this call on a paginator in a view",
            described.to_owned(),
        );
        None
    }

    /// What a view reads (`value`, `label()`) of `$model->column` when the column is cast to an
    /// enum, from its cases; `None` for any other value.
    fn enum_read(&mut self, object: &Expr, what: &str, strict: bool) -> Option<Option<String>> {
        let Expr::Prop { name: column, .. } = object else {
            return None;
        };
        if what != "value" && what != "name" && !what.ends_with("()") {
            return None;
        }
        let cast = self.components?.enum_column(column)?;
        let Some(cases) = cast.filter(|e| e.reads(what)) else {
            self.gap(
                GapClass::NotYet,
                "what a view reads of an enum isn't a literal of each case",
                format!("`->{column}->{what}`"),
            );
            return Some(None);
        };
        Some(self.enum_table(object, what, strict, &cases))
    }

    fn enum_table(
        &mut self,
        object: &Expr,
        what: &str,
        strict: bool,
        cases: &ViewEnum,
    ) -> Option<String> {
        let value = self.jinja(object)?;
        let mut table = Vec::new();
        for (backing, reads) in &cases.cases {
            table.push(format!(
                "[{}, {}]",
                self.jinja(backing)?,
                self.jinja(reads.get(what)?)?
            ));
        }
        Some(format!(
            "php_enum({value}, [{}], {}, {strict})",
            table.join(", "),
            jinja_str(what)
        ))
    }

    /// `@can($ability, $model)`: the ability by name, and one of the handler's variables or a class.
    fn can_call(&mut self, a: &str) -> Option<String> {
        let parsed = self.parse_expr(&format!("cognate_can({a})"))?;
        let why = match &parsed {
            Expr::Call(_, args)
                if matches!(args.len(), 1..=2)
                    && args.iter().all(|a| a.name.is_none() && !a.spread) =>
            {
                match (&args[0].value, args.get(1).map(|a| &a.value)) {
                    _ if self.mode.error_view => "in an error view",
                    (Expr::Str(ability), None) => {
                        return Some(self.ask_gate(format!("can.{ability}"), args));
                    }
                    (Expr::Str(ability), Some(Expr::ClassName(class))) => {
                        return Some(self.ask_gate(format!("can.{ability}.{class}"), args));
                    }
                    (Expr::Str(_), Some(Expr::Var(v)))
                        if self.mode.component
                            || self.loop_vars.contains(v)
                            || self.scoped.contains(v)
                            || self.php_vars.contains(v) =>
                    {
                        "about a variable the view itself sets"
                    }
                    (Expr::Str(ability), Some(Expr::Var(v))) => {
                        return Some(self.ask_gate(format!("can.{ability}.${v}"), args));
                    }
                    _ => "with these arguments",
                }
            }
            _ => "with these arguments",
        };
        self.gap(
            GapClass::NotYet,
            &format!("@can {why}"),
            format!("`@can({a})`"),
        );
        None
    }

    fn ask_gate(&mut self, key: String, args: &[php::Arg]) -> String {
        let call = Expr::StaticCall {
            class: "Illuminate\\Support\\Facades\\Gate".to_owned(),
            method: "allows".to_owned(),
            args: args.to_vec(),
        };
        self.ask(key, call)
    }

    /// What the handler computes for the view: `cognate_given(key)`.
    fn ask(&mut self, key: String, e: Expr) -> String {
        let given = format!("cognate_given({})", jinja_str(&key));
        self.result.asks.insert(key, AskedExpr(e));
        given
    }

    /// `request('search', $default)`, `request()->input('search')`: what the handler reads.
    fn request_call(&mut self, method: &str, args: &[php::Arg]) -> Option<String> {
        let literal = |a: &php::Arg| a.name.is_none() && !a.spread && is_literal(&a.value);
        if self.mode.error_view || !args.iter().all(literal) {
            return None;
        }
        let key = match args {
            [
                php::Arg {
                    value: Expr::Str(name),
                    ..
                },
            ] => format!("{method}.{name}"),
            [
                php::Arg {
                    value: Expr::Str(name),
                    ..
                },
                default,
            ] => format!("{method}.{name}.{:?}", default.value),
            _ => return None,
        };
        let call = Expr::MethodCall {
            object: Box::new(Expr::Call("request".to_owned(), Vec::new())),
            method: method.to_owned(),
            args: args.to_vec(),
            nullsafe: false,
        };
        Some(self.ask(key, call))
    }

    /// `$errors` or `@error`: what the previous request flashed.
    fn reads_errors(&mut self) {
        let line = self.line();
        self.result
            .flash
            .push((line, crate::flash::ERRORS_READ.to_owned()));
    }

    fn session(&mut self, key: &str) -> String {
        let line = self.line();
        self.result.flash.push((line, format!("session('{key}')")));
        format!("session({})", jinja_str(key))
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
            // `route('name', $parameters)`: an absolute URL, as `RouteUrlGenerator` writes it.
            "route" => {
                let Some(Expr::Str(n)) = php::Expr::positional(args, 0) else {
                    self.gap(
                        GapClass::NotYet,
                        "route() with a computed name in a view",
                        String::new(),
                    );
                    return None;
                };
                let Some(route) = self.routes.get(n.as_str()) else {
                    self.gap(
                        GapClass::NotYet,
                        "route() of a name the app doesn't have",
                        format!("`{n}`"),
                    );
                    return None;
                };
                let path = format!("/{}", route.uri.trim_start_matches('/'));
                if args.len() == 1 && !path.contains('{') {
                    return Some(format!("url({})", jinja_str(&path)));
                }
                if args.len() != 2 {
                    self.gap(
                        GapClass::NotYet,
                        "route() with these arguments in a view",
                        format!("`{n}`: `{}`", route.uri),
                    );
                    return None;
                }
                let keys: Vec<String> = route
                    .keys
                    .iter()
                    .map(|(p, k)| format!("{}: {}", jinja_str(p), jinja_str(k)))
                    .collect();
                let values = self.jinja(&args[1].value)?;
                let values = if matches!(args[1].value, Expr::Array(_)) {
                    values
                } else {
                    format!("[{values}]")
                };
                return Some(format!(
                    "php_route({}, {{{}}}, {values})",
                    jinja_str(&path),
                    keys.join(", ")
                ));
            }
            "session" => {
                if let [a] = args
                    && let Expr::Str(key) = &a.value
                {
                    return Some(self.session(key));
                }
                self.gap(
                    GapClass::NotYet,
                    "session() with these arguments in a view",
                    String::new(),
                );
                return None;
            }
            "request" => {
                if let Some(asked) = self.request_call("input", args) {
                    return Some(asked);
                }
                self.gap(
                    GapClass::NotYet,
                    "request() with these arguments in a view",
                    String::new(),
                );
                return None;
            }
            // `file_exists(public_path('build/manifest.json'))`, as Laravel's welcome page asks.
            "file_exists" => {
                if let [a] = args
                    && let Expr::Call(f, of) = &a.value
                    && f == "public_path"
                    && let [p] = of.as_slice()
                    && p.name.is_none()
                    && let Expr::Str(path) = &p.value
                {
                    return Some(format!("php_public_file({})", jinja_str(path)));
                }
                self.gap(
                    GapClass::NotYet,
                    "file_exists() of a computed path in a view",
                    String::new(),
                );
                return None;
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
            if name == "json_encode" {
                self.write_json(&a.value);
            }
            vals.push(self.jinja(&a.value)?);
        }
        Some(match (name, vals.as_slice()) {
            ("url" | "asset", [p]) => format!("url({p})"),
            ("count", [x]) => format!("({x})|length"),
            ("is_string", [x]) => format!("php_is(\"string\", {x})"),
            ("is_array", [x]) => format!("php_is(\"array\", {x})"),
            ("json_encode", [x]) => format!("({x})|php_json_plain"),
            ("e", [x]) => format!("php_e({x})"),
            ("nl2br", [x]) => format!("php_nl2br({x})"),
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

/// `new \Illuminate\Support\HtmlString($x)`: `$x`, which an echo prints as it is.
fn html_string_arg(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::New { class, args }
            if class.trim_start_matches('\\') == "Illuminate\\Support\\HtmlString"
                && args.len() == 1 =>
        {
            Expr::positional(args, 0)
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

/// The template of one of Laravel's own pagination views.
pub fn pagination_file(view: &str) -> String {
    view_file(&format!("vendor.pagination.{view}"))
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

/// A component tag's attribute.
enum Attribute {
    Text(String),
    /// Without a value: `true`.
    Flag,
    /// `:name="expression"`.
    Php(String),
}

/// A name a template's variable can have.
fn is_variable(name: &str) -> bool {
    !JINJA_RESERVED.contains(&name)
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A component tag's attributes, the index after its `>`, and whether it closes itself.
type TagAttributes = (Vec<(String, Attribute)>, usize, bool);

/// The attributes of a component tag from the end of its name.
fn tag_attributes(s: &str) -> Result<TagAttributes, String> {
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        i += s[i..].len() - s[i..].trim_start().len();
        let rest = &s[i..];
        if rest.starts_with("/>") {
            return Ok((out, i + 2, true));
        }
        if rest.starts_with('>') {
            return Ok((out, i + 1, false));
        }
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '-' | ':' | '.' | '_' | '@' | '$'))
            .collect();
        if name.is_empty() || name.starts_with('@') || name.starts_with("::") {
            let shown: String = rest.chars().take(20).collect();
            return Err(format!("an attribute like `{shown}`"));
        }
        i += name.len();
        // `:$name` is `:name="$name"`.
        if let Some(var) = name.strip_prefix(":$") {
            out.push((var.to_owned(), Attribute::Php(format!("${var}"))));
            continue;
        }
        let bound = name.strip_prefix(':');
        let Some(value) = s[i..].strip_prefix('=') else {
            if bound.is_some() || name.contains('$') {
                return Err(format!("the attribute `{name}` without a value"));
            }
            out.push((name, Attribute::Flag));
            continue;
        };
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
        let Some(quote) = quote else {
            return Err(format!("the attribute `{name}` without quotes"));
        };
        let Some(end) = value[1..].find(quote) else {
            return Err(format!("the attribute `{name}` isn't closed"));
        };
        let text = &value[1..1 + end];
        i += 1 + 1 + end + 1;
        match bound {
            Some(bound) => out.push((bound.to_owned(), Attribute::Php(text.to_owned()))),
            None if text.contains("{{") || text.contains("{!!") || text.contains('@') => {
                return Err(format!("the attribute `{name}` with Blade in its text"));
            }
            None => out.push((name, Attribute::Text(text.to_owned()))),
        }
    }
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
            "<title>{{ (php_held(note, \"title\").title)|php }}</title>\n{% if (open)|php_truthy %}<b>{{ (html)|php|safe }}</b>\n{% endif %}<i>@x</i>\n"
        );
        assert!(c.reads.contains(&("note".to_owned(), "title".to_owned())));
    }

    /// An app on a Laravel that compiles `if`, `endif` and what `has` adds, and registers `role`.
    struct Installed(&'static [&'static str]);

    impl ViewApp for Installed {
        fn component(&self, _tag: &str) -> Result<Component, String> {
            Err("none".to_owned())
        }
        fn compiles(&self, word: &str) -> Option<bool> {
            let word = word.to_lowercase();
            Some(["if", "endif"].contains(&&*word) || self.0.contains(&&*word))
        }
        fn registers(&self, word: &str) -> Option<bool> {
            Some(word == "role")
        }
    }

    /// A key that may name a group of lines prints through the filter that raises PHP's error.
    #[test]
    fn a_line_whose_key_may_name_a_group_raises() {
        struct Lines;
        impl ViewApp for Lines {
            fn component(&self, _tag: &str) -> Result<Component, String> {
                Err("none".to_owned())
            }
            fn names_group(&self, key: &str) -> bool {
                key == "web.pair"
            }
        }
        for (page, template, raises) in [
            (
                "{{ __('web.hi') }}",
                "{{ (php_trans(\"web.hi\"))|php }}",
                false,
            ),
            (
                "{{ __('web.pair') }}",
                "{{ (php_trans(\"web.pair\"))|php_line }}",
                true,
            ),
            ("{{ trans($k) }}", "{{ (php_trans(k))|php_line }}", true),
            ("{!! __($k) !!}", "{{ (php_trans(k))|php_text|safe }}", true),
            ("@lang($k)", "{{ (php_trans(k))|php_text|safe }}", true),
            (
                "{{ 'a'.__($k) }}",
                "{{ (((\"a\")|php ~ (php_trans(k))|php_text))|php }}",
                true,
            ),
            (
                "{{ trans_choice($k, 2) }}",
                "{{ (php_trans_choice(k, 2))|php }}",
                true,
            ),
        ] {
            let c = convert_with_calls(page, &BTreeMap::new(), &mut Vec::new(), &Lines);
            assert_eq!((&*c.template, c.raises), (template, raises), "{page}");
        }
    }

    #[test]
    fn a_word_is_a_directive_where_the_apps_blade_has_it() {
        let convert = |page: &str, has| {
            let mut calls = Vec::new();
            let c = convert_with_calls(page, &BTreeMap::new(), &mut calls, &Installed(has));
            let gaps: Vec<String> = c.gaps.iter().map(|g| g.construct.clone()).collect();
            (c.template, gaps.join(", "))
        };
        let kept = |page: &str| (page.to_owned(), String::new());
        for page in [
            "@media (min-width: 9px) { a }\n",
            "@example @Role @livewire a@b.com a@if.com x\n",
            "@@ @ a@@b @if::x\n",
        ] {
            assert_eq!(convert(page, &[]), kept(page));
        }
        // Laravel 13.49 compiles `@fonts`; 12.4 and 13.0 print it.
        assert_eq!(convert("  @fonts\n", &[]), kept("  @fonts\n"));
        assert_eq!(
            convert("  @fonts\n<p>", &["fonts"]),
            kept("  {{ php_fonts() }}<p>")
        );
        assert_eq!(
            convert("@fonts($x)", &["fonts"]).1,
            "@fonts with computed families"
        );
        // An escaped one loses the spaces before its parentheses.
        assert_eq!(
            convert("@@if ($x) @@media @@fonts @@@if\n", &["fonts"]),
            kept("@if($x) @media @fonts @@if\n")
        );
        // A method's name has no case, a registered one does.
        assert_eq!(
            convert("@If ($x)\na\n@endIf", &[]),
            kept("{% if (x)|php_truthy %}a\n{% endif %}")
        );
        assert_eq!(convert("@role('a')", &[]).1, "@role");
        assert_eq!(convert("@hasStack('a')", &["hasstack"]).1, "@hasStack");
        assert_eq!(convert("@later", &["later"]).1, "@later");
        // Nothing known of the app: a word some release compiles isn't printed.
        for (page, gap) in [
            ("@hasStack('a')", true),
            ("@livewire('a')", true),
            ("@media", false),
        ] {
            assert_eq!(!super::convert(page).gaps.is_empty(), gap, "{page}");
        }
    }

    #[test]
    fn a_view_starts_where_php_starts_it() {
        for (template, trimmed) in [
            (" \n\t<p> a\n", "<p> a\n"),
            ("<p>", "<p>"),
            ("\n", ""),
            ("\n{% extends \"a.html\" %}\n", "{% extends \"a.html\" %}\n"),
            (
                "{% set a = (a or \"b\") %}\n\n<p>",
                "{% set a = (a or \"b\") %}<p>",
            ),
            (
                "\n{% if a %}\n b{% endif %}\n",
                "{% filter php_ltrim %}{% if a %}\n b{% endif %}\n{% endfilter %}",
            ),
            (
                "{% set a = \"%}  \" %}<p>",
                "{% filter php_ltrim %}{% set a = \"%}  \" %}<p>{% endfilter %}",
            ),
        ] {
            assert_eq!(trim_start(template), trimmed, "{template:?}");
        }
    }

    #[test]
    fn a_property_of_the_user_isnt_the_whole_user() {
        let whole = (VIEW_USER.to_owned(), WHOLE_USER.to_owned());
        for (page, is) in [
            ("@auth\n{{ auth()->user()->name }}\n@endauth", false),
            ("{{ auth()->user() }}", true),
            ("{{ auth()->user()['tags'] }}", true),
            ("{{ auth()->user() }}{{ auth()->user()->name }}", true),
            ("{{ auth()->user()->name }}{{ auth()->user() }}", true),
        ] {
            let c = convert(page);
            assert!(c.uses_user, "{page}");
            assert_eq!(c.reads.contains(&whole), is, "{page}");
        }
        // Handed on, what is read of it isn't known here: it is whole, or the page a gap.
        for page in [
            "@include('card', ['user' => auth()->user()])",
            "<x-card :user=\"auth()->user()\" />",
            "@foreach ([auth()->user()] as $user)\n{{ $user->name }}\n@endforeach",
            "@php($user = auth()->user())\n{{ $user->name }}",
            "{{ json_encode(auth()->user()) }}",
            "{{ badge(auth()->user()) }}",
        ] {
            let c = convert(page);
            assert!(c.reads.contains(&whole) || !c.gaps.is_empty(), "{page}");
        }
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
            "{% if php_compare(\">\", php_held(n, \"total\").total, limit) %}a\n{% endif %}{{ ((\"x\" if php_compare(\"<=\", a, 3) else \"y\"))|php }}"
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
            "{{ ((php_quiet(php_quiet(note).user).name if (php_quiet(php_quiet(note).user).name is defined and php_quiet(php_quiet(note).user).name is not none) else \"nobody\"))|php }}"
        );
    }

    #[test]
    fn a_read_of_null_fails_where_php_does() {
        for (page, template) in [
            (
                "{{ $a->b->c }}",
                "{{ (php_held(php_held(a, \"b\").b, \"c\").c)|php }}",
            ),
            (
                "{{ $a->b['c'] }}",
                "{{ (php_held(php_held(a, \"b\").b, \"[]\")[\"c\"])|php }}",
            ),
            ("{{ $a?->b }}", "{{ (a.b)|php }}"),
            (
                "{{ $a?->b->c }}",
                "{{ ((php_held(a.b, \"c\").c if (a is defined and a is not none) else none))|php }}",
            ),
            (
                "{{ $a->b?->c->d }}",
                "{{ ((php_held(php_held(a, \"b\").b.c, \"d\").d if (php_held(a, \"b\").b is defined and php_held(a, \"b\").b is not none) else none))|php }}",
            ),
            (
                "{{ isset($a->b->c) ? 1 : 2 }}",
                "{{ ((1 if ((php_quiet(php_quiet(a).b).c is defined and php_quiet(php_quiet(a).b).c is not none)) else 2))|php }}",
            ),
            (
                "@foreach ($all as $a){{ $a->b }}@endforeach",
                "{% for a in (all)|php_values %}{{ (php_held(a, \"b\").b)|php }}{% endfor %}",
            ),
        ] {
            let c = convert(page);
            assert!(c.gaps.is_empty(), "{page}: {:?}", c.gaps);
            assert_eq!(c.template, template, "{page}");
        }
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
        let c = convert_error_view(source, true, None);
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert!(c.uses_locale);
        assert_eq!(c.views, vec!["errors::minimal".to_owned()]);
        assert_eq!(
            c.template,
            "{% extends \"errors::minimal.html\" %}\n\n{% block code %}{{ (exception.status)|php }}{% endblock %}{% block message %}{{ (php_trans((exception.message if (exception.message)|php_truthy else \"Forbidden\")))|php }}{% endblock %}"
        );
        // Without language files the key is the line.
        let c = convert_error_view(source, false, None);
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
            "<head>\n    {% set base = (php_quiet(cfg)[\"base\"] if (php_quiet(cfg)[\"base\"] is defined and php_quiet(cfg)[\"base\"] is not none) else \"/x\") %}    <link href=\"{{ (base)|php }}/a.css\">\n"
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
    fn a_loop_notes_where_what_it_goes_over_comes_from() {
        let given = |var: &str, steps: &[Step]| Origin::Given(var.to_owned(), steps.to_vec());
        let lantern = Step::Property("lantern".to_owned());
        for (page, over) in [
            ("@foreach ($tags as $t)\na\n@endforeach", given("tags", &[])),
            (
                "@foreach ($tag->lantern as $t)\na\n@endforeach",
                given("tag", std::slice::from_ref(&lantern)),
            ),
            (
                "@foreach (['a'] as $t)\na\n@endforeach",
                Origin::Items(one(Origin::Plain)),
            ),
            (
                "@php($rows = $tag->lantern)\n@foreach ($rows as $t)\na\n@endforeach",
                given("tag", &[lantern]),
            ),
            (
                "@foreach (auth()->user() as $t)\na\n@endforeach",
                Origin::Object,
            ),
        ] {
            let c = convert(page);
            assert!(c.gaps.is_empty(), "{page}: {:?}", c.gaps);
            assert_eq!(c.loops[0].over, one(over), "{page}");
        }
        let c =
            convert("@foreach ($tags as $tag)\n@foreach ($tag as $v)\na\n@endforeach\n@endforeach");
        assert_eq!(c.loops[1].over, one(given("tags", &[Step::Item])));
        assert_eq!(c.given["tag"], one(given("tags", &[Step::Item])));
    }

    #[test]
    fn a_component_is_a_macro_and_its_tag_a_call() {
        let find = |tag: &str| match tag {
            "card" => Ok(Component {
                view: "components.card".to_owned(),
                params: vec![("title".to_owned(), true)],
                slots: vec![("side".to_owned(), true)],
            }),
            _ => Err("its view isn't in the app".to_owned()),
        };
        let c = convert_component(
            "@props(['title' => 'None'])\n<b>{{ $title }}</b>{{ $slot }}\n",
            "components.card",
            &BTreeMap::new(),
            &find,
        );
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert!(c.template.starts_with("{% macro x_card("), "{}", c.template);
        assert!(c.template.ends_with("{% endmacro %}"), "{}", c.template);
        let mut calls = Vec::new();
        let c = convert_with_calls(
            "<x-card title=\"A\">\n  <i>{{ $a }}</i>\n</x-card>\nend",
            &BTreeMap::new(),
            &mut calls,
            &find,
        );
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        assert!(c.template.contains("x_card("), "{}", c.template);
        assert!(c.views.contains(&component_view("components.card")));
        let given = &c.tags[&component_view("components.card")];
        assert_eq!(given["title"], one(Origin::Plain));
        // A slot the component reads without a prop of its name: a tag may leave out the one it
        // asks for first.
        for (body, optional) in [
            ("@props([])@isset($side){{ $side }}@endisset", true),
            ("@props([]){{ $side ?? '' }}", true),
            (
                "@props([])@isset($side)<i>a</i>@else{{ $side }}@endisset",
                false,
            ),
            ("@props([])@isset($side)<i>a</i>@endisset{{ $side }}", false),
        ] {
            let c = convert_component(body, "components.card", &BTreeMap::new(), &find);
            assert!(c.gaps.is_empty(), "{:?}", c.gaps);
            assert_eq!(c.slots, vec![("side".to_owned(), optional)], "{body}");
        }
        // A component the app hasn't, and a tag that isn't closed.
        for source in ["<x-other>a</x-other>", "<x-card>a"] {
            let c = convert_with_calls(source, &BTreeMap::new(), &mut calls, &find);
            assert!(!c.gaps.is_empty(), "{source}");
        }
    }

    #[test]
    fn model_method_calls_read_the_handlers_values() {
        let none = |_: &str| Err("no components".to_owned());
        let mut calls = Vec::new();
        let c = convert_with_calls(
            "<title>{{ $note->summary() }}</title>{{ $note->summary() }}<b>{{ $note->tag('x', 2) }}</b>",
            &BTreeMap::new(),
            &mut calls,
            &none,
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
        let d = convert_with_calls(
            "{{ $note->summary() }}",
            &BTreeMap::new(),
            &mut calls,
            &none,
        );
        assert_eq!(d.template, "{{ (cognate_call(2))|php }}");
        // An item's method is the handler's to answer: only `X::cases()` has one.
        let mut calls = Vec::new();
        let c = convert_with_calls(
            "@foreach ($notes as $n)\n{{ $n->summary() }}\n@endforeach\n",
            &BTreeMap::new(),
            &mut calls,
            &none,
        );
        assert!(calls.is_empty());
        assert_eq!(
            c.cases,
            BTreeSet::from([("notes".to_owned(), "summary()".to_owned())])
        );
        // Not on a variable `@php` sets, or with computed arguments; without the
        // app's registry (an error view) a method call stays a gap.
        let mut calls = Vec::new();
        for source in [
            "@php($n = $note)\n{{ $n->summary() }}",
            "{{ $note->tag($x) }}",
            "{{ $note->summary()->upper() }}",
        ] {
            let c = convert_with_calls(source, &BTreeMap::new(), &mut calls, &none);
            assert!(!c.gaps.is_empty(), "{source}");
        }
        assert!(calls.is_empty());
        assert!(!convert("{{ $note->summary() }}").gaps.is_empty());
    }
}
