//! Whether the current database may be a tenant's: the one place that answers it. Every reader
//! that translates a change of the tenant, or whose code differs in one, asks here.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::facts::Facts;

/// What the app shows ([`Facts::tenancy`]).
#[derive(Debug, Default)]
pub(crate) struct Tenancy {
    /// Where it shows that it has tenants.
    pub tenants: Option<String>,
    /// Where its code may make another connection the default one while it runs.
    pub moved: Option<String>,
}

/// Reads the app's files, comments and strings included: a mention counts, which only ever keeps
/// more in PHP.
pub(crate) fn read(facts: &Facts) -> Tenancy {
    let mut out = Tenancy {
        tenants: installed(facts)
            .or_else(|| middleware(facts))
            .or_else(|| model(facts)),
        moved: None,
    };
    for rel in crate::unparsed::candidates(facts) {
        if crate::unparsed::outside(&rel) || rel.starts_with("vendor/") {
            continue;
        }
        let Ok(text) = std::fs::read(facts.app_dir.join(&rel)) else {
            out.moved
                .get_or_insert_with(|| format!("{rel}, which can't be read"));
            continue;
        };
        let text = String::from_utf8_lossy(&text);
        let at = |at: usize| format!("{rel}:{}", text[..at].matches('\n').count() + 1);
        if out.tenants.is_none() {
            out.tenants = uses_tenants(&text).map(at);
        }
        // A config file only gives the values the app starts with.
        if out.moved.is_none() && !rel.starts_with("config/") {
            out.moved = moves_the_default(&text).map(at);
        }
        if out.tenants.is_some() && out.moved.is_some() {
            break;
        }
    }
    out
}

/// A tenancy package or its settings.
fn installed(facts: &Facts) -> Option<String> {
    for (path, dir) in [
        ("vendor/stancl/tenancy", true),
        ("config/tenancy.php", false),
    ] {
        let at = facts.app_dir.join(path);
        if (dir && at.is_dir()) || (!dir && at.is_file()) {
            return Some(path.to_owned());
        }
    }
    if let Some(name) = facts.packages().into_iter().find(|p| of_tenants(p)) {
        return Some(format!("{name} (the audit's packages)"));
    }
    ["composer.json", "composer.lock"].iter().find_map(|file| {
        let text = std::fs::read(facts.app_dir.join(file)).ok()?;
        let Ok(composer) = serde_json::from_slice::<Value>(&text) else {
            return Some(format!("{file}, which isn't JSON"));
        };
        let required = composer["require"].as_object().into_iter().flatten();
        let locked = composer["packages"].as_array().into_iter().flatten();
        required
            .map(|(name, _)| name.as_str())
            .chain(locked.filter_map(|p| p["name"].as_str()))
            .find(|name| of_tenants(name))
            .map(|name| format!("{name} ({file})"))
    })
}

/// Whether a package's name says that it is about tenants (and not about maintenance).
fn of_tenants(name: &str) -> bool {
    let name = name.to_ascii_lowercase().replace("maintenan", "");
    name.contains("tenan")
}

/// A package's middleware on a route. The app's own is read with its other files.
fn middleware(facts: &Facts) -> Option<String> {
    facts
        .routes
        .iter()
        .flat_map(|r| {
            r.middleware
                .iter()
                .chain(r.middleware_expanded.iter().flatten())
        })
        .find(|m| {
            let class = m.split(':').next().unwrap_or(m);
            !class.starts_with("App\\") && !class.starts_with("Modules\\") && of_tenants(class)
        })
        .map(|m| format!("the middleware `{m}`"))
}

fn model(facts: &Facts) -> Option<String> {
    facts
        .models
        .iter()
        .find(|m| crate::models::tenant_model(facts, &m.class))
        .map(|m| format!("the model `{}`", m.class))
}

