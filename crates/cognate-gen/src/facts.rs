//! The generator's inputs: `cognate.php-facts/1` (routes, models), `cognate.audit/1` (optional:
//! layers, packages, constructs) and the app's own PHP sources, read on demand.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::Value;

use crate::http_middleware::HttpMiddleware;
use crate::model_events::ModelEvents;
use crate::php;
use crate::sources::{self, Sources};
use crate::{Error, Result};

/// A route as `route:list --json` prints it.
#[derive(Debug, Clone)]
pub struct PhpRoute {
    pub domain: Option<String>,
    pub methods: Vec<String>,
    pub uri: String,
    pub name: Option<String>,
    pub action: String,
    /// `route:list`'s, with the members its groups have in this app
    /// ([`crate::http_middleware::HttpMiddleware::apply`]).
    pub middleware: Vec<String>,
    /// `routes/web.php:6` for closures (php-facts adds it).
    pub path: Option<String>,
    /// The route's `where()` constraints, parameter -> PHP regex (php-facts reads them from the
    /// router; `route:list` doesn't print them). Global `Route::pattern()`s are included.
    pub wheres: BTreeMap<String, String>,
    /// The route's position in the router, which is the order PHP tries routes in. `None` with
    /// php-facts files from before the router stage.
    pub order: Option<usize>,
    /// The middleware the route leaves out (`->withoutMiddleware(..)`, `Route::excludedMiddleware`),
    /// as the router has it. `None` with older php-facts files, which don't record it.
    pub excluded_middleware: Option<Vec<String>>,
    /// The scheme the route is restricted to (`http` or `https`, from the route's action), or
    /// `None`. php-facts files from before the field have none for every route.
    pub scheme: Option<String>,
    /// The route takes the session's lock (`->block()`, or `session.block` for every route): PHP runs
    /// two requests of one session one after the other. php-facts files from before the field have it
    /// for no route.
    pub session_lock: bool,
    /// The route's middleware with every group and alias resolved, as the router runs it
    /// (`Router::gatherRouteMiddleware`). `None` with php-facts files from before the field.
    pub middleware_expanded: Option<Vec<String>>,
    /// The route's `defaults()`, in the order the route set them: (key, value), a value that
    /// isn't a scalar or null as `{"type": ..}`. PHP passes them to the handler after the
    /// parameters the path matched. `None` with php-facts files from before the field.
    pub defaults: Option<Vec<(String, Value)>>,
    /// The route's parameters a router binder resolves (`Route::bind`, `Route::model`): the
    /// router runs it before implicit binding, so the handler gets whatever it returns. `None`
    /// with php-facts files from before the field.
    pub explicit_bindings: Option<Vec<String>>,
    /// The handler parameters implicit route model binding resolves, as the router has them.
    /// `None` with php-facts files from before the field, and where php-facts couldn't read the
    /// handler's signature: the route's bindings are then unknown.
    pub bindings: Option<Vec<RouteBinding>>,
    /// What the route's middleware does in the PHP app that the generated app can't do: the
    /// route answers 501 ([`crate::http_middleware`]).
    pub unapplied: Vec<crate::http_middleware::Unapplied>,
}

/// A handler parameter implicit route model binding resolves (php-facts `bindings`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RouteBinding {
    /// The route parameter.
    pub parameter: String,
    /// The handler's variable (the parameter's name, or its camelCase form).
    pub variable: String,
    /// The class the handler's parameter names.
    pub class: String,
    /// Where the column comes from: `route` (the route's `{x:col}` field) or `model` (the
    /// model's getRouteKeyName()).
    pub field_from: String,
    /// Whether the class is an Eloquent model; `None` when php-facts couldn't make one.
    pub eloquent: Option<bool>,
    /// The column PHP's query compares the route value with.
    pub field: Option<String>,
    /// The class that declares getRouteKeyName() (`Illuminate\Database\Eloquent\Model` when the
    /// model keeps Laravel's).
    pub route_key_by: Option<String>,
    /// Where that declaration is written, `path:line`, relative to the app when it is the app's.
    pub route_key_at: Option<String>,
    /// Each route binding resolver method the class overrides, with the class declaring it.
    pub resolver_by: BTreeMap<String, String>,
    /// The exception php-facts hit making an instance of the class.
    pub error: Option<String>,
    /// Whether PHP scopes the binding to the route parameter before it (a child query through
    /// the parent's relation).
    pub scoped: bool,
    /// Whether the route lets soft-deleted models bind (`->withTrashed()`).
    pub trashed: bool,
}

impl PhpRoute {
    /// `GET|HEAD api/notes/{note}`, the way the report and the diff harness name a route.
    pub fn label(&self) -> String {
        format!("{} {}", self.methods.join("|"), self.uri)
    }

