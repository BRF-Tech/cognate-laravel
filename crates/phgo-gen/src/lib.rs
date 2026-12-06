//! Phgo for Laravel generators: the Laravel Go target of Phrust's deterministic generators.
//!
//! Phrust reads the PHP app (facts, schema, decisions) into its release-independent IR
//! (`phrust_gen::analyze`); this crate renders that IR as a Laravel Go app
//! ([`target::laravel_go_0_2::LaravelGo02`], a `phrust_gen::target::Target`) and adds what
//! the Go target can't express yet to the report and the review list ([`notes`]). See
//! `docs/go.md`, "The Laravel Go target" and "IR → Laravel Go".

pub mod golang;
pub mod notes;
pub mod target;

pub use target::laravel_go_0_2::LaravelGo02;

/// The Go module of Phgo's own runtime (the bridge client), taken by a generated app that
/// uses the bridge with a `replace` to a local path (`--phgo-path`).
pub const PHGO_MODULE: &str = "github.com/brf-tech/phgo/go";

/// Renders an analysis with the Laravel Go target, then adds the target's own gaps and review
/// entries to the report (and `phrust/review.json`).
pub fn render(analysis: phrust_gen::Analysis, target: &LaravelGo02) -> phrust_gen::Generated {
    let mut generated = phrust_gen::render(analysis, target);
    notes::apply(&mut generated, target.take_notes());
    generated
}

/// The generated app's name when `--name` isn't given: `my-shop` -> `my-shop-go`.
pub fn default_name(app: &str) -> String {
    let rust = phrust_gen::package_name(app);
    format!("{}-go", rust.trim_end_matches("-rust"))
}
