//! Laravel's HTML error pages: the page PHP renders for an HTTP exception on a request that
//! doesn't want JSON, converted for the generated app's error handler (`page` in
//! `src/errors.rs`).
//!
//! Laravel 13.45, `Illuminate/Foundation/Exceptions/Handler.php`:
//!
//! - `render` (705-733) answers the app's render callbacks first (`renderViaCallbacks`,
//!   818-831), an `AuthenticationException` and a `ValidationException` their own way, and any
//!   other error with `renderExceptionResponse` (840-845);
//! - that is JSON when `shouldReturnJson` (925-930: the app's `shouldRenderJsonWhen` callback, or
//!   `$request->expectsJson()`), else `prepareResponse` (952-965): an HTTP exception renders its
//!   view whatever `APP_DEBUG` says; any other error becomes an `HttpException(500)` with
//!   `APP_DEBUG` off, and PHP's debug page with it on;
//! - `renderHttpException` (1038-1056) renders `getHttpExceptionView` (1074-1089),
//!   `errors::<status>`, else `errors::<d>xx`, with `['errors' => new ViewErrorBag,
//!   'exception' => $e]`, the exception's status and its headers. Without a view, or when the
//!   view throws, `convertExceptionToResponse` (973-980): Symfony's `HtmlErrorRenderer` page,
//!   generated for the versions in [`SYMFONY`] (not where a view throws);
//! - the `errors` namespace is `registerErrorViewPaths` (1063-1066,
//!   `RegisterErrorViewPaths.php:15-22`): `<path>/errors` for every `view.paths` entry (the
//!   app's `resources/views/errors`), then Laravel's own `Exceptions/views`.
//!
//! The views are Laravel's (`401`, `402`, `403`, `404`, `419`, `429`, `500` and `503` extend
//! `minimal`; `layout` is there for apps), read from the app's `vendor/` or, without one, from the
//! copy of the major php-facts records (`generator.laravel`, [`bundle`]): Laravel 13.45's in
//! `templates/laravel/errors/`, and for Laravel 12 the same views with Laravel 12.76's
//! `minimal.blade.php` (`templates/laravel/errors/12/`), the one error view 12.76 and 13.45 don't
//! share (four class attributes) (MIT, laravel/framework). Without `vendor/` and without a major
//! the generator has a copy of, PHP's page for a view that differs between majors can't be known:
//! those pages answer 501 (`ErrorPages::refused`). The app's
//! own `resources/views/errors/*.blade.php` come first. Each is converted to MiniJinja
//! (`blade::convert_error_view`) and written to `resources/errors/`, which the generated app
//! registers as its `errors` view namespace (laravel-rust 0.1.4 `ViewConfig::namespace`,
//! laravel-rust-http `src/view/config.rs:46-69`), away from Laravel Rust's own `errors.<status>`
//! lookup (`src/errors/mod.rs:494-513`).
//!
//! Blade prints what a view that extends another prints outside its sections before the layout
//! (`compileExtends` puts the layout's `make()` in the footer, `CompilesLayouts.php:20-29`,
//! `BladeCompiler.php:503-507`), keeps the layout's last newline, and left-trims every view it
//! renders (`PhpEngine::evaluatePath`, `View/Engines/PhpEngine.php:62`); MiniJinja drops a child's
//! text outside its blocks and a template's last newline. The page carries the first two as
//! fixed text around the rendered template and left-trims the whole, so it is byte for byte
//! PHP's.

use std::collections::{BTreeMap, BTreeSet};

use crate::blade::{self, Converted};
use crate::exceptions::{JsonWhen, Output as Exceptions};
use crate::facts::Facts;
use crate::ir::{ErrorJson, ErrorPages};
use crate::report::{Gap, GapClass, Kind, Status, Unit};
use crate::view_files::Views;

/// Laravel's error views, inside the app.
pub const VENDOR_VIEWS: &str =
    "vendor/laravel/framework/src/Illuminate/Foundation/Exceptions/views";

/// The app's overrides (`resource_path('views')` is Laravel's `view.paths`).
const APP_VIEWS: &str = "resources/views/errors";

/// The generated crate's directory for the `errors` view namespace.
pub const CRATE_DIR: &str = "resources/errors";

/// Where the rules are, for gap locations.
const HANDLER: &str = "vendor/laravel/framework/src/Illuminate/Foundation/Exceptions/Handler.php";

