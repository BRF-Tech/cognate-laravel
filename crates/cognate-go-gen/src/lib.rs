//! Cognate for Laravel (Go target) generators: the Laravel Go target of Cognate's deterministic generators.
//!
//! Cognate reads the PHP app (facts, schema, decisions) into its release-independent IR
//! (`cognate_gen::analyze`); this crate renders that IR as a Laravel Go app
//! ([`target::laravel_go::LaravelGo`], a `cognate_gen::target::Target`) and adds what
//! the Go target can't express yet to the report and the review list ([`notes`]). See
//! `docs/go.md`, "The Laravel Go target" and "IR → Laravel Go".

pub mod golang;
pub mod notes;
pub mod target;

/// Temporary alias for [`LaravelGo`] at the crate root.
pub use self::LaravelGo as LaravelGo02;
pub use target::laravel_go::LaravelGo;

/// The Go module of the Go target's own runtime (the bridge client), taken by a generated app that
/// uses the bridge at the generator's own version, or with a `replace` to a local path
/// (`--cognate-go-path`).
pub const COGNATE_GO_MODULE: &str = "github.com/brf-tech/cognate-laravel/go";

/// Generates the app from what `cognate_gen::load` read, with the routes `Options::untranslated`
/// leaves to PHP.
///
/// # Errors
///
/// `cognate_gen::php_routes::settle`'s.
pub fn generate(
    options: &cognate_gen::Options,
    facts: cognate_gen::facts::Facts,
    db: cognate_gen::schema::DbSchema,
    target: &LaravelGo,
) -> cognate_gen::Result<cognate_gen::Generated> {
    let front = cognate_gen::php_routes::Front {
        name: "go",
        http: Some(notes::HTTP_STOPS),
        reads_all: true,
    };
    let write = |analysis| render(analysis, target);
    cognate_gen::php_routes::settle(options, facts, db, front, &cognate_gen::analyze, &write)
}

/// Renders an analysis with the Laravel Go target, then adds the target's own gaps and review
/// entries to the report (and `cognate/review.json`).
pub fn render(analysis: cognate_gen::Analysis, target: &LaravelGo) -> cognate_gen::Generated {
    let mut generated = cognate_gen::render(analysis, target);
    notes::apply(&mut generated, target.take_notes());
    generated
}

/// The generated app's name when `--name` isn't given: `my-shop` -> `my-shop-go`.
pub fn default_name(app: &str) -> String {
    let rust = cognate_gen::package_name(app);
    format!("{}-go", rust.trim_end_matches("-rust"))
}
