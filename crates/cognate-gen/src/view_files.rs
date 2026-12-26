//! The app's Blade views, converted on demand (when a translated handler renders one) and
//! written to `resources/views/` of the generated crate.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::blade::{self, Compared, Component, Converted, RouteUrl, ViewCall};
use crate::enums::{self, ViewEnum};
use crate::facts::Facts;
use crate::report::{Gap, GapClass};
use crate::view_origin::{self, GivenLoop, Origin, Origins};

#[derive(Debug, Clone)]
pub struct ViewEntry {
    /// `resources/views/notes/show.blade.php`
    pub source: String,
    /// The view and every view it includes or extends, converted.
    pub gaps: Vec<Gap>,
    pub reads: BTreeSet<(String, String)>,
    /// Every property name and literal key the view and the views it uses read
    /// (`blade::Converted::props`).
    pub props: BTreeSet<String>,
    /// What their comparisons compare (`blade::Converted::compares`).
    pub compares: BTreeSet<Compared>,
    /// The view (or a view it uses) translates or reads the locale.
    pub uses_locale: bool,
    /// The model method calls the view and the views it uses make (generators v0.12): the
    /// call's number, the call, and the Blade files around it (the one that makes it first, up
    /// to the view itself), for the error PHP's `CompilerEngine` raises.
    pub calls: Vec<(usize, ViewCall, Vec<String>)>,
    /// The view or a view it uses calls `@vite` (generators v0.12).
    pub uses_vite: bool,
    /// It, or a view it uses, prints a line whose key may name a group (`blade::Converted::raises`).
    pub raises: bool,
    /// Where the view or a view it uses reads PHP's flash (php-session-csrf, `flash.rs`):
    /// `resources/views/sky.blade.php:12: old('target')`.
    pub flash: Vec<String>,
    /// The view or a view it uses prints the session's CSRF token.
    pub prints_token: bool,
    /// The view or a view it uses reads who is logged in.
    pub uses_user: bool,
    /// What they leave to the handler (`blade::Converted::asks`).
    pub asks: BTreeMap<String, blade::AskedExpr>,
    /// The variables they read as an enum's cases (`blade::Converted::cases`).
    pub cases: BTreeSet<(String, String)>,
    /// What they read through relations (`blade::Converted::paths`).
    pub paths: BTreeSet<(String, String)>,
    /// What they read on values of unknown origin (`blade::Converted::untraced`), and through a
    /// variable that a view sets for the one it includes.
    pub untraced: BTreeSet<String>,
    /// What they write as JSON (`blade::Converted::written`).
    pub written: BTreeSet<(String, String)>,
    /// The variables they read as a paginator (`blade::Converted::pages`), and those whose rows
    /// they count.
    pub pages: BTreeSet<String>,
    pub counted_pages: BTreeSet<String>,
    /// Their loops over what the handler gives them, also through a component or a variable of
    /// a view.
    pub loops: BTreeSet<GivenLoop>,
}

pub struct Views<'f> {
    facts: &'f Facts,
    converted: RefCell<BTreeMap<String, Option<(String, Converted)>>>,
    /// The app's named routes, for `route('name')` in a view.
    route_names: BTreeMap<String, RouteUrl>,
    /// The columns cast to an enum (`enums::columns`).
    enums: BTreeMap<String, Option<ViewEnum>>,
    /// The components being converted, outermost first.
    open: RefCell<Vec<String>>,
    /// The app's own view namespaces (`loadViewsFrom`, v0.11): namespace -> directories.
    namespaces: BTreeMap<String, Vec<String>>,
    /// The model method calls the converted views make (generators v0.12), by number.
    calls: RefCell<Vec<ViewCall>>,
    /// Why the app's `@vite` can't be reproduced, if it can't (`vite_gap`).
    vite_gap: Option<String>,
    /// Where the app forbids lazy loading (`Model::shouldBeStrict()`), if it does.
    strict: Option<String>,
    /// Livewire's SupportNavigate adds `data-navigate-track="reload"` to Vite's tags
    /// (`livewire_navigate`).
    vite_navigate: bool,
    /// The app's Laravel preloads only a chunk's own imports, not theirs (`flat_imports`).
    vite_flat: bool,
    /// What PHP's session keeps, when the pages use it (`flash::kept_in_session`).
    kept: Option<crate::flash::Kept>,
    /// The directives the installed Laravel compiles, in lower case.
    compiled: Option<BTreeSet<String>>,
    /// Those the app's own code registers, for facts that don't list them.
    registered: Option<BTreeSet<String>>,
}

