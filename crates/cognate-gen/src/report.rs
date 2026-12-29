//! The generator's report, `cognate.generate/2`: one entry per unit, with its status and why.

use std::collections::BTreeMap;

use serde::Serialize;

pub const SCHEMA: &str = "cognate.generate/2";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    /// Generated in full; still unaccepted until it passes the differential test.
    Generated,
    /// A route the app sends to PHP whole: PHP answers it, and nothing of it is translated.
    Forwarded,
    /// Generated with a missing part, a stub or a known behavior gap. The reasons say which.
    Partial,
    /// Not generated: stays in PHP. Only for units with no Laravel Rust target at all.
    #[serde(rename = "kept-in-PHP")]
    KeptInPhp,
    /// Generated in a form that denies, until a human decides (see `needs_decision`).
    #[serde(rename = "needs_decision")]
    NeedsDecision,
}

impl Status {
    /// The status once something of the unit isn't written after all.
    pub fn with_gap(self) -> Status {
        match self {
            Status::Generated | Status::Forwarded => Status::Partial,
            other => other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Model,
    Migration,
    Config,
    Route,
    Middleware,
    Handler,
    Input,
    Job,
    Command,
    Policy,
    /// Language files and the locale settings (`src/lang/`).
    Lang,
    Service,
    /// The app's exception rendering (`withExceptions` in `bootstrap/app.php`).
    Exceptions,
    /// One of the app's own methods a handler calls (a controller helper, a model's static
    /// method, a service that uses Eloquent): a function of `src/app_code.rs`.
    Function,
    /// Laravel's HTML error pages (`errors::404`, ...): which views were converted.
    ErrorPages,
}

/// Why something wasn't generated. The first three are the only acceptable "can't": each needs
/// evidence. `NotYet` is the generator's own coverage gap, to be closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GapClass {
    /// (a) Laravel Rust 0.1.4 has no counterpart (the evidence names the source checked).
    NoEquivalent,
    /// (b) A third-party package with no Rust counterpart (the evidence says whether the bridge
    /// could call it).
    ThirdParty,
    /// (c) A dynamic PHP feature (variable functions, `$$x`, `eval`, magic methods, ...).
    Dynamic,
    /// Not translated by this generator version yet.
    NotYet,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gap {
    pub class: GapClass,
    /// What wasn't translated: `view('landing')`, `$this->service->bookTable()`, ...
    pub construct: String,
    /// `app/Http/Controllers/KitchenController.php:40`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    pub evidence: String,
    /// For a (b) gap: how the bridge will reach the package. Third-party packages aren't
    /// ported: the PHP package keeps running in PHP and the Rust app talks to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bridge: Option<Bridge>,
}

/// How the Rust app reaches a third-party package that stays in PHP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Bridge {
    /// The body calls the package's API (`tenancy()->end()`, medialibrary `addMedia`): a bridge
    /// call in the middle of Rust code, which goes on with the answer.
    AdapterCall,
    /// The package owns the route (Filament, Livewire, Horizon, Scramble, Boost): the whole
    /// request goes to PHP and its response comes back.
    HttpForward,
    /// The package decides the tenant (stancl/tenancy): PHP resolves it, and the Rust app's own
    /// queries and later bridge calls run in that tenant's context.
    TenantContext,
    /// The body writes the PHP app's session (`POST /_cognate-bridge/session/write`): only under the
    /// keys the code proves, which the PHP side allows one by one.
    SessionWrite,
}

impl Bridge {
    /// The strategy for a (b) gap, by rule: tenancy decides a context, a package's own route or
    /// middleware is forwarded whole, anything else in a body is a call.
    pub fn for_gap(kind: Kind, g: &Gap) -> Bridge {
        let text = format!("{} {}", g.construct, g.evidence);
        if text.contains("stancl/tenancy")
            || text.contains("tenancy()")
            || text.contains("tenant()")
            || text.contains("InitializeTenancy")
            || text.contains("->run(")
        {
            return Bridge::TenantContext;
        }
        let whole_route = g.construct.ends_with(" route")
            || g.construct == "Filament page or resource"
            || g.construct == "Livewire component";
        match kind {
            Kind::Route | Kind::Middleware | Kind::Config => Bridge::HttpForward,
            Kind::Handler if whole_route => Bridge::HttpForward,
            _ => Bridge::AdapterCall,
        }
    }
}

/// A (b) construct the generated code reaches through the bridge: the package stays in PHP, and
/// the Rust app calls it, forwards to it, or runs in its context. Not a gap: the code is written.
#[derive(Debug, Clone, Serialize)]
pub struct Bridged {
    pub strategy: Bridge,
    /// The package or construct: `filament/filament`, `Filament::getPanel()`, ...
    pub construct: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// What the generated code does: `forwarded to PHP under /admin`, ...
    pub how: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Unit {
    pub kind: Kind,
    /// `model:App\Models\Note`, `route:GET|HEAD notes/{note}`, `config:billing`, ...
    pub id: String,
    pub status: Status,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<Gap>,
    /// (b) constructs wired to the bridge in the generated code.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bridged: Vec<Bridged>,
    /// The generated file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The PHP source (`file:line`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub details: BTreeMap<String, serde_json::Value>,
}

impl Unit {
    pub fn new(kind: Kind, id: impl Into<String>, status: Status) -> Self {
        Self {
            kind,
            id: id.into(),
            status,
            reasons: Vec::new(),
            gaps: Vec::new(),
            bridged: Vec::new(),
            file: None,
            source: None,
            details: BTreeMap::new(),
        }
    }

