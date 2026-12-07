//! The seed table: Composer packages whose Laravel Rust counterpart is known for certain.
//!
//! It covers only Laravel Rust's built-in features (checked against the `laravel-rust` 0.1.4
//! crate source and its bundled guides), packages Cognate itself plans around, and dev tools.
//! Everything else is looked up on crates.io (see `crates_io`), never added here by guesswork.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Builtin,
    Crate,
    Bridge,
    Gap,
    DevTooling,
}

impl Kind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::Crate => "crate",
            Self::Bridge => "bridge",
            Self::Gap => "gap",
            Self::DevTooling => "dev-tooling",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "builtin" => Self::Builtin,
            "crate" => Self::Crate,
            "bridge" => Self::Bridge,
            "gap" => Self::Gap,
            "dev-tooling" => Self::DevTooling,
            _ => return None,
        })
    }
}

pub const ALL_KINDS: [Kind; 5] = [
    Kind::Builtin,
    Kind::Crate,
    Kind::Bridge,
    Kind::Gap,
    Kind::DevTooling,
];

pub struct Entry {
    /// A package name, or a vendor prefix ending in `/`.
    pub name: &'static str,
    pub kind: Kind,
    pub crates: &'static [&'static str],
    pub note: &'static str,
}

const fn e(name: &'static str, kind: Kind, note: &'static str) -> Entry {
    Entry {
        name,
        kind,
        crates: &[],
        note,
    }
}