/// Where the generated crate keeps the views of the app's namespace `ns` (v0.11): its own
/// directory, registered with `views.namespace(ns, dir)` in `src/app.rs`.
pub fn namespace_dir(ns: &str) -> String {
    format!("resources/views-ns/{ns}")
}

impl<'f> Views<'f> {
    pub fn new(facts: &'f Facts) -> Self {
        Self {
            facts,
            converted: RefCell::new(BTreeMap::new()),
            route_names: facts
                .routes
                .iter()
                .filter(|r| r.domain.is_none())
                .filter_map(|r| {
                    let keys = r
                        .bindings
                        .iter()
                        .flatten()
                        .filter_map(|b| Some((b.parameter.clone(), b.field.clone()?)))
                        .collect();
                    let uri = r.uri.clone();
                    Some((r.name.clone()?, RouteUrl { uri, keys }))
                })
                .collect(),
            enums: enums::columns(facts),
            open: RefCell::new(Vec::new()),
            namespaces: crate::view_ns::namespaces(facts),
            calls: RefCell::new(Vec::new()),
            vite_gap: vite_gap(facts),
            strict: app_calls(facts, "Model", &["preventLazyLoading", "shouldBeStrict"]),
            vite_navigate: livewire_navigate(&facts.app_dir),
            vite_flat: flat_imports(facts) == Some(true),
            kept: None,
            compiled: compiled_words(&facts.app_dir),
            registered: facts.blade_directives.is_none().then(|| {
                let mut words = BTreeSet::new();
                app_code(facts, |_, text| {
                    if text.contains("Blade") || text.contains("blade.compiler") {
                        registered_words(text, &mut words);
                    }
                    None::<()>
                });
                words
            }),
        }
    }

    /// The views of an app whose pages use PHP's session.
    pub fn with_php_session(mut self) -> Self {
        self.kept = Some(crate::flash::kept_in_session(self.facts));
        self
    }

    /// A view converted so far reads `session('key')`.
    pub fn read_session(&self) -> bool {
        self.converted
            .borrow()
            .values()
            .flatten()
            .any(|(_, c)| c.flash.iter().any(|(_, what)| session_key(what).is_some()))
    }

    /// Where the app forbids lazy loading, if it does: PHP throws on a relation a view reads of a
    /// row that came with others and wasn't loaded.
    pub fn strict(&self) -> Option<&str> {
        self.strict.as_deref()
    }

    /// The cases of the app's enum `class`, for a view.
    pub fn enum_cases(&self, class: &str) -> Option<ViewEnum> {
        enums::read(self.facts, class)
    }

    /// The app's own view namespaces (v0.11).
    pub fn namespace_names(&self) -> Vec<String> {
        self.namespaces.keys().cloned().collect()
    }