    pub fn reason(mut self, r: impl Into<String>) -> Self {
        self.reasons.push(r.into());
        self
    }

    pub fn file(mut self, f: impl Into<String>) -> Self {
        self.file = Some(f.into());
        self
    }

    pub fn source(mut self, s: Option<String>) -> Self {
        self.source = s;
        self
    }

    pub fn bridged(
        mut self,
        strategy: Bridge,
        construct: impl Into<String>,
        location: Option<String>,
        how: impl Into<String>,
    ) -> Self {
        self.bridged.push(Bridged {
            strategy,
            construct: construct.into(),
            location,
            how: how.into(),
        });
        self
    }

    pub fn detail(mut self, k: &str, v: impl Serialize) -> Self {
        self.details
            .insert(k.to_owned(), serde_json::to_value(v).unwrap_or_default());
        self
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Decision {
    pub unit: String,
    pub question: String,
    pub options: Vec<String>,
    /// What the generated code does until the decision is made.
    pub emitted: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The code an answer is bound to: copy it into the decisions file with the answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binds: Option<crate::decisions::Binds>,
    /// A decision in the decisions file that no longer applies, and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<String>,
}

/// An input whose authorization the generator proved from the app's own middleware.
#[derive(Debug, Clone, Serialize)]
pub struct Derived {
    pub unit: String,
    /// `middleware` (the only answer the generator derives this way; never `anyone`).
    pub answer: String,
    pub middleware: Vec<String>,
    /// Per middleware: its file and SHA-256, the guards that refuse with 401/403 and where it
    /// records the caller, each `file:line`.
    pub evidence: Vec<crate::derive::Evidence>,
}

/// A difference of the generated app's responses from PHP's that is there by design, and
/// how the differential test treats it: the target writes an `[[ignore]]` of `path` into
/// `cognate/cognate-diff.toml`, or `cargo cognate diff` compares it after named rules
/// (`cognate_diff::normalize::COOKIE_RULES`) that it counts in every run's summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KnownDifference {
    /// What differs, as a reader would see it in a response.
    pub what: String,
    /// The differential test's facts it covers (`cookie/<name>`, `cookie/*`).
    pub path: String,
    /// `ignored` (the `[[ignore]]`) or `normalised: <rule>, ...`.
    pub diff: String,
    pub why: String,
}

impl KnownDifference {
    /// How the differential test treats it, in words.
    pub fn treatment(&self) -> String {
        match self.diff.strip_prefix("normalised: ") {
            Some(rules) => format!("compared after the named rules {rules}"),
            None => "left out of the differential test".to_owned(),
        }
    }
}

/// A question for a human or the code owner (`review.rs`).
#[derive(Debug, Clone, Serialize)]
pub struct Review {
    pub unit: String,
    /// `authorization`.
    pub kind: String,
    pub question: String,
    /// What the generator read, with `file:line`.
    pub found: Vec<String>,
    /// Why it isn't a proof.
    pub why: String,
    /// The decision a human may approve, as a `cognate.decisions/1` entry; `null` when the
    /// generator proposes none (the project owner chooses among `options`).
    pub proposed: serde_json::Value,
    /// The ways out, when the generator proposes none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// What to change in the PHP so the generator proves it.
    pub owner_fix: Vec<String>,
}

/// An input whose authorization comes from a human decision (`--decisions`).
#[derive(Debug, Clone, Serialize)]
pub struct Decided {
    pub unit: String,
    pub decision: String,
    pub answer: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub middleware: Vec<String>,
    pub by: String,
    pub at: String,
}

/// The language lines the generated app answers from.
#[derive(Debug, Clone, Serialize, Default)]
pub struct LangSummary {
    /// Every locale with lines (JSON or groups).
    pub locales: Vec<String>,
    /// `lang/<locale>/<group>.php` tables (package overrides included).
    pub groups: usize,
    /// Lines in the group tables (leaves).
    pub lines: usize,
    /// Lines in the JSON tables.
    pub json_lines: usize,
    /// `config('app.locale')` and `config('app.fallback_locale')`, as generated.
    pub locale: String,
    pub fallback_locale: String,
    /// Translation calls, locale reads and translating views in translated bodies.
    pub uses: usize,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Coverage {
    /// Handler bodies (route actions) translated in full / attempted.
    pub methods_total: usize,
    pub methods_translated: usize,
    /// PHP expression nodes in the bodies / inside statements translated in full.
    pub expressions_total: usize,
    pub expressions_translated: usize,
    /// Untranslated methods (and their expressions) of classes only package code the bridge
    /// forwards to PHP uses (`forwarded.rs`): they run in PHP, not in the Rust app.
    #[serde(skip_serializing_if = "is_zero")]
    pub methods_forwarded: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub expressions_forwarded: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub schema: &'static str,
    pub generator: Generator,
    pub target: Target,
    pub inputs: Inputs,
    pub summary: Summary,
    pub routes: RouteSummary,
    pub coverage: Coverage,
    /// Localization: the language lines in `src/lang/`, when the app has any or uses them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<LangSummary>,
    pub units: Vec<Unit>,
    pub needs_decision: Vec<Decision>,
    /// Inputs whose authorization a human decided (`--decisions`), with the decision.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub decided: Vec<Decided>,
    /// Inputs whose authorization the generator proved from the app's own middleware
    /// (`derive.rs`), with the proof.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub derived: Vec<Derived>,
    /// What the generator can't answer from the code, with what it found, a proposed decision
    /// and what the code owner can change (`review.rs`; also `cognate/review.json`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub review: Vec<Review>,
    /// Gaps over all units, counted by class and construct.
    pub gaps: Vec<GapCount>,
    /// The (b) gaps by bridge strategy.
    pub bridge: BridgeSummary,
    /// Whose session the `web` routes use: `php` (through the bridge) or the app's `own`. Behind
    /// the connector an app with its own session has either every route with a session or none
    /// (`connector::table`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<&'static str>,
    /// The parts the generated app answers through the PHP app. It runs on its own only when
    /// there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs_php: Vec<NeedsPhp>,
    /// What isn't generated at all yet.
    pub deferred: Vec<Deferred>,
    /// Differences of the generated app's responses from PHP's that are there by design; the
    /// target names them (`Target::known_differences`) and tells the differential test to leave
    /// them out (`cognate/cognate-diff.toml`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub known_differences: Vec<KnownDifference>,
    pub warnings: Vec<String>,
    /// With `--diff`: which routes a differential test judged, and how (`diff_coverage.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_coverage: Option<crate::diff_coverage::DiffCoverage>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Generator {
    pub name: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct Target {
    pub id: &'static str,
    /// The legacy field name remains available to Rust callers during the transition.
    /// Reports serialize this as `target.version`. Prefer [`Target::version`] in Rust.
    #[serde(rename = "version")]
    pub laravel_rust: &'static str,
}

impl Target {
    /// The exact framework release used by this target.
    pub fn version(&self) -> &'static str {
        self.laravel_rust
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Inputs {
    pub app: String,
    pub php_facts: InputFile,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audit: Option<InputFile>,
    pub database: DatabaseInput,
}

#[derive(Debug, Clone, Serialize)]
pub struct InputFile {
    pub schema: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generated_at: Option<String>,
    /// Of php-facts: one hash for the files of the app they say something of
    /// ([`crate::sources::Sources::digest`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sources: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DatabaseInput {
    pub driver: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub schemas: Vec<String>,
    pub tables: usize,
    pub views: usize,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Summary {
    pub units: usize,
    pub by_status: BTreeMap<String, usize>,
    pub by_kind: BTreeMap<String, BTreeMap<String, usize>>,
}

/// The words of a route unit's reason that names its stubbed middleware ("2 middleware stubbed:
/// ..."), which `Report::body_only` keys on.
pub const MIDDLEWARE_STUBBED: &str = "middleware stubbed";

#[derive(Debug, Clone, Serialize, Default)]
pub struct RouteSummary {
    /// Routes in `route:list`.
    pub total: usize,
    /// Registered in the generated router (the rest are listed with the reason).
    pub registered: usize,
    /// Registered, with every middleware mapped and the body translated in full: the routes
    /// the differential test can judge.
    pub complete: usize,
    /// Registered and forwarded to the PHP app, which answers them (`Status::Forwarded`).
    /// None is counted complete.
    pub forwarded: usize,
    /// The routes whose handler body this target translated in full and that a stubbed
    /// middleware keeps from being complete: each answers 501 until that middleware is
    /// translated, and none is counted complete (`Report::body_only`).
    pub body_only: usize,
    /// Stub bodies, by category.
    pub stub_categories: BTreeMap<String, usize>,
    /// Route-level gaps: what keeps a route out of the router or makes its chain a stub.
    pub route_gaps: Vec<RouteGap>,
    /// What is left to PHP because it may answer 501 (`php_routes.rs`); none with
    /// `--untranslated=501`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub php: Option<PhpRoutes>,
}

/// The routes left to PHP, and the ones that may answer 501 all the same.
#[derive(Debug, Clone, Serialize, Default)]
pub struct PhpRoutes {
    /// The routes PHP answers, those under a package's forwarded prefix apart.
    pub routes: usize,
    /// Those of them that are translated, each with why it is PHP's all the same.
    pub translated: Vec<RouteWhy>,
    /// The app's own routes PHP lists too: those of `looked_at`, and those that share a path with
    /// one PHP gets requests of, where only PHP's router can tell some requests apart.
    pub listed_too: Vec<String>,
    /// The app's own routes whose requests PHP may still get: the ones whose input only it can
    /// judge, and the ones the code stops at before it did anything.
    pub looked_at: Vec<String>,
    /// The PHP version `--php` named, whose behaviour the code has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Those of `looked_at` whose code depends on that version, each with why: PHP gets their
    /// requests until it says that it runs it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub of_version: Vec<RouteWhy>,
    /// The app's own routes whose code may stop where only PHP knows the answer, each with why. PHP
    /// answers such a request from the start: the code did nothing before that can't be taken back.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub may_stop: Vec<RouteWhy>,
    /// The app's own routes that may answer 501 with PHP connected, each with why.
    pub may_answer_501: Vec<RouteWhy>,
}

/// A route, by its ID in the connector's table, with reasons.
#[derive(Debug, Clone, Serialize)]
pub struct RouteWhy {
    pub route: String,
    pub why: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RouteGap {
    pub route: String,
    pub gap: String,
    pub class: GapClass,
}

#[derive(Debug, Clone, Serialize)]
pub struct GapCount {
    pub class: GapClass,
    pub construct: String,
    pub count: usize,
    pub first: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bridge: Option<Bridge>,
}

/// The (b) constructs by bridge strategy: what the generated code wires to the bridge
/// (`wired`), and the (b) gaps it doesn't wire yet (`unwired`, the bridge's work list).
#[derive(Debug, Clone, Serialize, Default)]
pub struct BridgeSummary {
    /// Strategy -> number of (b) constructs, wired or not.
    pub by_strategy: BTreeMap<String, usize>,
    /// Strategy -> package or construct -> number, wired or not.
    pub by_package: BTreeMap<String, BTreeMap<String, usize>>,
    /// Strategy -> number wired in the generated code.
    pub wired: BTreeMap<String, usize>,
    /// Strategy -> number of (b) gaps left unwired.
    pub unwired: BTreeMap<String, usize>,
}

/// One reason the generated app needs the PHP app running (`Report::needs_php`).
#[derive(Debug, Clone, Serialize)]
pub struct NeedsPhp {
    /// The unit's id (`route:GET|HEAD admin`), or what the app uses.
    pub part: String,
    pub why: String,
}

impl NeedsPhp {
    /// The routes and handlers wired to the bridge, then what the whole app uses it for.
    pub fn of(bridge: &crate::ir::BridgeWiring, units: &[Unit]) -> Vec<NeedsPhp> {
        let mut parts: Vec<NeedsPhp> = units
            .iter()
            .filter(|u| matches!(u.kind, Kind::Route | Kind::Handler))
            .flat_map(|u| {
                u.bridged.iter().map(|b| NeedsPhp {
                    part: u.id.clone(),
                    why: format!("`{}`: {}", b.construct, b.how),
                })
            })
            .collect();
        parts.sort_by(|a, b| (&a.part, &a.why).cmp(&(&b.part, &b.why)));
        for guard in &bridge.guards {
            parts.push(NeedsPhp {
                part: format!("guard:{guard}"),
                why: "users of this session guard log in to PHP".to_owned(),
            });
        }
        if bridge.php_session {
            parts.push(NeedsPhp {
                part: "session".to_owned(),
                why: "the web routes were asked to keep PHP's session".to_owned(),
            });
        }
        if bridge.tenant || bridge.end_tenant {
            parts.push(NeedsPhp {
                part: "tenancy".to_owned(),
                why: "PHP resolves the tenant".to_owned(),
            });
        }
        parts
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Deferred {
    pub kind: String,
    pub count: usize,
    pub note: String,
}

/// A gap construct's count, first location and bridge strategy.
type GapTally = (usize, Option<String>, Option<Bridge>);

impl Report {
    pub fn finish(&mut self) {
        self.units
            .sort_by(|a, b| (a.kind, &a.id).cmp(&(b.kind, &b.id)));
        for u in &mut self.units {
            let kind = u.kind;
            for g in &mut u.gaps {
                if g.class == GapClass::ThirdParty && g.bridge.is_none() {
                    g.bridge = Some(Bridge::for_gap(kind, g));
                }
            }
        }
        let mut summary = Summary {
            units: self.units.len(),
            ..Summary::default()
        };
        let mut counts: BTreeMap<(GapClass, String), GapTally> = BTreeMap::new();
        let mut bridge = BridgeSummary::default();
        for u in &self.units {
            let status = serde_json::to_value(u.status)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            let kind = serde_json::to_value(u.kind)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            *summary.by_status.entry(status.clone()).or_default() += 1;
            *summary
                .by_kind
                .entry(kind)
                .or_default()
                .entry(status)
                .or_default() += 1;
            for w in &u.bridged {
                let name = serde_json::to_value(w.strategy)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default();
                *bridge.by_strategy.entry(name.clone()).or_default() += 1;
                *bridge.wired.entry(name.clone()).or_default() += 1;
                *bridge
                    .by_package
                    .entry(name)
                    .or_default()
                    .entry(w.construct.clone())
                    .or_default() += 1;
            }
            for g in &u.gaps {
                let e = counts
                    .entry((g.class, g.construct.clone()))
                    .or_insert((0, None, g.bridge));
                e.0 += 1;
                if e.1.is_none() {
                    e.1 = g.location.clone();
                }
                if let Some(b) = g.bridge {
                    let name = serde_json::to_value(b)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_default();
                    *bridge.by_strategy.entry(name.clone()).or_default() += 1;
                    *bridge.unwired.entry(name.clone()).or_default() += 1;
                    *bridge
                        .by_package
                        .entry(name)
                        .or_default()
                        .entry(g.construct.clone())
                        .or_default() += 1;
                }
            }
        }
        self.summary = summary;
        self.recount();
        let mut gaps: Vec<GapCount> = counts
            .into_iter()
            .map(|((class, construct), (count, first, bridge))| GapCount {
                class,
                construct,
                count,
                first,
                bridge,
            })
            .collect();
        gaps.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then(a.class.cmp(&b.class))
                .then(a.construct.cmp(&b.construct))
        });
        self.gaps = gaps;
        self.bridge = bridge;
        self.needs_decision.sort_by(|a, b| a.unit.cmp(&b.unit));
        self.decided.sort_by(|a, b| a.unit.cmp(&b.unit));
        self.routes
            .route_gaps
            .sort_by(|a, b| (&a.route, &a.gap).cmp(&(&b.route, &b.gap)));
    }

    /// The figures the units decide, counted from the units, so they are each target's own once
    /// a target has set its units' status and counts: the complete routes (the route units
    /// generated), the forwarded routes, the body-only routes (`Report::body_only`), the coverage totals (the sums of
    /// the units' own `methods`, `methods_translated`, `expressions` and
    /// `expressions_translated`) and the diff coverage's split of the judged routes by status.
    fn recount(&mut self) {
        self.routes.complete = self
            .units
            .iter()
            .filter(|u| u.kind == Kind::Route && u.status == Status::Generated)
            .count();
        self.routes.forwarded = self
            .units
            .iter()
            .filter(|u| u.status == Status::Forwarded)
            .count();
        self.routes.body_only = self.units.iter().filter(|u| Self::body_only(u)).count();
        let sum = |key: &str| -> usize {
            self.units
                .iter()
                .map(|u| {
                    u.details
                        .get(key)
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0) as usize
                })
                .sum()
        };
        self.coverage.methods_total = sum("methods");
        self.coverage.methods_translated = sum("methods_translated");
        self.coverage.expressions_total = sum("expressions");
        self.coverage.expressions_translated = sum("expressions_translated");
        if let Some(dc) = &mut self.diff_coverage {
            dc.complete = crate::diff_coverage::ClassCounts::default();
            dc.not_complete = crate::diff_coverage::ClassCounts::default();
            for u in self.units.iter().filter(|u| u.kind == Kind::Route) {
                let Some(d) = u.details.get("diff") else {
                    continue;
                };
                let class = d["class"].as_str().unwrap_or_default();
                let by = d["by"].as_str();
                if u.status == Status::Generated {
                    dc.complete.add_class(class, by);
                } else {
                    dc.not_complete.add_class(class, by);
                }
            }
        }
    }

    /// A route unit whose handler body the target translated in full (its `body` detail, which
    /// `whole_stub` turns to `stub`) and that names a stubbed middleware (`MIDDLEWARE_STUBBED`):
    /// one `routes.body_only` counts.
    pub fn body_only(unit: &Unit) -> bool {
        unit.kind == Kind::Route
            && unit.details.get("body").and_then(serde_json::Value::as_str) == Some("translated")
            && unit.reasons.iter().any(|r| r.contains(MIDDLEWARE_STUBBED))
    }

    /// A unit the target answers 501 for as a whole, or doesn't write: none of its code runs, so
    /// nothing of it counts as translated, and a route's body is a stub.
    pub fn whole_stub(unit: &mut Unit) {
        if unit.kind == Kind::Route {
            unit.details
                .insert("body".to_owned(), serde_json::json!("stub"));
        }
        for key in ["expressions_translated", "methods_translated"] {
            if let Some(v) = unit.details.get_mut(key) {
                *v = serde_json::json!(0);
            }
        }
    }
}

/// A unit's own coverage counts, in its `details` (`Report::finish` sums them): `methods` it
/// attempted, `methods_translated` in full, its PHP `expressions` and `expressions_translated`,
/// those inside statements translated in full that the generated code runs.
pub fn counts(
    unit: Unit,
    methods: usize,
    methods_translated: usize,
    expressions: usize,
    expressions_translated: usize,
) -> Unit {
    unit.detail("methods", methods)
        .detail("methods_translated", methods_translated)
        .detail("expressions", expressions)
        .detail("expressions_translated", expressions_translated)
}