/// Laravel 13.45's error views (MIT, laravel/framework), for an app without `vendor/`.
const BUNDLED: &[(&str, &str)] = &[
    (
        "401",
        include_str!("../templates/laravel/errors/401.blade.php"),
    ),
    (
        "402",
        include_str!("../templates/laravel/errors/402.blade.php"),
    ),
    (
        "403",
        include_str!("../templates/laravel/errors/403.blade.php"),
    ),
    (
        "404",
        include_str!("../templates/laravel/errors/404.blade.php"),
    ),
    (
        "419",
        include_str!("../templates/laravel/errors/419.blade.php"),
    ),
    (
        "429",
        include_str!("../templates/laravel/errors/429.blade.php"),
    ),
    (
        "500",
        include_str!("../templates/laravel/errors/500.blade.php"),
    ),
    (
        "503",
        include_str!("../templates/laravel/errors/503.blade.php"),
    ),
    (
        "layout",
        include_str!("../templates/laravel/errors/layout.blade.php"),
    ),
    (
        "minimal",
        include_str!("../templates/laravel/errors/minimal.blade.php"),
    ),
];

/// Laravel 12.76's error views where they differ from Laravel 13.45's (MIT, laravel/framework
/// v12.76.0): `minimal.blade.php` only, whose `<body>`, main `<div>`, `<h1>` and message `<div>`
/// classes differ (lines 19, 20, 23 and 27). Its sha256 and 13.45's are pinned by
/// `the_bundled_views_are_laravels_own`.
const BUNDLED_12: &[(&str, &str)] = &[(
    "minimal",
    include_str!("../templates/laravel/errors/12/minimal.blade.php"),
)];

/// The versions of symfony/error-handler and symfony/http-foundation, from the first up to, not
/// including, the last (major, minor), whose page and status texts are the generated
/// `symfony_page`'s: 7.2 to 8.1. 8.2 puts a nonce attribute on the page's `<style>`.
const SYMFONY: ((u32, u32), (u32, u32)) = ((7, 2), (8, 2));

/// The page's two files in symfony/error-handler, with their sha256: before the page's `viewport`
/// line (`SymfonyRules::error_page_viewport`) and with it.
const SYMFONY_FILES: [(&str, [&str; 2]); 2] = [
    (
        "vendor/symfony/error-handler/Resources/views/error.html.php",
        [
            "7e8a0ed53e476093df9a986aa0d7252a20d226c820f850cbcf833cf4df2765b9",
            "cefa9db2655d09d3ee76dd6991eb52368108e5c473465f636a14d46a31d37684",
        ],
    ),
    (
        "vendor/symfony/error-handler/Resources/assets/css/error.css",
        ["de2c3d0581c6ce1a88e5d33e4844f27ebf7296e8ee1fbb7b19fa023b8e145687"; 2],
    ),
];

/// Why Symfony's error page of this app isn't known to be the generated one; `None`: it is.
fn symfony_unproven(facts: &Facts) -> Option<String> {
    use sha2::Digest as _;
    for package in ["symfony/error-handler", "symfony/http-foundation"] {
        let Some(version) = package_version(facts, package) else {
            // Laravel 12 takes `^7.2.0`, all of whose versions are in the range; Laravel 13 takes
            // 8.2 too.
            if crate::csrf::laravel_major(facts) == Some(12) {
                continue;
            }
            return Some(format!(
                "neither the app's vendor/ nor its composer.lock says which `{package}` it runs"
            ));
        };
        let mut parts = version.trim_start_matches('v').splitn(3, '.');
        let mut number = || parts.next().and_then(|p| p.parse::<u32>().ok());
        let minor = number().zip(number());
        // A release, not a branch (`8.1.x-dev`).
        let release = parts
            .next()
            .is_some_and(|p| p.starts_with(|c: char| c.is_ascii_digit()));
        let known = release && minor.is_some_and(|m| m >= SYMFONY.0 && m < SYMFONY.1);
        if !known {
            return Some(format!(
                "the app runs `{package}` {version}, and the generator has the page of {}.{} up to, not including, {}.{}",
                SYMFONY.0.0, SYMFONY.0.1, SYMFONY.1.0, SYMFONY.1.1
            ));
        }
    }
    let viewport = crate::symfony_rules::read(facts).error_page_viewport;
    for (file, shas) in SYMFONY_FILES {
        if let Ok(bytes) = std::fs::read(facts.app_dir.join(file)) {
            let read: String = sha2::Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            if read != shas[usize::from(viewport)] {
                return Some(format!("`{file}` isn't Symfony's own"));
            }
        }
    }
    None
}