    /// Every view the app has, by name (`notes.show`, `shop::cart`), sorted: the candidates of a
    /// view name computed at run time (v0.11).
    pub fn names(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut walk = |dir: &str, prefix: &str, skip_vendor: bool| {
            let mut stack = vec![(self.facts.app_dir.join(dir), String::new())];
            while let Some((path, rel)) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&path) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let p = entry.path();
                    if p.is_dir() {
                        if skip_vendor && rel.is_empty() && name == "vendor" {
                            continue;
                        }
                        let next = if rel.is_empty() {
                            name
                        } else {
                            format!("{rel}.{name}")
                        };
                        stack.push((p, next));
                    } else if let Some(stem) = name.strip_suffix(".blade.php") {
                        let view = if rel.is_empty() {
                            stem.to_owned()
                        } else {
                            format!("{rel}.{stem}")
                        };
                        out.push(format!("{prefix}{view}"));
                    }
                }
            }
        };
        walk("resources/views", "", true);
        for (ns, dirs) in &self.namespaces {
            for d in dirs {
                walk(d, &format!("{ns}::"), false);
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// The Blade file of a view name (`notes.show`), if the app has it.
    fn path(&self, name: &str) -> Option<String> {
        // Laravel's own pagination links, unless the app has its own or picks others.
        if let Some(view) = name.strip_prefix(blade::PAGINATION) {
            let own = format!("resources/views/vendor/pagination/{view}.blade.php");
            let laravel = format!(
                "vendor/laravel/framework/src/Illuminate/Pagination/resources/views/{view}.blade.php"
            );
            let picks = || app_calls(self.facts, "Paginator", PAGINATION_CHOICES).is_some();
            return (!self.facts.app_dir.join(own).is_file()
                && self.facts.app_dir.join(&laravel).is_file()
                && !picks())
            .then_some(laravel);
        }
        // One of the app's own namespaces (v0.11): its directories in Laravel's order.
        if let Some((ns, rest)) = name.split_once("::") {
            let dirs = self.namespaces.get(ns)?;
            let file = format!("{}.blade.php", rest.replace('.', "/"));
            return dirs
                .iter()
                .map(|d| format!("{d}/{file}"))
                .find(|rel| self.facts.app_dir.join(rel).is_file());
        }
        let rel = format!("resources/views/{}.blade.php", name.replace('.', "/"));
        self.facts.app_dir.join(&rel).is_file().then_some(rel)
    }

    fn convert(&self, name: &str) -> Option<(String, Converted)> {
        if let Some(c) = self.converted.borrow().get(name) {
            return c.clone();
        }
        // A component's view (`blade::component_view`).
        let component = name.strip_prefix('<').and_then(|n| n.strip_suffix('>'));
        let out = self.path(component.unwrap_or(name)).and_then(|rel| {
            let text = std::fs::read_to_string(self.facts.app_dir.join(&rel)).ok()?;
            let mut c = match component {
                Some(view) => blade::convert_component(&text, view, &self.route_names, self),
                None => {
                    let mut calls = self.calls.borrow_mut();
                    blade::convert_with_calls(&text, &self.route_names, &mut calls, self)
                }
            };
            if component.is_none() && name.starts_with("components.") {
                c.gaps.push(blade::BladeGap {
                    line: 1,
                    class: GapClass::NotYet,
                    construct: "a component's view rendered without its tag".to_owned(),
                    evidence: format!("`{name}`"),
                });
            }
            if self.vite_navigate {
                c.template = c.template.replace("{{ php_vite(", "{{ php_vite_navigate(");
            }
            if self.vite_flat {
                for name in ["php_vite", "php_vite_navigate"] {
                    let call = format!("{{{{ {name}(");
                    c.template = c.template.replace(&call, &format!("{{{{ {name}_flat("));
                }
            }
            // PHP prints the file's last newline (only a directive's `?>` eats one, and the
            // converter already dropped those); MiniJinja drops a template's last newline
            // (`keep_trailing_newline` is off in laravel-rust's environment, laravel-rust-http
            // 0.1.5 `src/view/jinja.rs`). Printed as an expression, it stays (generators v0.12).
            // A layout an error view extends then ends without `\n`, and `error_pages.rs`
            // `frame` adds none after it.
            if c.template.ends_with('\n') {
                c.template.pop();
                c.template.push_str("{{ \"\\n\" }}");
            }
            if component.is_none() {
                c.template = blade::trim_start(&c.template);
            }
            Some((rel, c))
        });
        self.converted
            .borrow_mut()
            .insert(name.to_owned(), out.clone());
        out
    }

    /// The anonymous component of the tag `<x-tag>` (Laravel 13 `ComponentTagCompiler::componentClass`):
    /// `components.tag`, `components.tag.index` or `components.a.b.b`, when no class of the app
    /// takes the tag first.
    fn anonymous(&self, tag: &str) -> Result<Component, String> {
        if tag.contains("::") {
            return Err("a component of a package".to_owned());
        }
        if tag == "dynamic-component" {
            return Err("a component whose name is computed".to_owned());
        }
        let studly: Vec<String> = tag
            .split('.')
            .map(|part| {
                part.split(['-', '_'])
                    .map(|w| {
                        let mut c = w.chars();
                        c.next()
                            .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                            .unwrap_or_default()
                    })
                    .collect()
            })
            .collect();
        let class = format!("app/View/Components/{}", studly.join("/"));
        let last = studly.last().cloned().unwrap_or_default();
        for file in [format!("{class}.php"), format!("{class}/{last}.php")] {
            if self.facts.app_dir.join(&file).is_file() {
                return Err(format!("a component with a class ({file})"));
            }
        }
        let last = tag.rsplit('.').next().unwrap_or(tag);
        let view = [
            format!("components.{tag}"),
            format!("components.{tag}.index"),
            format!("components.{tag}.{last}"),
        ]
        .into_iter()
        .find(|v| self.path(v).is_some())
        .ok_or_else(|| "its view isn't in the app".to_owned())?;
        if self.open.borrow().contains(&view) {
            return Err("a component that renders itself".to_owned());
        }
        self.open.borrow_mut().push(view.clone());
        let converted = self.convert(&blade::component_view(&view));
        self.open.borrow_mut().pop();
        let (_, c) = converted.ok_or_else(|| "its view can't be read".to_owned())?;
        Ok(Component {
            view,
            params: c.params,
            slots: c.slots,
        })
    }

    /// A view and the views it uses, with every gap.
    pub fn load(&self, name: &str) -> Result<ViewEntry, Gap> {
        let Some((source, _)) = self.convert(name) else {
            let (class, evidence) = match name.split_once("::") {
                Some((ns, _)) => (
                    GapClass::ThirdParty,
                    format!(
                        "`{name}` is a package view (namespace `{ns}`), rendered by the package's Blade"
                    ),
                ),
                None => (
                    GapClass::NotYet,
                    format!(
                        "resources/views/{}.blade.php isn't in the app (a view from another location)",
                        name.replace('.', "/")
                    ),
                ),
            };
            return Err(Gap {
                class,
                construct: "view outside the app's resources/views".to_owned(),
                location: None,
                evidence,
                bridge: None,
            });
        };
        let mut gaps = Vec::new();
        let mut reads = BTreeSet::new();
        let mut props = BTreeSet::new();
        let mut compares = BTreeSet::new();
        let mut uses_locale = false;
        let mut calls = Vec::new();
        let mut uses_vite = false;
        let mut raises = false;
        let mut uses_user = false;
        let mut asks = BTreeMap::new();
        let mut cases = BTreeSet::new();
        let mut pages: BTreeSet<String> = BTreeSet::new();
        let mut counted_pages = BTreeSet::new();
        let mut paths = BTreeSet::new();
        let mut untraced = BTreeSet::new();
        let mut written = BTreeSet::new();
        // What each view reads of the handler's variables that isn't a paginator to it.
        let mut others: Vec<(String, BTreeSet<String>)> = Vec::new();
        let mut flash = Vec::new();
        let mut prints_token = false;
        // Each view with the variables the views around it set (a call on one of them isn't on
        // the handler's value) and the Blade files around it.
        let mut todo = vec![(name.to_owned(), BTreeSet::new(), Vec::new())];
        let mut seen = BTreeSet::new();
        while let Some((n, set, around)) = todo.pop() {
            if !seen.insert(n.clone()) {
                continue;
            }
            match self.convert(&n) {
                Some((rel, c)) => {
                    for g in &c.gaps {
                        gaps.push(Gap {
                            class: g.class,
                            construct: g.construct.clone(),
                            location: Some(format!("{rel}:{}", g.line)),
                            evidence: g.evidence.clone(),
                            bridge: None,
                        });
                    }
                    reads.extend(c.reads.iter().cloned());
                    props.extend(c.props.iter().cloned());
                    compares.extend(c.compares.iter().cloned());
                    uses_locale |= c.uses_locale;
                    uses_user |= c.uses_user;
                    prints_token |=
                        c.template.contains("csrf_token()") || c.template.contains("csrf_field()");
                    cases.extend(c.cases.iter().cloned());
                    let theirs = |v: &&String| !set.contains(*v);
                    pages.extend(c.pages.iter().filter(theirs).cloned());
                    counted_pages.extend(c.counted_pages.iter().filter(theirs).cloned());
                    let rest = c.free.iter().filter(theirs);
                    let rest = rest.filter(|v| !c.pages.contains(*v)).cloned().collect();
                    others.push((rel.clone(), rest));
                    untraced.extend(c.untraced.iter().cloned());
                    // A value the view around it set can be any of the handler's.
                    written.extend(c.written.iter().map(|w| {
                        if set.contains(&w.0) {
                            Default::default()
                        } else {
                            w.clone()
                        }
                    }));
                    for (v, path) in &c.paths {
                        if set.contains(v) {
                            untraced.extend(path.split('.').map(str::to_owned));
                        } else {
                            paths.insert((v.clone(), path.clone()));
                        }
                    }
                    for (key, asked) in &c.asks {
                        if let Some(v) = asked.about().filter(|v| set.contains(*v)) {
                            gaps.push(Gap {
                                class: GapClass::NotYet,
                                construct: "@can about a variable the view itself sets".to_owned(),
                                location: Some(rel.clone()),
                                evidence: format!("`${v}` is set by a view that includes this one"),
                                bridge: None,
                            });
                        }
                        asks.insert(key.clone(), asked.clone());
                    }
                    for (line, what) in &c.flash {
                        if let (Some(key), Some(kept)) = (session_key(what), &self.kept)
                            && let Some(why) = kept.why(key)
                        {
                            gaps.push(Gap {
                                class: GapClass::NotYet,
                                construct: "session() in a view with the PHP app's session"
                                    .to_owned(),
                                location: Some(format!("{rel}:{line}")),
                                evidence: format!(
                                    "`{what}` may be a value PHP's session keeps, which doesn't leave PHP ({why})"
                                ),
                                bridge: None,
                            });
                        }
                        flash.push(format!("{rel}:{line}: {what}"));
                    }
                    raises |= c.raises;
                    if c.uses_vite {
                        uses_vite = true;
                        if let Some(why) = &self.vite_gap {
                            gaps.push(Gap {
                                class: GapClass::NotYet,
                                construct: "@vite the generated app doesn't reproduce".to_owned(),
                                location: Some(rel.clone()),
                                evidence: why.clone(),
                                bridge: None,
                            });
                        }
                    }
                    let mut files = vec![rel.clone()];
                    files.extend(around.iter().cloned());
                    for k in &c.calls {
                        let Some(call) = self.calls.borrow().get(*k).cloned() else {
                            continue;
                        };
                        if set.contains(&call.var) {
                            gaps.push(Gap {
                                class: GapClass::NotYet,
                                construct: "model method call in a view on a variable the view around it sets".to_owned(),
                                location: Some(rel.clone()),
                                evidence: format!(
                                    "`${}->{}()`: `${}` is set by `@php`, `@foreach` or `@include` data in a view that includes this one",
                                    call.var, call.method, call.var
                                ),
                                bridge: None,
                            });
                            continue;
                        }
                        calls.push((*k, call, files.clone()));
                    }
                    let mut inner = set.clone();
                    inner.extend(c.sets.iter().cloned());
                    for v in &c.views {
                        todo.push((v.clone(), inner.clone(), files.clone()));
                    }
                }
                None => gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "included view not found".to_owned(),
                    location: Some(source.clone()),
                    evidence: format!("`{n}`"),
                    bridge: None,
                }),
            }
        }
        for (rel, reads) in &others {
            for v in reads.intersection(&pages) {
                gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "a paginator used as a value in a view".to_owned(),
                    location: Some(rel.clone()),
                    evidence: format!("`${v}`, whose links another view of the page prints"),
                    bridge: None,
                });
            }
        }
        let loops = self.loops(name, &mut gaps);
        Ok(ViewEntry {
            source,
            gaps,
            loops,
            reads,
            props,
            compares,
            uses_locale,
            calls,
            uses_vite,
            raises,
            flash,
            prints_token,
            uses_user,
            asks,
            cases,
            pages,
            counted_pages,
            paths,
            untraced,
            written,
        })
    }

    /// The loops of a view and the views it uses over what the handler gives, each variable a view
    /// sets followed to where it comes from. One over an object, or over a value that may be one,
    /// is a gap.
    fn loops(&self, name: &str, gaps: &mut Vec<Gap>) -> BTreeSet<GivenLoop> {
        // What each view's variables are; one that isn't here is the handler's.
        let mut known: BTreeMap<String, BTreeMap<String, Origins>> = BTreeMap::new();
        known.insert(name.to_owned(), BTreeMap::new());
        let mut todo = vec![name.to_owned()];
        // A view that includes itself reads deeper each time.
        let mut times: BTreeMap<String, u32> = BTreeMap::new();
        while let Some(n) = todo.pop() {
            let time = times.entry(n.clone()).or_default();
            *time += 1;
            if *time > 8 {
                continue;
            }
            let (Some((_, c)), Some(here)) = (self.convert(&n), known.get(&n).cloned()) else {
                continue;
            };
            for v in &c.views {
                let mut inner: BTreeMap<String, Origins> = BTreeMap::new();
                if let Some(given) = c.tags.get(v) {
                    let Some((_, component)) = self.convert(v) else {
                        continue;
                    };
                    for (param, _) in component.params.iter().chain(&component.slots) {
                        let from = match given.get(param) {
                            Some(from) => view_origin::resolve(from, &here),
                            None => view_origin::one(Origin::Plain),
                        };
                        let of = inner.entry(param.clone()).or_default();
                        of.extend(from);
                        of.extend(component.defaults.get(param).into_iter().flatten().cloned());
                    }
                } else {
                    inner.clone_from(&here);
                    for (var, from) in &c.given {
                        // Outside the loop that sets it, it is what it was.
                        let before = Origin::Given(var.clone(), Vec::new());
                        let of = inner
                            .entry(var.clone())
                            .or_insert_with(|| view_origin::one(before));
                        of.extend(view_origin::resolve(from, &here));
                    }
                }
                let first = !known.contains_key(v);
                let there = known.entry(v.clone()).or_default();
                let before = there.clone();
                for (var, from) in inner {
                    there.entry(var).or_default().extend(from);
                }
                if first || *there != before {
                    todo.push(v.clone());
                }
            }
        }
        let mut out = BTreeSet::new();
        for (n, here) in &known {
            let Some((rel, c)) = self.convert(n) else {
                continue;
            };
            for l in &c.loops {
                let place = format!("`{}` in {rel}:{}", l.written, l.line);
                for origin in view_origin::resolve(&l.over, here) {
                    let construct = match origin {
                        Origin::Given(var, steps) => {
                            out.insert(GivenLoop {
                                var,
                                steps,
                                place: place.clone(),
                            });
                            continue;
                        }
                        Origin::Object => "@foreach over an object",
                        Origin::Unknown => "@foreach over a value that may be an object",
                        // A relation of this name is a gap of its own (`untraced`).
                        Origin::Property(_) | Origin::Items(_) | Origin::Plain => continue,
                    };
                    gaps.push(Gap {
                        class: GapClass::NotYet,
                        construct: construct.to_owned(),
                        location: Some(format!("{rel}:{}", l.line)),
                        evidence: format!(
                            "`{}`: PHP goes over the public properties of an object",
                            l.written
                        ),
                        bridge: None,
                    });
                }
            }
        }
        out
    }

    /// The converted template of one of the app's views (`layouts.app`), if the app has it.
    pub fn template(&self, name: &str) -> Option<String> {
        self.convert(name).map(|(_, c)| c.template)
    }

    /// The converted views without gaps: (crate path, template).
    pub fn files(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (name, c) in self.converted.borrow().iter() {
            if let Some((_, c)) = c
                && c.gaps.is_empty()
            {
                if let Some(view) = name.strip_prefix(blade::PAGINATION) {
                    let path = format!("resources/views/{}", blade::pagination_file(view));
                    out.push((path, c.template.clone()));
                    continue;
                }
                let name = name.trim_matches(['<', '>']);
                let path = match name.split_once("::") {
                    Some((ns, rest)) => format!("{}/{}", namespace_dir(ns), blade::view_file(rest)),
                    None => format!("resources/views/{}", blade::view_file(name)),
                };
                out.push((path, c.template.clone()));
            }
        }
        out
    }
}