    /// The diff harness's route key: the first method and the URI.
    pub fn diff_key(&self) -> String {
        format!(
            "{} {}",
            self.methods.first().map_or("GET", String::as_str),
            self.uri
        )
    }
}

/// A model as `model:show --json` prints it.
#[derive(Debug, Clone)]
pub struct PhpModel {
    pub class: String,
    pub table: String,
    pub connection: Option<String>,
    pub attributes: Vec<PhpAttribute>,
    pub relations: Vec<PhpRelation>,
    /// The file PHPStan found the class in, if it ran.
    pub file: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PhpAttribute {
    pub name: String,
    pub cast: Option<String>,
    pub hidden: bool,
    /// In the model's `$appends`. model:show gives `null` for a column and `true` or `false`
    /// for an accessor that isn't one.
    pub appended: bool,
    pub fillable: bool,
    /// model:show gave it a column type: a column of the table (an accessor has none).
    pub column: bool,
}

#[derive(Debug, Clone)]
pub struct PhpRelation {
    pub name: String,
    pub kind: String,
    pub related: String,
}

/// What php-facts' events.php read from the booted app's event dispatcher.
#[derive(Debug, Clone, Default)]
pub struct EventFacts {
    /// Event class -> its listeners, in call order (a listener registered twice is here twice).
    pub listeners: BTreeMap<String, Vec<EventListener>>,
    /// Wildcard listeners' patterns (`orders.*`): one that matches an event's class name runs too.
    pub wildcards: Vec<String>,
}

/// One listener of an event, as the dispatcher holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventListener {
    /// A class and the method the dispatcher calls (`handle` by default); `queued`: the class
    /// implements `ShouldQueue`, so the dispatcher pushes it to the queue instead of calling it.
    Class {
        class: String,
        method: String,
        queued: bool,
    },
    /// A closure, at `file:line`.
    Closure(String),
    /// Something else (a listener the script couldn't name).
    Unknown(String),
}

/// What php-facts' mass-assignment.php read from the booted app: the switches Eloquent holds for
/// every model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MassAssignment {
    /// `Model::isUnguarded()`: `fill()` keeps every key.
    pub unguarded: bool,
    /// `Model::preventsSilentlyDiscardingAttributes()`: a key `fill()` doesn't keep throws.
    pub prevents_silent_discards: bool,
    /// `Model::$snakeAttributes`; true with older php-facts.
    pub snake_attributes: bool,
}

fn mass_assignment(v: &Value) -> Option<MassAssignment> {
    Some(MassAssignment {
        unguarded: v.get("unguarded")?.as_bool()?,
        prevents_silent_discards: v.get("prevents_silent_discards")?.as_bool()?,
        snake_attributes: v.get("snake_attributes") != Some(&Value::Bool(false)),
    })
}

fn event_facts(v: &Value) -> Option<EventFacts> {
    // PHP writes an empty map as `[]` when nothing makes it an object.
    let events = match v.get("events")? {
        Value::Array(none) if none.is_empty() => &serde_json::Map::new(),
        events => events.as_object()?,
    };
    let mut listeners = BTreeMap::new();
    for (event, list) in events {
        let list = list.as_array()?;
        let mut out = Vec::new();
        for l in list {
            if let Some(class) = l.get("class").and_then(Value::as_str) {
                out.push(EventListener::Class {
                    class: class.trim_start_matches('\\').to_owned(),
                    method: l
                        .get("method")
                        .and_then(Value::as_str)
                        .unwrap_or("handle")
                        .to_owned(),
                    queued: l.get("queued").and_then(Value::as_bool).unwrap_or(false),
                });
            } else if let Some(at) = l.get("closure").and_then(Value::as_str) {
                out.push(EventListener::Closure(at.to_owned()));
            } else {
                out.push(EventListener::Unknown(l.to_string()));
            }
        }
        listeners.insert(event.trim_start_matches('\\').to_owned(), out);
    }
    let wildcards = v
        .get("wildcards")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|w| w.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    Some(EventFacts {
        listeners,
        wildcards,
    })
}

/// The listeners and `$dispatchesEvents` model:show reports for a model, `None` when the entry
/// doesn't have them in the form `ModelInspector` writes.
fn model_events(raw: &Value) -> Option<ModelEvents> {
    let mut out = ModelEvents::default();
    for o in raw["observers"].as_array()? {
        let held = o["observer"].as_array()?.iter().map(string);
        out.listeners
            .entry(string(&o["event"])?)
            .or_default()
            .extend(held.collect::<Option<Vec<_>>>()?);
    }
    for e in raw["events"].as_array()? {
        out.dispatches
            .insert(string(&e["event"])?, string(&e["class"])?);
    }
    Some(out)
}