/// `tenancy()`, `tenant()`, or a class of stancl/tenancy or of another such package.
fn uses_tenants(text: &str) -> Option<usize> {
    static NAMES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:(tenancy|tenant)\s*\(|function\s+\\?tenancy\s*(?:;|\bas\b)|stancl\\|multi-?tenancy\\)")
            .expect("a valid pattern")
    });
    NAMES.captures_iter(text).find_map(|c| {
        let at = c.get(0)?.start();
        // A method or a function of the app's own has the name too: a relation to its tenant.
        let before = text[..at].trim_end();
        let own = c.get(1).is_some()
            && (["->", "::", "$"].iter().any(|p| before.ends_with(p))
                || before.to_ascii_lowercase().ends_with("function"));
        (!own).then_some(at)
    })
}

/// A call that changes the default connection, or a write of its settings.
fn moves_the_default(text: &str) -> Option<usize> {
    static CALLS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:setDefaultConnection|usingConnection|connectUsing|setConnectionResolver|DB\s*::\s*(?:purge|reconnect))\b")
            .expect("a valid pattern")
    });
    static SETTINGS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)['"]database\.(?:default|connections)\b|(?:\bconfig\s*\(\s*\[\s*|\bset\s*\(\s*(?:\[\s*)?)['"]database['"]"#)
            .expect("a valid pattern")
    });
    static READ: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:\bconfig|\bConfig\s*::\s*(?:get|string|array)|->\s*(?:get|string|array))\s*\(\s*$")
            .expect("a valid pattern")
    });
    let set = SETTINGS
        .find_iter(text)
        .map(|m| m.start())
        .find(|at| !READ.is_match(&text[line_before(text, *at)..*at]));
    [CALLS.find(text).map(|m| m.start()), set]
        .into_iter()
        .flatten()
        .min()
}

/// The start of the line before the one of `at`.
fn line_before(text: &str, at: usize) -> usize {
    let line = text[..at].rfind('\n').unwrap_or(0);
    text[..line].rfind('\n').unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_shows_tenants() {
        for (name, tenants) in [
            ("stancl/tenancy", true),
            ("spatie/laravel-multitenancy", true),
            (
                "Stancl\\Tenancy\\Middleware\\InitializeTenancyByDomain",
                true,
            ),
            ("PreventRequestsDuringMaintenance", false),
            ("acme/laravel-maintenance", false),
        ] {
            assert_eq!(of_tenants(name), tenants, "{name}");
        }
        for text in [
            "tenancy()->initialize($berth);",
            "\\tenancy ()->end();",
            "['key'=>tenant('id')]",
            "Tenancy()->central($f);",
            "use function tenancy as current;",
            "use Stancl\\Tenancy\\Facades\\Tenancy;",
            "use Spatie\\Multitenancy\\Models\\Tenant;",
        ] {
            assert!(uses_tenants(text).is_some(), "{text}");
        }
        for text in [
            "public function tenant() { return $this->belongsTo(Tenant::class); }",
            "$flat->tenant()->first(); Flat::tenant(); $flat?->tenant();",
            "$subtenant(1); subtenant(1);",
            "'tenant_id' => 1, Tenancy::where('id', 1)",
        ] {
            assert_eq!(uses_tenants(text), None, "{text}");
        }
    }

    #[test]
    fn what_moves_the_default_connection() {
        for text in [
            "DB::setDefaultConnection($name);",
            "DB::usingConnection('b', $f);",
            "DB::purge();",
            "config(['database.default' => 'b']);",
            "config([\"database.connections.$name\" => $all]);",
            "Config::set('database.connections.mysql.database', $name);",
            "config()->set('database.default', 'b');",
            "config(['database' => $all]);",
            "config('database.default'); config(['database.default' => 'b']);",
        ] {
            assert!(moves_the_default(text).is_some(), "{text}");
        }
        for text in [
            "config('database.default') === 'sqlite'",
            "config(\n    'database.connections.mysql.database'\n)",
            "Config::get('database.default'); config()->get('database.default', 'a');",
            "return ['mail', 'database'];",
        ] {
            assert_eq!(moves_the_default(text), None, "{text}");
        }
    }
}