impl blade::ViewApp for Views<'_> {
    fn component(&self, tag: &str) -> Result<Component, String> {
        self.anonymous(tag)
    }

    fn enum_column(&self, name: &str) -> Option<Option<ViewEnum>> {
        self.enums.get(name).cloned()
    }

    fn laravel(&self) -> Option<String> {
        released(self.facts.laravel_version.as_deref()?)
    }

    fn compiles(&self, word: &str) -> Option<bool> {
        Some(self.compiled.as_ref()?.contains(&word.to_lowercase()))
    }

    fn registers(&self, word: &str) -> Option<bool> {
        if let Some(words) = &self.facts.blade_directives {
            return Some(words.contains(word));
        }
        self.registered.as_ref()?.contains(word).then_some(true)
    }

    fn names_group(&self, key: &str) -> bool {
        crate::lang::key_kind(&self.facts.lang().lang, key) != crate::lang::KeyKind::Text
    }
}

/// `Application::VERSION` of an installed release (`v13.45.0`, `13.45.0`); a branch
/// (`13.x-dev`) has another.
fn released(installed: &str) -> Option<String> {
    let version = installed.trim_start_matches('v');
    let numbers: Vec<&str> = version.split('.').collect();
    let numeric = |n: &&str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    (numbers.len() == 3 && numbers.iter().all(numeric)).then(|| version.to_owned())
}