pub struct Facts {
    pub app_dir: PathBuf,
    /// The model list came from the fallback directory scan rather than PHPStan.
    pub(crate) scanned_models: bool,
    pub php_facts_schema: String,
    /// Request headers and body grants observed on the application's PHP routes.
    pub forward_guard: Option<Value>,
    pub php_facts_generated_at: Option<String>,
    /// One hash for the app's files the facts say something of. `None` with older php-facts.
    pub sources: Option<String>,
    /// The version of `laravel/framework` the facts were taken with (`generator.laravel`,
    /// `FactsCommand`'s installed versions); `None` when php-facts doesn't record one.
    pub laravel_version: Option<String>,
    /// The PHP versions the app declares it runs on (the root composer.json's `require.php`):
    /// what keys the behaviour PHP changed between minor versions ([`crate::php_range`]).
    pub php_range: crate::php_range::Range,
    pub routes: Vec<PhpRoute>,
    pub models: Vec<PhpModel>,
    /// The app's own service providers the PHP app loaded, in registration order
    /// (`laravel.providers`, php-facts' providers.php). `None` with older php-facts.
    pub providers: Option<Vec<String>>,
    /// The listeners the booted PHP app holds for each of its own event classes, in the order the
    /// dispatcher calls them (`laravel.events`, php-facts' events.php). `None` with older
    /// php-facts.
    pub events: Option<EventFacts>,
    /// What the booted PHP app's dispatcher holds for each model's own events, by model class
    /// (model:show's `observers` and `events`). A model whose entry doesn't record them isn't
    /// here ([`crate::model_events`]).
    pub model_events: BTreeMap<String, ModelEvents>,
    /// The registrations of model event listeners the app's source may make after the app has
    /// booted, read once on first use.
    model_event_sites: std::cell::OnceCell<Vec<crate::model_events::Site>>,
    /// The macros the booted app holds, its packages' among them, by class (`laravel.macros`,
    /// php-facts' macros.php). `None` with older php-facts.
    booted_macros: Option<BTreeMap<String, BTreeSet<String>>>,
    /// Those and the ones in the app's source ([`Self::macros`]).
    macros: std::cell::OnceCell<crate::macros::Macros>,
    /// [`Self::own_json_names`].
    own_json_names: std::cell::OnceCell<Option<String>>,
    /// The parameters of the app's own methods, by the method's name in lower case, read once on
    /// first use.
    own_params: std::cell::OnceCell<BTreeMap<String, BTreeSet<String>>>,
    /// The Blade directives the booted app and its packages registered (`laravel.blade_directives`,
    /// php-facts' blade-directives.php). `None` with older php-facts.
    pub blade_directives: Option<BTreeSet<String>>,
    /// The mass assignment switches of the booted app (`laravel.mass_assignment`, php-facts'
    /// mass-assignment.php). `None` with older php-facts.
    pub mass_assignment: Option<MassAssignment>,
    /// The middleware the app's HTTP kernel and router hold (`laravel.http_middleware`, php-facts'
    /// http-middleware.php). `None` with older php-facts: every route then answers 501.
    pub http_middleware: Option<HttpMiddleware>,
    /// How the app configures it ([`crate::http_settings`]).
    pub http_settings: crate::ir::HttpSettings,
    pub audit: Option<Value>,
    /// The code is generated for MySQL: the application starts only where its default connection is
    /// `mysql` (`DB_CONNECTION`).
    pub(crate) mysql: bool,
    /// PHP answers the routes the app may answer 501 to ([`crate::Untranslated::Php`]).
    pub(crate) php_answers: bool,
    /// PSR-4 prefixes (`App\`) and their directories, longest first.
    psr4: Vec<(String, PathBuf)>,
    cache: RefCell<HashMap<PathBuf, Rc<php::File>>>,
    /// The files that don't parse, looked for once before the first file is used.
    unparsed: std::cell::OnceCell<crate::unparsed::Unparsed>,
    /// A file that doesn't parse and that look didn't cover (`Facts::unexpected_unparsed`).
    unexpected: RefCell<Option<String>>,
    /// [`Self::tenancy`].
    tenancy: std::cell::OnceCell<crate::tenancy::Tenancy>,
    /// The app's language files, read once on first use.
    lang: std::cell::OnceCell<crate::lang::Loaded>,
    pub warnings: Vec<String>,
}

fn read_json(path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Error::new(format!("can't read {}: {e}", path.display())))?;
    serde_json::from_str(&text)
        .map_err(|e| Error::new(format!("{} isn't JSON: {e}", path.display())))
}