/// The version of a Composer package the app runs: `vendor/`'s, else the one composer.lock pins.
pub(crate) fn package_version(facts: &Facts, package: &str) -> Option<String> {
    crate::http_middleware::installed(&facts.app_dir, package).or_else(|| {
        let text = std::fs::read_to_string(facts.app_dir.join("composer.lock")).ok()?;
        let lock: serde_json::Value = serde_json::from_str(&text).ok()?;
        lock["packages"]
            .as_array()?
            .iter()
            .find(|p| p["name"] == package)?["version"]
            .as_str()
            .map(str::to_owned)
    })
}

/// The gap of an error view whose bytes depend on the Laravel major, for an app whose major the
/// generator has no copy of.
const UNPROVEN_MAJOR: &str = "Laravel's error view of a Laravel major the generator has no copy of";

/// The copy of Laravel's error views an app without `vendor/` gets, by the major php-facts
/// records.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Bundle {
    /// Laravel 13.45's views.
    Laravel13,
    /// Laravel 13.45's views with Laravel 12.76's [`BUNDLED_12`].
    Laravel12,
    /// No copy is proven for the app: a page whose view differs between majors answers 501, with
    /// why.
    Unproven(String),
}

/// The bundle by php-facts' major: 13 and 12 have their copies; another major, or none, gets
/// none ([`without_a_major`]).
fn bundle(facts: &Facts) -> Bundle {
    let version = facts.laravel_version.as_deref().unwrap_or("");
    match crate::csrf::laravel_major(facts) {
        Some(13) => Bundle::Laravel13,
        Some(12) => Bundle::Laravel12,
        Some(_) => Bundle::Unproven(format!(
            "php-facts records Laravel {version}, a major the generator has no copy of Laravel's error views for"
        )),
        None => without_a_major(),
    }
}

/// php-facts records no Laravel major (`generator.laravel`): the pages that depend on it answer
/// 501. (Returning `Bundle::Laravel13` here would give such an app Laravel 13.45's pages.)
fn without_a_major() -> Bundle {
    Bundle::Unproven(
        "php-facts records no Laravel version (`generator.laravel`); generate php-facts again with php/bin/cognate-facts, which records it".to_owned(),
    )
}

/// What the error pages became.
#[derive(Debug)]
pub struct Output {
    /// `None`: the app keeps Laravel Rust's own error pages (the unit says why).
    pub pages: Option<ErrorPages>,
    /// The converted templates: (crate path, template). Views of the app's own that the error
    /// views extend or include are in it too, under `resources/views/`.
    pub views: Vec<(String, String)>,
    pub unit: Unit,
    /// `None`: bootstrap/app.php changes how errors render in a way that isn't translated, and
    /// the app keeps Laravel Rust's own JSON too.
    pub json: Option<ErrorJson>,
}

/// Converts the error views PHP would render, by Laravel's rules, and says how the handler
/// decides on JSON (which doesn't depend on the views).
pub fn analyze(facts: &Facts, lang: bool, exceptions: &Exceptions) -> Output {
    let json = exceptions.pages_blocked.is_empty().then(|| ErrorJson {
        json_when: match &exceptions.json_when {
            JsonWhen::Translated(callback) => Some(callback.clone()),
            _ => None,
        },
        renders_itself: renders_itself(facts),
    });
    Output {
        json,
        ..pages(facts, lang, exceptions)
    }
}