/// What makes `links()` render another view, or other links.
const PAGINATION_CHOICES: &[&str] = &[
    "useTailwind",
    "useBootstrap",
    "useBootstrapThree",
    "useBootstrapFour",
    "useBootstrapFive",
    "defaultView",
    "defaultSimpleView",
    "viewFactoryResolver",
];

/// Why the app's `@vite` output can't be reproduced by `crate::views::php_vite` (Laravel 13
/// `Illuminate/Foundation/Vite.php`, its defaults), if it can't: app code that customizes Laravel's Vite (`Vite::useCspNonce()`,
/// `useScriptTagAttributes()`, `useStyleTagAttributes()`, `usePreloadTagAttributes()`,
/// `useIntegrityKey()`, `useBuildDirectory()`, `useManifestFilename()`, `useHotFile()`,
/// `withEntryPoints()`, `createAssetPathsUsing()`, the prefetch strategies), read in the app's
/// `app/`, `bootstrap/`, `config/`, `routes/` and `Modules/`.
fn vite_gap(facts: &Facts) -> Option<String> {
    const CUSTOMIZE: &[&str] = &[
        "useCspNonce",
        "useScriptTagAttributes",
        "useStyleTagAttributes",
        "usePreloadTagAttributes",
        "useIntegrityKey",
        "useBuildDirectory",
        "useManifestFilename",
        "useHotFile",
        "useFontsManifestFilename",
        "withEntryPoints",
        "createAssetPathsUsing",
        "prefetch",
        "usePrefetchStrategy",
        "useAggressivePrefetching",
        "useWaterfallPrefetching",
    ];
    if let Some(call) = app_calls(facts, "Vite", CUSTOMIZE) {
        return Some(format!("{call}: an app-level Vite customization"));
    }
    flat_imports(facts).is_none().then(|| {
        "php-facts doesn't record the app's Laravel release, which decides the imports `@vite` preloads"
            .to_owned()
    })
}