const fn c(name: &'static str, crates: &'static [&'static str], note: &'static str) -> Entry {
    Entry {
        name,
        kind: Kind::Crate,
        crates,
        note,
    }
}

use Kind::{Bridge, Builtin, DevTooling, Gap};

/// Laravel Rust 0.1.4 references: module docs in `laravel-rust/src/*.rs` and `laravel-rust/docs/*.md`.
pub const SEED: &[Entry] = &[
    e(
        "laravel/framework",
        Builtin,
        "The framework itself. Blade views become MiniJinja templates; Laravel Rust 0.1.4 documents no localization (lang/) API.",
    ),
    e(
        "laravel/reverb",
        Builtin,
        "Broadcasting through Reverb (`reverb` feature).",
    ),
    e(
        "laravel/socialite",
        Builtin,
        "Partial: social login built in for Google, GitHub, Microsoft and GitLab; other providers need a custom OAuth 2.0 driver.",
    ),
    e(
        "laravel/scout",
        Builtin,
        "Search (`search` feature): database, Meilisearch, Typesense, Turbopuffer engines. No Algolia engine.",
    ),
    e(
        "meilisearch/meilisearch-php",
        Builtin,
        "Meilisearch search engine (`search` feature).",
    ),
    e(
        "typesense/typesense-php",
        Builtin,
        "Typesense search engine (`search` feature).",
    ),
    e(
        "laravel/pennant",
        Builtin,
        "Feature flags (`laravel::feature`).",
    ),
    e(
        "inertiajs/inertia-laravel",
        Builtin,
        "Inertia (`inertia` feature, on by default).",
    ),
    e(
        "laravel/octane",
        Builtin,
        "Not needed: Laravel Rust is a long-running async server. Audit static state instead.",
    ),
    e(
        "laravel/sanctum",
        Builtin,
        "Partial: session (SPA) authentication is built in; API tokens need a request guard you write (authentication guide).",
    ),
    e(
        "laravel/slack-notification-channel",
        Builtin,
        "Slack notification channel (`laravel::slack`).",
    ),
    e(
        "laravel/prompts",
        Builtin,
        "Console prompts (`laravel::console`).",
    ),
    e(
        "league/flysystem",
        Builtin,
        "Partial: local and S3 disks only.",
    ),
    e(
        "league/flysystem-aws-s3-v3",
        Builtin,
        "S3 disks (`s3` feature).",
    ),
    e("league/flysystem-local", Builtin, "Local disks."),
    e(
        "guzzlehttp/guzzle",
        Builtin,
        "The `Http` facade maps to `laravel::http::client`; direct Guzzle code needs a Rust HTTP client.",
    ),
    e(
        "predis/predis",
        Builtin,
        "Redis connections (`redis` feature).",
    ),
    e("resend/resend-laravel", Builtin, "Resend mailer."),
    e("resend/resend-php", Builtin, "Resend mailer."),
    e(
        "symfony/mailer",
        Builtin,
        "Partial: mail goes through Resend, Amazon SES or a custom transport. No SMTP transport is built in.",
    ),
    e(
        "symfony/process",
        Builtin,
        "Processes (`laravel::process`).",
    ),
    e("nesbot/carbon", Builtin, "Dates (`laravel::time`, Jiff)."),
    e("ramsey/uuid", Builtin, "UUIDs and ULIDs (`laravel::str`)."),
    e("symfony/uid", Builtin, "UUIDs and ULIDs (`laravel::str`)."),
    e(
        "monolog/monolog",
        Builtin,
        "Logging through `tracing` (stderr and daily channels, text or JSON).",
    ),
    e("vlucas/phpdotenv", Builtin, "Environment configuration."),
    e(
        "dragonmantank/cron-expression",
        Builtin,
        "Scheduling (`laravel::schedule`).",
    ),
    e(
        "nwidart/laravel-modules",
        Builtin,
        "Structural: each module becomes a crate in a Cargo workspace.",
    ),
    c(
        "aws/aws-sdk-php",
        &["aws-config", "aws-sdk-s3"],
        "S3, SES and SQS are Laravel Rust features; other AWS services use the AWS SDK for Rust.",
    ),
    c(
        "sentry/sentry-laravel",
        &["sentry"],
        "Laravel Rust's logging guide documents the `sentry` crate with its `tracing` layer.",
    ),
    e(
        "spatie/laravel-medialibrary",
        Bridge,
        "Cognate's bridge reference example (Phase 2).",
    ),
    e(
        "filament/",
        Gap,
        "No target: Filament for Rust has no API yet. Panels stay in PHP behind a route split.",
    ),
    e(
        "livewire/",
        Gap,
        "No target: Livewire has no Laravel Rust counterpart. Components stay in PHP.",
    ),
    e(
        "laravel/mcp",
        Gap,
        "No Laravel Rust counterpart; the `rmcp` crate has no Laravel integration.",
    ),
    e(
        "laravel/horizon",
        Gap,
        "Queue workers are built in; the Horizon dashboard has no counterpart.",
    ),
    e("laravel/pulse", Gap, "No counterpart."),
    e("laravel/passport", Gap, "No OAuth 2.0 server."),
    e(
        "stancl/tenancy",
        Gap,
        "Per-tenant database switching isn't documented; `#[model(connection = ...)]` is static.",
    ),
    e(
        "laravel/telescope",
        DevTooling,
        "Debug dashboard; no counterpart.",
    ),
    e("laravel/tinker", DevTooling, "REPL; no counterpart."),
    e("laravel/pail", DevTooling, ""),
    e("laravel/pint", DevTooling, ""),
    e("laravel/sail", DevTooling, ""),
    e("laravel/boost", DevTooling, ""),
    e("laravel/breeze", DevTooling, "Scaffolding."),
    e("nunomaduro/collision", DevTooling, ""),
    e("phpunit/phpunit", DevTooling, ""),
    e("pestphp/", DevTooling, ""),
    e("mockery/mockery", DevTooling, ""),
    e("fakerphp/faker", DevTooling, ""),
    e("larastan/larastan", DevTooling, ""),
    e("phpstan/", DevTooling, ""),
    e("rector/rector", DevTooling, ""),
    e("barryvdh/laravel-debugbar", DevTooling, ""),
    e("barryvdh/laravel-ide-helper", DevTooling, ""),
    e("spatie/laravel-ignition", DevTooling, ""),
    e("friendsofphp/php-cs-fixer", DevTooling, ""),
    e("squizlabs/php_codesniffer", DevTooling, ""),
];

/// The seed entry for a package: an exact name first, then a vendor prefix, then the
/// Filament or Livewire plugin rule.
pub fn lookup(package: &str) -> Option<&'static Entry> {
    SEED.iter()
        .find(|entry| entry.name == package)
        .or_else(|| {
            SEED.iter()
                .find(|entry| entry.name.ends_with('/') && package.starts_with(entry.name))
        })
        .or_else(|| plugin(package))
}

/// A third-party Filament or Livewire plugin (`saade/filament-fullcalendar`) is a gap like
/// the framework it plugs into.
fn plugin(package: &str) -> Option<&'static Entry> {
    let words: Vec<&str> = package.rsplit('/').next()?.split('-').collect();
    let target = if words.contains(&"filament") {
        "filament/"
    } else if words.contains(&"livewire") {
        "livewire/"
    } else {
        return None;
    };
    SEED.iter().find(|entry| entry.name == target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_names_win_over_prefixes() {
        assert_eq!(lookup("laravel/framework").unwrap().kind, Kind::Builtin);
        assert_eq!(lookup("filament/tables").unwrap().kind, Kind::Gap);
        assert_eq!(lookup("pestphp/pest").unwrap().kind, Kind::DevTooling);
        assert!(lookup("spatie/laravel-permission").is_none());
        assert_eq!(
            lookup("saade/filament-fullcalendar").unwrap().kind,
            Kind::Gap
        );
        assert_eq!(lookup("acme/livewire-tables").unwrap().kind, Kind::Gap);
        assert!(lookup("acme/filamentous").is_none());
    }

    #[test]
    fn names_are_unique() {
        let mut names: Vec<_> = SEED.iter().map(|e| e.name).collect();
        names.sort_unstable();
        let len = names.len();
        names.dedup();
        assert_eq!(len, names.len());
    }
}