fn pages(facts: &Facts, lang: bool, exceptions: &Exceptions) -> Output {
    let unit = Unit::new(Kind::ErrorPages, "error_pages", Status::Generated).file("src/errors.rs");
    let blocked = |mut unit: Unit, gaps: Vec<Gap>, why: &str| {
        unit.status = Status::Partial;
        unit.gaps = gaps;
        Output {
            pages: None,
            views: Vec::new(),
            unit: unit.reason(format!("Default error pages apply. {why}")),
            json: None,
        }
    };
    if !exceptions.pages_blocked.is_empty() {
        return blocked(
            unit,
            exceptions.pages_blocked.clone(),
            "bootstrap/app.php's `withExceptions` changes how errors render, and that part isn't translated",
        );
    }
    if let Some(gap) = view_paths_gap(facts) {
        return blocked(
            unit,
            vec![gap],
            "the app's `view.paths` isn't Laravel's default",
        );
    }

    let vendor = facts.app_dir.join(VENDOR_VIEWS).is_dir();
    let bundle = (!vendor).then(|| bundle(facts));
    let mut names: BTreeSet<String> = if vendor {
        blade_names(facts, VENDOR_VIEWS)
    } else {
        BUNDLED.iter().map(|(n, _)| (*n).to_owned()).collect()
    };
    let overrides = blade_names(facts, APP_VIEWS);
    names.extend(overrides.iter().cloned());
    let entries: Vec<String> = names.into_iter().filter(|n| is_entry(n)).collect();

    let mut walk = Walk {
        facts,
        vendor,
        bundle: bundle.clone(),
        lang,
        converted: BTreeMap::new(),
        views: Views::new(facts),
    };
    let mut gaps = Vec::new();
    let mut pages = Vec::new();
    let mut origins = BTreeMap::new();
    let mut converted = Vec::new();
    let mut refused = Vec::new();
    for name in &entries {
        let mut seen = BTreeSet::new();
        let mut view_gaps = walk.chain_gaps(name, &mut seen);
        if view_gaps.iter().any(|g| g.construct == UNPROVEN_MAJOR) {
            refused.push(name.clone());
        }
        let frame = if view_gaps.is_empty() {
            match walk.frame(name) {
                Ok(frame) => Some(frame),
                Err(gap) => {
                    view_gaps.push(gap);
                    None
                }
            }
        } else {
            None
        };
        if let Some((origin, _)) = walk.converted.get(name).and_then(Option::as_ref) {
            origins.insert(name.clone(), origin.clone());
        }
        if frame.is_some() {
            converted.push(name.clone());
        }
        pages.push((name.clone(), frame));
        for g in view_gaps {
            if !gaps.iter().any(|x: &Gap| {
                x.construct == g.construct && x.location == g.location && x.evidence == g.evidence
            }) {
                gaps.push(g);
            }
        }
    }

    // A status with neither `errors::<status>` nor `errors::<d>xx`: Symfony's page.
    let fallbacks: Vec<&str> = ["4xx", "5xx"]
        .into_iter()
        .filter(|c| !entries.iter().any(|n| n == c))
        .collect();
    let unproven_page = symfony_unproven(facts);
    if let Some(why) = &unproven_page
        && !fallbacks.is_empty()
    {
        let examples: Vec<&str> = fallbacks
            .iter()
            .map(|c| if *c == "4xx" { "405, 422" } else { "501, 502" })
            .collect();
        gaps.push(Gap {
            class: GapClass::NotYet,
            construct: "Symfony's error page for a status without an `errors::` view".to_owned(),
            location: Some(format!("{HANDLER}:1055")),
            evidence: format!(
                "The app has no `errors::{}` view. For statuses without a dedicated view ({}, ...), PHP uses `convertExceptionToResponse` (Handler.php:973-980, Symfony's `HtmlErrorRenderer`). The generated app keeps its framework's default page: {why}.",
                fallbacks.join("` or `errors::"),
                examples.join(", ")
            ),
            bridge: None,
        });
    }

    let renders_itself = renders_itself(facts);
    for class in &renders_itself {
        gaps.push(Gap {
            class: GapClass::NotYet,
            construct: "exception class with its own render()".to_owned(),
            location: facts.class_file(class),
            evidence: format!(
                "PHP uses the response from `{class}`'s `render()` method (Handler.php:709-715). The generated app keeps its framework's default page."
            ),
            bridge: None,
        });
    }

    // The templates: every `errors::` view converted without a gap, and the app's own views
    // they use; not a view only a refused page uses.
    let unproven = matches!(bundle, Some(Bundle::Unproven(_)));
    let mut views = Vec::new();
    for (name, c) in &walk.converted {
        if refused.contains(name) || (unproven && BUNDLED_12.iter().any(|(n, _)| n == name)) {
            continue;
        }
        if let Some((_, c)) = c
            && c.gaps.is_empty()
        {
            views.push((
                format!("{CRATE_DIR}/{}.html", name.replace('.', "/")),
                c.template.clone(),
            ));
        }
    }
    views.extend(walk.views.files());

    let json = match &exceptions.json_when {
        JsonWhen::Translated(_) => "the app's `shouldRenderJsonWhen` callback (bootstrap/app.php)",
        _ => "`$request->expectsJson()` (Laravel's default)",
    };
    let mut unit = unit
        .detail("views", &origins)
        .detail("converted", &converted)
        .detail("templates", CRATE_DIR)
        .detail("json_when", json)
        .reason(format!(
            "Laravel's error views come from {}; the app's `resources/views/errors` overrides come first",
            match &bundle {
                None => format!("the app's `{VENDOR_VIEWS}`"),
                Some(Bundle::Laravel13) => format!(
                    "Laravel 13.45's copy, for the Laravel {} php-facts records (no vendor/ directory to read the app's)",
                    facts.laravel_version.as_deref().unwrap_or("")
                ),
                Some(Bundle::Laravel12) => format!(
                    "Laravel 13.45's copy with Laravel 12.76's `minimal.blade.php`, for the Laravel {} php-facts records (no vendor/ directory to read the app's)",
                    facts.laravel_version.as_deref().unwrap_or("")
                ),
                Some(Bundle::Unproven(why)) => format!(
                    "Laravel 13.45's copy for the views Laravel 12 and 13 share (no vendor/ directory to read the app's); {why}, so the pages that extend `minimal` ({}) answer 501",
                    refused.join(", ")
                ),
            }
        ))
        .reason("The error page uses the last locale set by `App::setLocale` during the request, falling back to `config('app.locale')`.".to_owned());
    if !lang {
        unit = unit.reason("the app has no language files: `__($key)` in an error view prints its key, as PHP's translator does without a line".to_owned());
    }
    if !gaps.is_empty() {
        unit.status = Status::Partial;
    }
    unit.gaps = gaps;
    if converted.is_empty() && refused.is_empty() {
        return Output {
            pages: None,
            views: Vec::new(),
            unit: unit.reason(
                "No error view was converted. The generated app keeps its default error pages.",
            ),
            json: None,
        };
    }
    Output {
        pages: Some(ErrorPages {
            views: pages,
            lang,
            refused,
            symfony: unproven_page.is_none(),
        }),
        views,
        unit,
        json: None,
    }
}