/// Whether the app's Laravel preloads only the imports a chunk names itself: `Vite::__invoke`
/// follows the imports' own imports since 13.8.0 (`Vite::resolveImports`).
fn flat_imports(facts: &Facts) -> Option<bool> {
    before_13_8(facts.laravel_version.as_deref()?)
}

fn before_13_8(version: &str) -> Option<bool> {
    let mut parts = version.trim_start_matches(['v', 'V']).split('.');
    let major: u64 = parts.next()?.parse().ok()?;
    let minor: u64 = parts.next()?.parse().ok()?;
    Some((major, minor) < (13, 8))
}

#[test]
fn a_release_before_13_8_preloads_a_chunks_own_imports() {
    for (version, flat) in [
        ("12.75.0", Some(true)),
        ("v13.7.0", Some(true)),
        ("13.8.0", Some(false)),
        ("13.45.0", Some(false)),
        ("dev-master", None),
    ] {
        assert_eq!(before_13_8(version), flat, "{version}");
    }
}

/// The first of the app's own files that names `class` and calls one of `methods`: "`m()` in f".
pub(crate) fn app_calls(facts: &Facts, class: &str, methods: &[&str]) -> Option<String> {
    app_code(facts, |rel, text| {
        let called =
            |m: &&&str| text.contains(&format!("::{m}(")) || text.contains(&format!("->{m}("));
        let method = text
            .contains(class)
            .then(|| methods.iter().find(called))??;
        Some(format!("`{method}()` in {rel}"))
    })
}