/// Reads a php-facts file, refusing one cognate-facts marked incomplete (`"status": "incomplete"`,
/// it exited 4: setup failed, model:show showed none of the app's models, or every artisan stage
/// failed). Generating from it would treat every model as one without columns or casts.
pub(crate) fn read_facts(path: &Path) -> Result<Value> {
    let facts = read_json(path)?;
    if facts["status"].as_str() == Some("incomplete") {
        return Err(Error::new(format!(
            "{} is incomplete: {}. cognate-facts exited 4 for it; make the app boot in the \
             work copy and collect the facts again (its errors[] say what failed).",
            path.display(),
            facts["status_reason"].as_str().unwrap_or("no reason given")
        )));
    }
    Ok(facts)
}

fn string(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

/// The routes of a php-facts document (`laravel.routes`), in the order `route:list` prints them.
pub fn routes_of(facts: &Value) -> Vec<PhpRoute> {
    let mut routes = facts["laravel"]["routes"]
        .as_array()
        .map(|routes| {
            routes
                .iter()
                .map(|r| PhpRoute {
                    domain: string(&r["domain"]).filter(|d| !d.is_empty()),
                    methods: r["method"]
                        .as_str()
                        .unwrap_or("GET")
                        .split('|')
                        .map(str::to_owned)
                        .collect(),
                    uri: string(&r["uri"]).unwrap_or_default(),
                    name: string(&r["name"]).filter(|n| !n.is_empty()),
                    action: string(&r["action"]).unwrap_or_else(|| "Closure".to_owned()),
                    middleware: r["middleware"]
                        .as_array()
                        .map(|m| m.iter().filter_map(string).collect())
                        .unwrap_or_default(),
                    path: string(&r["path"]),
                    wheres: r["wheres"]
                        .as_object()
                        .map(|w| {
                            w.iter()
                                .filter_map(|(k, v)| Some((k.clone(), string(v)?)))
                                .collect()
                        })
                        .unwrap_or_default(),
                    order: r["order"].as_u64().map(|o| o as usize),
                    excluded_middleware: r["excluded_middleware"]
                        .as_array()
                        .map(|m| m.iter().filter_map(string).collect()),
                    scheme: string(&r["scheme"]),
                    session_lock: r["session_lock"].as_bool().unwrap_or(false),
                    middleware_expanded: r["middleware_expanded"]
                        .as_array()
                        .map(|m| m.iter().filter_map(string).collect()),
                    defaults: r["defaults"].as_array().map(|d| {
                        d.iter()
                            .filter_map(|pair| {
                                let pair = pair.as_array()?;
                                Some((
                                    pair.first()?.as_str()?.to_owned(),
                                    pair.get(1).cloned().unwrap_or(Value::Null),
                                ))
                            })
                            .collect()
                    }),
                    explicit_bindings: r["explicit_bindings"]
                        .as_array()
                        .map(|b| b.iter().filter_map(string).collect()),
                    bindings: r["bindings"]
                        .as_array()
                        .map(|b| b.iter().map(route_binding).collect()),
                    unapplied: Vec::new(),
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    HttpMiddleware::apply(HttpMiddleware::of(facts).as_ref(), &mut routes);
    routes
}

/// One entry of a route's php-facts `bindings`.
fn route_binding(b: &Value) -> RouteBinding {
    RouteBinding {
        parameter: string(&b["parameter"]).unwrap_or_default(),
        variable: string(&b["variable"]).unwrap_or_default(),
        class: string(&b["class"]).unwrap_or_default(),
        field_from: string(&b["field_from"]).unwrap_or_default(),
        eloquent: b["eloquent"].as_bool(),
        field: string(&b["field"]),
        route_key_by: string(&b["route_key_by"]),
        route_key_at: string(&b["route_key_at"]),
        resolver_by: b["resolver_by"]
            .as_object()
            .map(|r| {
                r.iter()
                    .filter_map(|(k, v)| Some((k.clone(), string(v)?)))
                    .collect()
            })
            .unwrap_or_default(),
        error: string(&b["error"]),
        // Unknown counts as the riskier answer: scoped, trashed.
        scoped: b["scoped"].as_bool().unwrap_or(true),
        trashed: b["trashed"].as_bool().unwrap_or(true),
    }
}

/// Reads a php-facts file's routes only (what the connector's table needs).
pub fn load_routes(php_facts: &Path) -> Result<Vec<PhpRoute>> {
    Ok(routes_of(&read_facts(php_facts)?))
}

impl Facts {
    pub fn load(app_dir: &Path, php_facts: &Path, audit: Option<&Path>) -> Result<Facts> {
        let mut warnings = Vec::new();
        let facts = read_facts(php_facts)?;
        warnings.extend(sources::check(&facts, app_dir)?);
        let schema = facts["schema"].as_str().unwrap_or("").to_owned();
        if schema != "cognate.php-facts/1" {
            warnings.push(format!(
                "{} has schema {schema:?}; reading it as cognate.php-facts/1",
                php_facts.display()
            ));
        }
        let mut model_files = BTreeMap::new();
        if let Some(models) = facts["types"]["models"].as_array() {
            for m in models {
                if let (Some(class), Some(file)) = (string(&m["class"]), string(&m["file"])) {
                    model_files.insert(class, file);
                }
            }
        }
        let routes = routes_of(&facts);
        if routes.is_empty() {
            warnings.push(
                "php-facts has no routes: the route:list stage failed or didn't run (see its errors[])"
                    .to_owned(),
            );
        }
        let models = facts["laravel"]["models"]
            .as_array()
            .map(|models| {
                models
                    .iter()
                    .filter_map(|m| {
                        let raw = &m["raw"];
                        let class = string(&m["class"]).or_else(|| string(&raw["class"]))?;
                        Some(PhpModel {
                            table: string(&raw["table"]).unwrap_or_default(),
                            connection: string(&raw["database"]),
                            attributes: raw["attributes"]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .map(|a| PhpAttribute {
                                            name: string(&a["name"]).unwrap_or_default(),
                                            cast: string(&a["cast"]),
                                            hidden: a["hidden"].as_bool().unwrap_or(false),
                                            appended: a["appended"].as_bool().unwrap_or(false),
                                            fillable: a["fillable"].as_bool().unwrap_or(false),
                                            column: !a["type"].is_null(),
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
                            relations: raw["relations"]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .map(|r| PhpRelation {
                                            name: string(&r["name"]).unwrap_or_default(),
                                            kind: string(&r["type"]).unwrap_or_default(),
                                            related: string(&r["related"]).unwrap_or_default(),
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
                            file: model_files.get(&class).cloned(),
                            class,
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let audit = match audit {
            Some(path) => {
                let value = read_json(path)?;
                if value["schema"].as_str() != Some("cognate.audit/1") {
                    warnings.push(format!(
                        "{} isn't a cognate.audit/1 file; its fields are read where they match",
                        path.display()
                    ));
                }
                Some(value)
            }
            None => None,
        };
        let psr4 = read_psr4(app_dir);
        let (php_range, stale) =
            crate::php_range::read(app_dir, string(&facts["generator"]["php"]).as_deref());
        warnings.extend(stale);
        let mut facts = Facts {
            app_dir: app_dir.to_path_buf(),
            scanned_models: facts["stages"]["model:show"]["model_source"] == "scan",
            php_facts_schema: schema,
            forward_guard: facts["laravel"]["forward_guard"]
                .as_object()
                .filter(|v| !v.is_empty())
                .cloned()
                .map(Value::Object),
            php_facts_generated_at: string(&facts["generated_at"]),
            sources: Sources::of(&facts).map(|s| s.digest()),
            laravel_version: string(&facts["generator"]["laravel"]),
            php_range,
            providers: facts["laravel"]["providers"].as_array().map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.trim_start_matches('\\').to_owned()))
                    .collect()
            }),
            events: event_facts(&facts["laravel"]["events"]),
            blade_directives: facts["laravel"]["blade_directives"]
                .as_array()
                .map(|words| words.iter().filter_map(string).collect()),
            model_events: facts["laravel"]["models"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| {
                    let class = string(&m["class"]).or_else(|| string(&m["raw"]["class"]))?;
                    Some((class, model_events(&m["raw"])?))
                })
                .collect(),
            model_event_sites: std::cell::OnceCell::new(),
            booted_macros: facts["laravel"]["macros"].as_object().map(|macros| {
                let names = |names: &Value| {
                    let names = names.as_array().into_iter().flatten();
                    names.filter_map(string).collect()
                };
                let macros = macros.iter();
                macros
                    .map(|(class, of)| (class.clone(), names(of)))
                    .collect()
            }),
            macros: std::cell::OnceCell::new(),
            own_json_names: std::cell::OnceCell::new(),
            own_params: std::cell::OnceCell::new(),
            mass_assignment: mass_assignment(&facts["laravel"]["mass_assignment"]),
            http_middleware: HttpMiddleware::of(&facts).map(|http| http.read_sources(app_dir)),
            http_settings: crate::ir::HttpSettings::default(),
            routes,
            models,
            audit,
            mysql: false,
            php_answers: false,
            psr4,
            cache: RefCell::new(HashMap::new()),
            unparsed: std::cell::OnceCell::new(),
            unexpected: RefCell::new(None),
            tenancy: std::cell::OnceCell::new(),
            lang: std::cell::OnceCell::new(),
            warnings,
        };
        crate::http_settings::apply(&mut facts);
        Ok(facts)
    }

    /// The app's language files and locale settings (`lang.rs`), read on first use.
    pub fn lang(&self) -> &crate::lang::Loaded {
        self.lang.get_or_init(|| crate::lang::load(self))
    }

    /// Whether the current database may be a tenant's (`tenancy.rs`), read on first use.
    pub(crate) fn tenancy(&self) -> &crate::tenancy::Tenancy {
        self.tenancy.get_or_init(|| crate::tenancy::read(self))
    }

    /// The registrations of model event listeners php-facts' booted app may not have shown
    /// (`model_events::sites`), read on first use.
    pub fn model_event_sites(&self) -> &[crate::model_events::Site] {
        self.model_event_sites
            .get_or_init(|| crate::model_events::sites(self))
    }

    /// The macros of the app and its packages on the classes PHP passes calls on from, read once on
    /// first use.
    pub(crate) fn macros(&self) -> &crate::macros::Macros {
        self.macros
            .get_or_init(|| crate::macros::Macros::of(self, self.booted_macros.as_ref()))
    }

    /// Where the app may keep the names of relations and accessors in every model's JSON as the
    /// methods have them (`Model::$snakeAttributes = false`).
    pub(crate) fn own_json_names(&self) -> Option<&str> {
        let found = self.own_json_names.get_or_init(|| {
            let booted = self.mass_assignment.as_ref();
            if booted.is_some_and(|b| !b.snake_attributes) {
                return Some("the booted app has it false for every model".to_owned());
            }
            let mut found = None;
            for rel in self.app_php_files() {
                let Some(file) = self.parse(&rel) else {
                    continue;
                };
                let mut read = |e: &php::Expr| {
                    if let php::Expr::Assign { target, value, .. } = e
                        && matches!(&**target, php::Expr::StaticProp { name, .. } if name == "snakeAttributes")
                        && **value != php::Expr::Bool(true)
                    {
                        found.get_or_insert_with(|| format!("{rel} sets it"));
                    }
                };
                let methods = file.classes.iter().flat_map(|c| &c.methods);
                let bodies = methods.chain(&file.functions).map(|f| &f.body);
                for s in bodies.chain([&file.statements]).flatten() {
                    php::visit_stmt(s, &mut read);
                }
            }
            found
        });
        found.as_deref()
    }

    /// Whether a method of the app may be the one a call names an argument of: a method (or a
    /// model's scope) of that name has the parameter. `dispatch()` gives its arguments to the
    /// constructor. `None`: a spread argument, which any method of that name may take.
    pub fn own_parameter(&self, method: &str, name: Option<&str>) -> bool {
        let own = self.own_params.get_or_init(|| {
            let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            for file in self.app_php_files().iter().filter_map(|f| self.parse(f)) {
                for m in file.classes.iter().flat_map(|c| &c.methods) {
                    out.entry(m.name.to_ascii_lowercase())
                        .or_default()
                        .extend(m.params.iter().map(|p| p.name.clone()));
                }
            }
            out
        });
        let method = method.to_ascii_lowercase();
        let scope = format!("scope{method}");
        let made = method.starts_with("dispatch").then_some("__construct");
        [method.as_str(), scope.as_str()]
            .into_iter()
            .chain(made)
            .filter_map(|m| own.get(m))
            .any(|params| name.is_none_or(|n| params.contains(n)))
    }

    /// The file a class lives in, by the app's PSR-4 map (relative to the app).
    pub fn class_file(&self, fqn: &str) -> Option<String> {
        for (prefix, dir) in &self.psr4 {
            if let Some(rest) = fqn.strip_prefix(prefix.as_str()) {
                let rel = dir.join(format!("{}.php", rest.replace('\\', "/")));
                if self.app_dir.join(&rel).is_file() {
                    return Some(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        None
    }

    /// The app's files the PHP parser can't read in full (`unparsed.rs`).
    pub fn unparsed(&self) -> &crate::unparsed::Unparsed {
        self.unparsed.get_or_init(|| {
            let mut parsed = Vec::new();
            let unparsed = crate::unparsed::read(self, &mut parsed);
            let mut cache = self.cache.borrow_mut();
            for (rel, mut file) in parsed {
                crate::php_args::probe(&mut file);
                if unparsed.outside.contains(&rel) {
                    crate::unparsed::empty(&mut file);
                } else if let Some(why) = unparsed.replacement(&rel) {
                    crate::unparsed::replace_bodies(&mut file, &why);
                }
                cache.insert(self.app_dir.join(&rel), Rc::new(file));
            }
            unparsed
        })
    }

    /// A file that doesn't parse, was read, and isn't in [`Facts::unparsed`]: what was already
    /// read may depend on it, so the analysis can't stand.
    pub fn unexpected_unparsed(&self) -> Option<String> {
        self.unexpected.borrow().clone()
    }

    /// A file of the app, parsed once. `rel` is relative to the app; `.env*` and anything
    /// outside the app are refused. A file that doesn't parse, and every file when that reaches
    /// the whole app, comes without its function bodies (`unparsed.rs`).
    pub fn parse(&self, rel: &str) -> Option<Rc<php::File>> {
        let rel_path = Path::new(rel);
        if rel_path.is_absolute()
            || rel_path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            || rel_path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(".env"))
        {
            return None;
        }
        let unparsed = self.unparsed();
        let path = self.app_dir.join(rel_path);
        if let Some(file) = self.cache.borrow().get(&path) {
            return Some(file.clone());
        }
        let source = std::fs::read(&path).ok()?;
        let mut file = php::parse(&source);
        crate::php_args::probe(&mut file);
        if !crate::unparsed::is_blade(rel)
            && let Some(b) = crate::unparsed::broken(&file)
        {
            if crate::unparsed::outside(rel) {
                crate::unparsed::empty(&mut file);
            } else {
                self.unexpected
                    .borrow_mut()
                    .get_or_insert_with(|| format!("{rel}:{}: {}", b.line, b.message));
            }
        }
        if let Some(why) = unparsed.replacement(rel) {
            crate::unparsed::replace_bodies(&mut file, &why);
        }
        let file = Rc::new(file);
        self.cache.borrow_mut().insert(path, file.clone());
        Some(file)
    }

    /// A class by name, found through the PSR-4 map.
    pub fn class(&self, fqn: &str) -> Option<(String, Rc<php::File>)> {
        let rel = self.class_file(fqn)?;
        let file = self.parse(&rel)?;
        file.class(fqn)?;
        Some((rel, file))
    }

    /// `class`'s ancestors, nearest first: each the class the one before it extends, as its
    /// source names it (at most 16). The walk ends at a class that extends nothing or whose
    /// source the app hasn't got (a framework or package class, which `class()` doesn't find):
    /// that one is the last.
    pub fn ancestors(&self, class: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut current = class.trim_start_matches('\\').to_owned();
        while out.len() < 16 {
            let parent = self.class(&current).and_then(|(_, f)| {
                f.class(&current)
                    .and_then(|c| c.extends.clone())
                    .map(|p| p.trim_start_matches('\\').to_owned())
            });
            let Some(parent) = parent else {
                break;
            };
            out.push(parent.clone());
            current = parent;
        }
        out
    }

    /// The app's own PHP files: every `*.php` file (Blade templates included) under its PSR-4
    /// directories, `routes/`, `bootstrap/` and `resources/views/` (relative paths, sorted; links
    /// aren't followed).
    pub fn app_php_files(&self) -> Vec<String> {
        fn walk(app: &Path, rel: &Path, depth: usize, out: &mut Vec<String>) {
            let Ok(entries) = std::fs::read_dir(app.join(rel)) else {
                return;
            };
            for entry in entries.flatten() {
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let path = rel.join(entry.file_name());
                if kind.is_dir() && depth < 16 {
                    walk(app, &path, depth + 1, out);
                } else if kind.is_file() && path.extension().is_some_and(|e| e == "php") {
                    out.push(path.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        let mut out = Vec::new();
        let mut dirs: Vec<PathBuf> = self.psr4.iter().map(|(_, d)| d.clone()).collect();
        for d in ["routes", "bootstrap", "resources/views"] {
            dirs.push(PathBuf::from(d));
        }
        dirs.sort();
        dirs.dedup();
        for d in &dirs {
            walk(&self.app_dir, d, 0, &mut out);
        }
        out.sort();
        out.dedup();
        out
    }

    /// Source candidates for diagnostics when PHPStan was unavailable. Inspect
    /// app and Modules even without a PSR-4 map. Never traverse a link or vendor.
    pub(crate) fn model_sources(&self) -> Vec<String> {
        let mut files = Vec::new();
        let mut dirs = vec![PathBuf::from("app"), PathBuf::from("Modules")];
        while let Some(dir) = dirs.pop() {
            let root = self.app_dir.join(&dir);
            if root.is_symlink() {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(root) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let path = dir.join(entry.file_name());
                if kind.is_dir() && entry.file_name() != "vendor" {
                    dirs.push(path);
                } else if kind.is_file() && path.extension().is_some_and(|e| e == "php") {
                    let path = path.to_string_lossy().replace('\\', "/");
                    if !path.ends_with(".blade.php") {
                        files.push(path);
                    }
                }
            }
        }
        files.sort();
        files
    }

    /// Lists `*.php` files directly in a directory of the app (relative paths, sorted).
    pub fn php_files_in(&self, rel_dir: &str) -> Vec<String> {
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir(self.app_dir.join(rel_dir)) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.ends_with(".php") && entry.path().is_file() {
                    out.push(format!("{}/{name}", rel_dir.trim_end_matches('/')));
                }
            }
        }
        out.sort();
        out
    }

    /// The audit's layer for a class, when an audit was given (`filament_page`, `controller`, ...).
    pub fn audit_layer(&self, class: &str) -> Option<String> {
        let units = self.audit.as_ref()?["inventory"]["units"].as_array()?;
        units
            .iter()
            .find(|u| u["class"].as_str() == Some(class))
            .and_then(|u| u["layer"].as_str())
            .map(str::to_owned)
    }

    /// Direct Composer packages, from the audit.
    pub fn packages(&self) -> Vec<String> {
        self.audit
            .as_ref()
            .and_then(|a| a["packages"]["direct"].as_array())
            .map(|p| p.iter().filter_map(|p| string(&p["name"])).collect())
            .unwrap_or_default()
    }

    /// The app's name: its directory name.
    pub fn app_name(&self) -> String {
        self.app_dir
            .canonicalize()
            .unwrap_or_else(|_| self.app_dir.clone())
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "app".to_owned())
    }
}

/// PSR-4 prefixes from `composer.json` and `Modules/*/composer.json`, longest first.
fn read_psr4(app_dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut read = |composer: &Path, base: &Path| {
        let Ok(text) = std::fs::read_to_string(composer) else {
            return;
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        if let Some(map) = json["autoload"]["psr-4"].as_object() {
            for (prefix, dirs) in map {
                let dirs: Vec<String> = match dirs {
                    Value::String(d) => vec![d.clone()],
                    Value::Array(a) => a.iter().filter_map(string).collect(),
                    _ => Vec::new(),
                };
                for d in dirs {
                    out.push((prefix.clone(), base.join(d.trim_end_matches('/'))));
                }
            }
        }
    };
    read(&app_dir.join("composer.json"), Path::new(""));
    if let Ok(entries) = std::fs::read_dir(app_dir.join("Modules")) {
        let mut modules: Vec<_> = entries.flatten().map(|e| e.file_name()).collect();
        modules.sort();
        for m in modules {
            let base = Path::new("Modules").join(&m);
            read(&app_dir.join(&base).join("composer.json"), &base);
        }
    }
    // nwidart modules are often autoloaded as `Modules\` => `Modules/` by the app itself.
    out.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.0.cmp(&b.0)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A facts file cognate-facts marked incomplete (it exited 4: the app has models and
    /// model:show showed none of them, or every artisan stage failed) is refused with its reason,
    /// where both generators read the facts and where the connector reads the routes. Generating
    /// from it would treat every model as one without columns or casts.
    #[test]
    fn an_incomplete_facts_file_is_refused_with_its_reason() {
        let dir = tempfile::tempdir().unwrap();
        let facts = dir.path().join("php-facts.json");
        std::fs::write(
            &facts,
            r#"{"schema": "cognate.php-facts/1", "status": "incomplete", "status_reason": "model:show showed none of the app's 3 models", "laravel": {"routes": [], "models": []}}"#,
        )
        .unwrap();
        let refused = match Facts::load(dir.path(), &facts, None) {
            Ok(_) => panic!("an incomplete facts file was loaded"),
            Err(e) => e.to_string(),
        };
        assert!(
            refused.contains("incomplete")
                && refused.contains("model:show showed none of the app's 3 models"),
            "{refused}"
        );
        let refused = match load_routes(&facts) {
            Ok(_) => panic!("the routes of an incomplete facts file were read"),
            Err(e) => e.to_string(),
        };
        assert!(
            refused.contains("model:show showed none of the app's 3 models"),
            "{refused}"
        );

        std::fs::write(
            &facts,
            r#"{"schema": "cognate.php-facts/1", "laravel": {"routes": [], "models": []}}"#,
        )
        .unwrap();
        assert!(Facts::load(dir.path(), &facts, None).is_ok());
        assert!(load_routes(&facts).is_ok());
    }
}