/// `errors::<status>` or `errors::<d>xx`: the names `getHttpExceptionView` looks up.
fn is_entry(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 3
        && b[0].is_ascii_digit()
        && ((b[1].is_ascii_digit() && b[2].is_ascii_digit()) || &b[1..] == b"xx")
}

/// The `*.blade.php` files directly in a directory of the app, by view name.
fn blade_names(facts: &Facts, dir: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(facts.app_dir.join(dir)) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(stem) = name.strip_suffix(".blade.php")
                && e.path().is_file()
            {
                out.insert(stem.to_owned());
            }
        }
    }
    out
}

/// `config/view.php` with `paths` other than `[resource_path('views')]`.
fn view_paths_gap(facts: &Facts) -> Option<Gap> {
    let text = std::fs::read_to_string(facts.app_dir.join("config/view.php")).ok()?;
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if !compact.contains("'paths'=>") && !compact.contains("\"paths\"=>") {
        return None;
    }
    if compact.contains("'paths'=>[resource_path('views'),]")
        || compact.contains("'paths'=>[resource_path('views')]")
    {
        return None;
    }
    Some(Gap {
        class: GapClass::NotYet,
        construct: "view.paths other than resources/views".to_owned(),
        location: Some("config/view.php".to_owned()),
        evidence: "the `errors` namespace is `<path>/errors` for every view path (RegisterErrorViewPaths.php:15-22); only Laravel's default path is followed".to_owned(),
        bridge: None,
    })
}

struct Walk<'f> {
    facts: &'f Facts,
    vendor: bool,
    /// The bundled copy, for an app without `vendor/`.
    bundle: Option<Bundle>,
    lang: bool,
    /// `errors::` views by name: (where it comes from, converted), `None` when PHP has no such
    /// view.
    converted: BTreeMap<String, Option<(String, Converted)>>,
    /// The app's own views an error view extends or includes.
    views: Views<'f>,
}