/// The key of a `session('key')` among what a view reads of the flash.
fn session_key(what: &str) -> Option<&str> {
    what.strip_prefix("session('")?.strip_suffix("')")
}

/// The first answer of `read` for a PHP file of the app's own code (its path in the app, its text).
fn app_code<T>(facts: &Facts, mut read: impl FnMut(&str, &str) -> Option<T>) -> Option<T> {
    let mut stack: Vec<std::path::PathBuf> = ["app", "bootstrap", "config", "routes", "Modules"]
        .iter()
        .map(|d| facts.app_dir.join(d))
        .collect();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if name != "vendor" && name != "node_modules" {
                    stack.push(path);
                }
                continue;
            }
            if !name.ends_with(".php") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let rel = path
                .strip_prefix(&facts.app_dir)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if let Some(found) = read(&rel, &text) {
                return Some(found);
            }
        }
    }
    None
}

/// The directives the installed Laravel's compiler has a method for (`compileFonts`), in lower
/// case; `None` where its source isn't in the app's directory.
fn compiled_words(app_dir: &std::path::Path) -> Option<BTreeSet<String>> {
    let dir = app_dir.join("vendor/laravel/framework/src/Illuminate/View/Compilers");
    let mut texts = vec![std::fs::read_to_string(dir.join("BladeCompiler.php")).ok()?];
    for entry in std::fs::read_dir(dir.join("Concerns")).ok()? {
        texts.push(std::fs::read_to_string(entry.ok()?.path()).ok()?);
    }
    let mut out = BTreeSet::new();
    for text in &texts {
        for (_, rest) in text
            .match_indices("function compile")
            .map(|(at, found)| text.split_at(at + found.len()))
        {
            let name = rest.split('(').next().unwrap_or_default().trim();
            // `compile()` itself is no directive's: `@-webkit-keyframes` has no word after the `@`.
            if !name.is_empty() {
                out.insert(name.to_lowercase());
            }
        }
    }
    Some(out)
}