impl Walk<'_> {
    /// An `errors::` view: the app's override, else Laravel's.
    fn view(&mut self, name: &str) -> Option<(String, Converted)> {
        if let Some(c) = self.converted.get(name) {
            return c.clone();
        }
        let rel = name.replace('.', "/");
        let app = format!("{APP_VIEWS}/{rel}.blade.php");
        let found = if let Ok(text) = std::fs::read_to_string(self.facts.app_dir.join(&app)) {
            Some((app, text))
        } else if self.vendor {
            let file = format!("{VENDOR_VIEWS}/{rel}.blade.php");
            std::fs::read_to_string(self.facts.app_dir.join(&file))
                .ok()
                .map(|text| (file, text))
        } else if self.bundle == Some(Bundle::Laravel12)
            && let Some((n, text)) = BUNDLED_12.iter().find(|(n, _)| *n == name)
        {
            Some((
                format!("templates/laravel/errors/12/{n}.blade.php"),
                (*text).to_owned(),
            ))
        } else {
            BUNDLED.iter().find(|(n, _)| *n == name).map(|(n, text)| {
                (
                    format!("templates/laravel/errors/{n}.blade.php"),
                    (*text).to_owned(),
                )
            })
        };
        let out = found.map(|(origin, text)| {
            let c = blade::convert_error_view(&text, self.lang, Some(&self.views));
            (origin, c)
        });
        self.converted.insert(name.to_owned(), out.clone());
        out
    }

    /// The gaps of an `errors::` view and of every view it uses.
    fn chain_gaps(&mut self, name: &str, seen: &mut BTreeSet<String>) -> Vec<Gap> {
        if !seen.insert(format!("errors::{name}")) {
            return Vec::new();
        }
        let Some((origin, c)) = self.view(name) else {
            return vec![Gap {
                class: GapClass::NotYet,
                construct: "error view not found".to_owned(),
                location: None,
                evidence: format!("`errors::{name}`"),
                bridge: None,
            }];
        };
        let mut gaps: Vec<Gap> = c
            .gaps
            .iter()
            .map(|g| Gap {
                class: g.class,
                construct: g.construct.clone(),
                location: Some(format!("{origin}:{}", g.line)),
                evidence: g.evidence.clone(),
                bridge: None,
            })
            .collect();
        // Laravel's own view (not the app's override) where Laravel 12's and 13's differ.
        if let Some(Bundle::Unproven(why)) = &self.bundle
            && origin.starts_with("templates/laravel/errors/")
            && BUNDLED_12.iter().any(|(n, _)| *n == name)
        {
            gaps.push(Gap {
                class: GapClass::NotYet,
                construct: UNPROVEN_MAJOR.to_owned(),
                location: Some(origin.clone()),
                evidence: format!(
                    "Laravel 12.76's and 13.45's `{name}.blade.php` differ, so PHP's page depends on the app's Laravel major: {why}. The page answers 501"
                ),
                bridge: None,
            });
        }
        for v in &c.views {
            if let Some(n) = v.strip_prefix("errors::") {
                gaps.extend(self.chain_gaps(n, seen));
            } else if let Some((ns, _)) = v.split_once("::") {
                gaps.push(Gap {
                    class: GapClass::ThirdParty,
                    construct: "package view in an error view".to_owned(),
                    location: Some(origin.clone()),
                    evidence: format!("`{v}`: namespace `{ns}`, rendered by the package's Blade"),
                    bridge: None,
                });
            } else if seen.insert(v.clone()) {
                match self.views.load(v) {
                    Ok(entry) => {
                        gaps.extend(entry.gaps);
                        // A model method a view calls is computed by the handler that renders
                        // it (generators v0.12): an error page has no such handler.
                        for (_, call, files) in &entry.calls {
                            gaps.push(Gap {
                                class: GapClass::NotYet,
                                construct: "model method call in a view an error view uses"
                                    .to_owned(),
                                location: files.first().cloned(),
                                evidence: format!("`${}->{}()`", call.var, call.method),
                                bridge: None,
                            });
                        }
                        if entry.uses_locale && !self.lang {
                            gaps.push(Gap {
                                class: GapClass::NotYet,
                                construct: "translation in a view an error view uses".to_owned(),
                                location: Some(entry.source.clone()),
                                evidence: "the app has no language files, so the generated app has no translator for it".to_owned(),
                                bridge: None,
                            });
                        }
                    }
                    Err(mut g) => {
                        g.location = Some(origin.clone());
                        gaps.push(g);
                    }
                }
            }
        }
        gaps
    }

    /// The text Blade prints around the page MiniJinja renders for `errors::<name>`: before it,
    /// what each view that extends another prints outside its sections (Blade prints the child,
    /// then the layout it extends: `compileExtends` appends the layout to the child's footer; the
    /// page left-trims the whole, as Blade's engine does); after it, the layout's last newline,
    /// which MiniJinja drops (`keep_trailing_newline` is off in laravel-rust's environment,
    /// laravel-rust-http 0.1.4 `src/view/jinja.rs:111-128`).
    fn frame(&mut self, name: &str) -> Result<(String, String), Gap> {
        let Some((mut origin, c)) = self.view(name) else {
            return Err(Gap {
                class: GapClass::NotYet,
                construct: "error view not found".to_owned(),
                location: None,
                evidence: format!("`errors::{name}`"),
                bridge: None,
            });
        };
        let mut template = c.template;
        let mut before = String::new();
        for _ in 0..16 {
            let Some((parent, outside)) = split_extends(&template) else {
                let after = if template.ends_with('\n') { "\n" } else { "" };
                return Ok((before, after.to_owned()));
            };
            let gap = |construct: &str, origin: &str| {
                Gap {
                class: GapClass::NotYet,
                construct: construct.to_owned(),
                location: Some(origin.to_owned()),
                evidence: "Blade prints this content before the layout. The generator cannot preserve it outside a section of the child view.".to_owned(),
                bridge: None,
            }
            };
            let Some(mut outside) = outside else {
                return Err(gap("text before @extends", &origin));
            };
            // An app view's last newline, printed as an expression (`view_files.rs`, v0.12).
            if let Some(text) = outside.strip_suffix("{{ \"\\n\" }}") {
                outside = format!("{text}\n");
            }
            if outside.contains("{{") || outside.contains("{%") || outside.contains("{#") {
                return Err(gap(
                    "an echo or a directive outside @section in a view that extends another",
                    &origin,
                ));
            }
            before.push_str(&outside);
            let stem = parent
                .strip_suffix(".html")
                .unwrap_or(&parent)
                .replace('/', ".");
            let next = match stem.strip_prefix("errors::") {
                Some(n) => self.view(n).map(|(o, c)| (o, c.template)),
                None => self
                    .views
                    .template(&stem)
                    .map(|t| (format!("resources/views/{}", blade::view_file(&stem)), t)),
            };
            let Some((o, t)) = next else {
                return Err(Gap {
                    class: GapClass::NotYet,
                    construct: "layout not found".to_owned(),
                    location: Some(origin),
                    evidence: format!("`{stem}`"),
                    bridge: None,
                });
            };
            origin = o;
            template = t;
        }
        Err(Gap {
            class: GapClass::NotYet,
            construct: "@extends chain too deep".to_owned(),
            location: Some(origin),
            evidence: String::new(),
            bridge: None,
        })
    }
}