/// The directives code registers by a literal name (`Blade::directive('money', ..)`,
/// `Blade::if('admin', ..)`), for facts that don't list the booted app's.
fn registered_words(text: &str, out: &mut BTreeSet<String>) {
    let name = |rest: &str| {
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        Some(rest[1..].split(quote).next()?.to_owned())
    };
    for (call, forms) in [
        ("directive(", &[""][..]),
        ("::if(", &["", "unless", "else", "end"]),
        ("->if(", &["", "unless", "else", "end"]),
    ] {
        for (at, _) in text.match_indices(call) {
            if let Some(name) = name(&text[at + call.len()..]) {
                out.extend(forms.iter().map(|form| format!("{form}{name}")));
            }
        }
    }
}

#[test]
fn what_blade_compiles_is_read_from_the_installed_laravel() {
    let dir = std::env::temp_dir().join(format!("cognate-blade-words-{}", std::process::id()));
    let compilers = dir.join("vendor/laravel/framework/src/Illuminate/View/Compilers");
    std::fs::create_dir_all(compilers.join("Concerns")).unwrap();
    assert_eq!(compiled_words(&dir), None);
    let class = "public function compile($path = null)\nprotected function compileString($value)\nprotected function hasEven()";
    std::fs::write(compilers.join("BladeCompiler.php"), class).unwrap();
    let helpers = "protected function compileFonts($arguments)\nprotected function compileEndIf()";
    std::fs::write(compilers.join("Concerns/CompilesHelpers.php"), helpers).unwrap();
    let words = compiled_words(&dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        words.iter().map(String::as_str).collect::<Vec<_>>(),
        ["endif", "fonts", "string"]
    );
    let mut words = BTreeSet::new();
    registered_words(
        "Blade::directive('money', fn ($e) => 1); Blade::if( \"admin\", fn () => true); Blade::directive($name, $f);",
        &mut words,
    );
    assert_eq!(
        words.iter().map(String::as_str).collect::<Vec<_>>(),
        ["admin", "elseadmin", "endadmin", "money", "unlessadmin"]
    );
}

/// Livewire's SupportNavigate registers `data-navigate-track="reload"` for Vite's script and
/// style tags (`Vite::useScriptTagAttributes()` / `useStyleTagAttributes()` in
/// `vendor/livewire/livewire/src/Features/SupportNavigate/SupportNavigate.php`, a feature
/// `LivewireServiceProvider::bootFeatures` boots): proved from the app's installed sources, never
/// assumed.
fn livewire_navigate(app_dir: &std::path::Path) -> bool {
    let read = |rel: &str| std::fs::read_to_string(app_dir.join(rel)).unwrap_or_default();
    let compact = |s: String| s.split_whitespace().collect::<String>();
    let feature = compact(read(
        "vendor/livewire/livewire/src/Features/SupportNavigate/SupportNavigate.php",
    ));
    let provider = compact(read(
        "vendor/livewire/livewire/src/LivewireServiceProvider.php",
    ));
    provider.contains("Features\\SupportNavigate\\SupportNavigate::class")
        && feature.contains("Vite::useScriptTagAttributes(['data-navigate-track'=>'reload',]);")
        && feature.contains("Vite::useStyleTagAttributes(['data-navigate-track'=>'reload',]);")
}

#[cfg(test)]
mod tests {
    use super::released;

    #[test]
    fn only_a_release_names_its_version() {
        for (installed, version) in [
            ("v12.75.0", Some("12.75.0")),
            ("13.45.0", Some("13.45.0")),
            ("13.x-dev", None),
            ("dev-master", None),
            ("v13.0.0-beta.1", None),
        ] {
            assert_eq!(released(installed).as_deref(), version, "{installed}");
        }
    }
}