/// A converted template that extends another: the parent's name as written in the tag, and the
/// text outside its blocks (`None` when there is text before the tag).
fn split_extends(template: &str) -> Option<(String, Option<String>)> {
    const OPEN: &str = "{% extends \"";
    let start = template.find(OPEN)?;
    let rest = &template[start + OPEN.len()..];
    let end = rest.find("\" %}")?;
    let parent = rest[..end].to_owned();
    if start > 0 {
        return Some((parent, None));
    }
    Some((parent, Some(outside_blocks(&rest[end + 4..]))))
}

/// The text of a template outside its `{% block %}`s.
fn outside_blocks(template: &str) -> String {
    const OPEN: &str = "{% block ";
    const CLOSE: &str = "{% endblock %}";
    let mut out = String::new();
    let mut depth = 0usize;
    let mut rest = template;
    loop {
        let open = rest.find(OPEN);
        let close = rest.find(CLOSE);
        match (open, close) {
            (Some(o), c) if c.is_none_or(|c| o < c) => {
                if depth == 0 {
                    out.push_str(&rest[..o]);
                }
                depth += 1;
                let tag_end = rest[o..].find("%}").map_or(rest.len(), |e| o + e + 2);
                rest = &rest[tag_end..];
            }
            (_, Some(c)) => {
                if depth == 0 {
                    out.push_str(&rest[..c]);
                }
                depth = depth.saturating_sub(1);
                rest = &rest[c + CLOSE.len()..];
            }
            (_, None) => {
                if depth == 0 {
                    out.push_str(rest);
                }
                return out;
            }
        }
    }
}

/// The app's exception classes that render themselves (`render()`, `Responsable`), and the app
/// classes that extend them: PHP answers what they return (`Handler::render`, Handler.php:709-719).
fn renders_itself(facts: &Facts) -> Vec<String> {
    let mut files = Vec::new();
    for dir in ["app", "Modules"] {
        php_files(facts, dir, &mut files);
    }
    let mut parents: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut found: BTreeSet<String> = BTreeSet::new();
    for file in &files {
        let Some(parsed) = facts.parse(file) else {
            continue;
        };
        for c in &parsed.classes {
            parents.insert(c.fqn.clone(), c.extends.clone());
            let renders = c.methods.iter().any(|m| m.name == "render" && !m.is_static)
                || c.implements.iter().any(|i| {
                    i.trim_start_matches('\\') == "Illuminate\\Contracts\\Support\\Responsable"
                });
            let throwable = c.extends.as_deref().is_some_and(|p| {
                p.ends_with("Exception") || p.ends_with("Error") || p.ends_with("Throwable")
            });
            if renders && throwable {
                found.insert(c.fqn.clone());
            }
        }
    }
    // Subclasses of a class that renders itself inherit its render().
    loop {
        let more: Vec<String> = parents
            .iter()
            .filter(|(class, parent)| {
                !found.contains(*class)
                    && parent
                        .as_deref()
                        .is_some_and(|p| found.contains(p.trim_start_matches('\\')))
            })
            .map(|(class, _)| class.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        found.extend(more);
    }
    found.into_iter().collect()
}

/// Every `*.php` file under a directory of the app (relative paths, sorted), without `vendor/`.
fn php_files(facts: &Facts, rel: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(facts.app_dir.join(rel)) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = format!("{rel}/{name}");
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if name != "vendor" && name != "node_modules" && !name.starts_with('.') {
                php_files(facts, &path, out);
            }
        } else if ft.is_file() && name.ends_with(".php") && !name.ends_with(".blade.php") {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_statuses_and_classes() {
        assert!(is_entry("404"));
        assert!(is_entry("4xx"));
        assert!(is_entry("5xx"));
        assert!(!is_entry("minimal"));
        assert!(!is_entry("layout"));
        assert!(!is_entry("40x"));
        assert!(!is_entry("4040"));
    }

    #[test]
    fn a_child_prints_its_text_outside_sections_before_the_layout() {
        // Laravel's 404: the newline after `@extends` and the blank line after it stay.
        let c = blade::convert_error_view(BUNDLED[3].1, true, None);
        assert!(c.gaps.is_empty(), "{:?}", c.gaps);
        let (parent, outside) = split_extends(&c.template).expect("extends");
        assert_eq!(parent, "errors::minimal.html");
        assert_eq!(outside.as_deref(), Some("\n\n"));
        let minimal = blade::convert_error_view(BUNDLED[9].1, true, None);
        assert!(minimal.gaps.is_empty(), "{:?}", minimal.gaps);
        assert!(split_extends(&minimal.template).is_none());
        assert!(minimal.template.ends_with("</html>\n"));
        assert!(minimal.template.contains(
            "                        {% block code %}{% endblock %}                    </h1>"
        ));
    }

    /// The bundled views are Laravel's own, byte for byte: 13.45's `minimal.blade.php`
    /// (laravel/framework v13.45.0) and 12.76's (v12.76.0). A new copy changes these.
    #[test]
    fn the_bundled_views_are_laravels_own() {
        use sha2::Digest as _;
        let sha = |text: &str| {
            sha2::Sha256::digest(text.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        let minimal = BUNDLED.iter().find(|(n, _)| *n == "minimal").unwrap().1;
        assert_eq!(
            sha(minimal),
            "62228df05aa2bfc488be577807e83c743d4726de50b22f896c2cf3a018db8990"
        );
        assert_eq!(
            sha(BUNDLED_12[0].1),
            "683b6181bc548cbb7c6815d950ee3d30d2b00621b6570ca765ea8d15082a9560"
        );
        // Laravel 12's views are 13's but for these.
        assert_eq!(BUNDLED_12.len(), 1);
    }

    #[test]
    fn nested_blocks_are_inside() {
        assert_eq!(
            outside_blocks("a{% block x %}b{% block y %}c{% endblock %}d{% endblock %}e"),
            "ae"
        );
        assert!(
            split_extends("x{% extends \"a.html\" %}")
                .unwrap()
                .1
                .is_none()
        );
    }
}
