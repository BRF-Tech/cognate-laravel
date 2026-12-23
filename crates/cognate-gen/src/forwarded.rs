//! App classes that only forwarded routes reach. A package's routes (a Filament panel, Livewire)
//! run whole in PHP (`http_forward`), and with them every app class only their code uses: an
//! admin panel's form-schema builders (`Section::make()`, `Grid::make()`, a `Schema` parameter on
//! a class that describes a form). Their (b) constructs need no adapter, so they are `bridged`
//! with `http_forward` instead of being `adapter_call` gaps (docs/bridge.md, "What a package call
//! needs from the bridge").
//!
//! "Only forwarded routes reach it" is decided from the app's sources, conservatively: a service
//! class is forwarded-only when some file names it, and every file that names it (its short
//! name as a word, so an alias or a group `use` still counts) is code only forwarded routes run:
//! under a `Filament` directory when Filament's routes are forwarded, under `Livewire` when
//! Livewire's are, a forwarded route's action class, or another forwarded-only service class.
//! Any other mention (a controller, a job, a route file, a view, a comment) keeps the gaps.

use std::collections::{BTreeMap, BTreeSet};

use crate::facts::Facts;
use crate::ir::BridgeWiring;
use crate::report::{Bridge, Bridged, Coverage, GapClass, Kind, Status, Unit};

/// Moves the (b) gaps of service classes only forwarded routes reach to `bridged`
/// (`http_forward`). Their untranslated methods (`not_yet` gaps, v0.8) run in PHP too: the gaps
/// are dropped, the unit says so (`details.forwarded_only`), and `coverage.methods_forwarded`
/// counts the methods, apart from translated ones. A method only forwarded routes call, on a
/// class other code reaches too, is moved the same way.
pub fn bridge_forward_only_services(
    facts: &Facts,
    bridge: &BridgeWiring,
    units: &mut [Unit],
    coverage: &mut Coverage,
) {
    if bridge.forward.is_empty() {
        return;
    }
    let moves =
        |g: &crate::report::Gap| g.class == GapClass::ThirdParty || g.class == GapClass::NotYet;
    let candidates: BTreeSet<String> = units
        .iter()
        .filter(|u| u.kind == Kind::Service)
        .filter(|u| u.gaps.iter().any(moves))
        .filter_map(|u| u.id.strip_prefix("service:").map(str::to_owned))
        .collect();
    if candidates.is_empty() {
        return;
    }
    let packages: BTreeSet<&str> = bridge
        .forward
        .iter()
        .flat_map(|f| f.packages.iter().map(String::as_str))
        .collect();
    let mut segments = Vec::new();
    if packages.iter().any(|p| p.starts_with("filament/")) {
        segments.push("Filament");
    }
    if packages.iter().any(|p| p.starts_with("livewire/")) {
        segments.push("Livewire");
    }
    // The action classes of forwarded routes.
    let mut forwarded: BTreeSet<String> = BTreeSet::new();
    for u in units.iter().filter(|u| u.kind == Kind::Route) {
        if !u.bridged.iter().any(|b| b.strategy == Bridge::HttpForward) {
            continue;
        }
        if let Some(action) = u.details.get("php").and_then(|v| v.as_str())
            && let Some(class) = action.split('@').next()
            && let Some(file) = facts.class_file(class)
        {
            forwarded.insert(file);
        }
    }
    let in_forwarded_code = |file: &str| {
        forwarded.contains(file) || file.split('/').any(|segment| segments.contains(&segment))
    };

    // Every file that could name a service class.
    let mut files = Vec::new();
    for dir in [
        "app",
        "Modules",
        "routes",
        "bootstrap",
        "config",
        "resources/views",
        "database",
    ] {
        source_files(facts, dir, &mut files);
    }
    let texts: Vec<(String, String)> = files
        .into_iter()
        .filter_map(|f| {
            let text = std::fs::read_to_string(facts.app_dir.join(&f)).ok()?;
            Some((f, text))
        })
        .collect();

    // Every service class (not only the candidates: one forwarded-only class may be named
    // only by another).
    let services: BTreeMap<String, String> = units
        .iter()
        .filter(|u| u.kind == Kind::Service)
        .filter_map(|u| {
            let fqn = u.id.strip_prefix("service:")?;
            Some((fqn.to_owned(), facts.class_file(fqn)?))
        })
        .collect();
    let named_by: BTreeMap<&str, Vec<&str>> = services
        .iter()
        .map(|(fqn, own)| {
            let short = fqn.rsplit('\\').next().unwrap_or(fqn);
            let refs = texts
                .iter()
                .filter(|(f, text)| f != own && names(text, short))
                .map(|(f, _)| f.as_str())
                .collect();
            (fqn.as_str(), refs)
        })
        .collect();
    let mut only: BTreeSet<&str> = BTreeSet::new();
    loop {
        let only_files: BTreeSet<&str> = only
            .iter()
            .filter_map(|c| services.get(*c).map(String::as_str))
            .collect();
        let more: Vec<&str> = named_by
            .iter()
            .filter(|(class, refs)| {
                !only.contains(*class)
                    && !refs.is_empty()
                    && refs
                        .iter()
                        .all(|f| in_forwarded_code(f) || only_files.contains(f))
            })
            .map(|(class, _)| *class)
            .collect();
        if more.is_empty() {
            break;
        }
        only.extend(more);
    }

    // Methods only forwarded routes call, on classes that other code reaches too (a form-schema
    // method declared by an interface every catalog entry implements, which only the panel's
    // resource calls). Read from the parsed sources: every call of the method's name
    // (`->name(`, `?->name(`, `::name(`) and every string that spells it (a callable array) must
    // be in code only forwarded routes run. A Blade view that names it at all keeps the gaps.
    let only_files: BTreeSet<String> = only
        .iter()
        .filter_map(|c| services.get(*c).cloned())
        .collect();
    let parsed: Vec<(&str, Option<std::rc::Rc<crate::php::File>>, &str)> = texts
        .iter()
        .map(|(f, text)| {
            let php = if f.ends_with(".blade.php") {
                None
            } else {
                facts.parse(f)
            };
            (f.as_str(), php, text.as_str())
        })
        .collect();
    let method_refs = |name: &str| -> Vec<String> {
        parsed
            .iter()
            .filter(|(_, php, text)| match php {
                Some(file) => calls_method(file, name),
                None => names(text, name),
            })
            .map(|(f, _, _)| (*f).to_owned())
            .collect()
    };
    for u in units.iter_mut().filter(|u| u.kind == Kind::Service) {
        let Some(fqn) = u.id.strip_prefix("service:").map(str::to_owned) else {
            continue;
        };
        if only.contains(fqn.as_str()) || !candidates.contains(&fqn) {
            continue;
        }
        let Some(own) = services.get(&fqn) else {
            continue;
        };
        let Some(class) = facts.parse(own).and_then(|f| f.class(&fqn).cloned()) else {
            continue;
        };
        let mut kept = Vec::new();
        let mut moved = 0;
        let mut moved_methods: BTreeSet<String> = BTreeSet::new();
        for g in std::mem::take(&mut u.gaps) {
            let method = moves(&g)
                .then(|| gap_line(&g, own))
                .flatten()
                .and_then(|line| {
                    class
                        .methods
                        .iter()
                        .find(|m| m.line <= line && line <= m.end_line.max(m.line))
                })
                .filter(|m| !m.name.starts_with("__"));
            let Some(m) = method else {
                kept.push(g);
                continue;
            };
            let refs = method_refs(&m.name);
            if refs.is_empty()
                || !refs
                    .iter()
                    .all(|f| in_forwarded_code(f) || only_files.contains(f))
            {
                kept.push(g);
                continue;
            }
            if g.class == GapClass::NotYet {
                // An untranslated method only forwarded code calls runs in PHP: counted once.
                if moved_methods.insert(m.name.clone()) {
                    u.bridged.push(Bridged {
                        strategy: Bridge::HttpForward,
                        construct: format!("{fqn}::{}()", m.name),
                        location: g.location.clone(),
                        how: format!(
                            "only code that forwarded routes run calls `{}()` ({}): the method runs in the PHP app with those pages",
                            m.name,
                            refs.join(", ")
                        ),
                    });
                }
                continue;
            }
            moved += 1;
            u.bridged.push(Bridged {
                strategy: Bridge::HttpForward,
                construct: named_class(&g.evidence).unwrap_or_else(|| g.construct.clone()),
                location: g.location.clone(),
                how: format!(
                    "only code that forwarded routes run calls `{}()` ({}): it runs in the PHP app with those pages, no adapter",
                    m.name,
                    refs.join(", ")
                ),
            });
        }
        u.gaps = kept;
        if moved > 0 {
            u.reasons.push(
                "only forwarded routes call the methods whose signatures name a package's types: those constructs run in PHP (http_forward)".to_owned(),
            );
        }
        if !moved_methods.is_empty() {
            coverage.methods_forwarded += moved_methods.len();
            u.details.insert(
                "forwarded_methods".to_owned(),
                serde_json::json!(moved_methods),
            );
            finish_status(u);
        }
    }

    for u in units.iter_mut().filter(|u| u.kind == Kind::Service) {
        let Some(fqn) = u.id.strip_prefix("service:").map(str::to_owned) else {
            continue;
        };
        if !only.contains(fqn.as_str()) || !candidates.contains(&fqn) {
            continue;
        }
        let refs = named_by.get(fqn.as_str()).cloned().unwrap_or_default();
        let mut kept = Vec::new();
        let mut not_yet = 0;
        for g in std::mem::take(&mut u.gaps) {
            if g.class == GapClass::NotYet {
                not_yet += 1;
                continue;
            }
            if g.class != GapClass::ThirdParty {
                kept.push(g);
                continue;
            }
            u.bridged.push(Bridged {
                strategy: Bridge::HttpForward,
                construct: named_class(&g.evidence).unwrap_or_else(|| g.construct.clone()),
                location: g.location.clone(),
                how: format!(
                    "only code that forwarded routes run names `{fqn}` ({}): it runs in the PHP app with those pages, no adapter",
                    refs.join(", ")
                ),
            });
        }
        u.gaps = kept;
        u.reasons.push(
            "only forwarded routes reach this class: its third-party constructs run in PHP (http_forward)".to_owned(),
        );
        if not_yet > 0 {
            let detail = |k: &str| {
                u.details
                    .get(k)
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as usize
            };
            let methods = detail("methods").saturating_sub(detail("methods_translated"));
            let expressions =
                detail("expressions").saturating_sub(detail("expressions_translated"));
            coverage.methods_forwarded += methods;
            coverage.expressions_forwarded += expressions;
            u.bridged.push(Bridged {
                strategy: Bridge::HttpForward,
                construct: fqn.clone(),
                location: u.source.clone(),
                how: format!(
                    "only code that forwarded routes run names `{fqn}` ({}): its untranslated methods run in the PHP app with those pages",
                    refs.join(", ")
                ),
            });
            u.details.insert(
                "forwarded_only".to_owned(),
                serde_json::json!({
                    "users": refs,
                    "methods_forwarded": methods,
                    "gaps_dropped": not_yet,
                }),
            );
        }
        finish_status(u);
    }
}

/// A unit whose gaps all moved to the bridge is generated: what it doesn't translate runs in PHP.
fn finish_status(u: &mut Unit) {
    if u.gaps.is_empty() && u.status == Status::Partial {
        u.status = Status::Generated;
        u.reasons
            .retain(|r| !r.starts_with("methods whose body isn't translated"));
    }
}

/// `text` names `short` as a whole word (not inside a longer identifier).
fn names(text: &str, short: &str) -> bool {
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(short).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + short.len()..].chars().next();
        !before.is_some_and(is_ident) && !after.is_some_and(is_ident)
    })
}

/// The line of a gap located in `file` (`file:line`).
fn gap_line(g: &crate::report::Gap, file: &str) -> Option<u32> {
    let (f, line) = g.location.as_deref()?.rsplit_once(':')?;
    (f == file).then(|| line.parse().ok()).flatten()
}

/// Whether a parsed file calls a method named `name` (any receiver, any case, as PHP's method
/// names are) or spells it as a string, which a callable array or `method_exists` would use.
fn calls_method(file: &crate::php::File, name: &str) -> bool {
    use crate::php::{Expr, visit_stmt};
    let mut hit = false;
    let mut look = |e: &Expr| match e {
        Expr::MethodCall { method, .. } | Expr::StaticCall { method, .. }
            if method.eq_ignore_ascii_case(name) =>
        {
            hit = true
        }
        Expr::Str(s) if s.eq_ignore_ascii_case(name) => hit = true,
        _ => {}
    };
    let mut bodies: Vec<&[crate::php::Stmt]> = vec![&file.statements];
    for f in &file.functions {
        bodies.push(&f.body);
    }
    for c in &file.classes {
        for m in &c.methods {
            bodies.push(&m.body);
        }
    }
    for body in bodies {
        for s in body {
            visit_stmt(s, &mut look);
        }
    }
    let mut defaults = |e: &Expr| crate::php::visit_expr(e, &mut look);
    for c in &file.classes {
        for (_, e) in &c.constants {
            defaults(e);
        }
        for p in &c.properties {
            if let Some(e) = &p.default {
                defaults(e);
            }
        }
    }
    hit
}

/// The first `` `name` `` in a gap's evidence: the package class it names.
fn named_class(evidence: &str) -> Option<String> {
    let start = evidence.find('`')? + 1;
    let end = evidence[start..].find('`')? + start;
    Some(evidence[start..end].to_owned())
}

/// Every `*.php` file (Blade views included) under a directory of the app, without `vendor/`.
fn source_files(facts: &Facts, rel: &str, out: &mut Vec<String>) {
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
                source_files(facts, &path, out);
            }
        } else if ft.is_file() && name.ends_with(".php") {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::ForwardPrefix;

    fn write(dir: &std::path::Path, rel: &str, text: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn a_form_builder_only_the_panel_uses_is_forwarded() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        write(
            app,
            "composer.json",
            r#"{"autoload": {"psr-4": {"App\\": "app/"}}}"#,
        );
        write(
            app,
            "php-facts.json",
            r#"{"schema": "cognate.php-facts/1", "laravel": {"routes": [], "models": []}}"#,
        );
        // Only the panel's resource names it.
        write(
            app,
            "app/Forms/NoteFields.php",
            "<?php\n\nnamespace App\\Forms;\n\nuse Filament\\Schemas\\Components\\Section;\nuse Filament\\Schemas\\Schema;\n\nclass NoteFields\n{\n    public static function configure(Schema $schema): Schema\n    {\n        return $schema->components([Section::make('Note')]);\n    }\n}\n",
        );
        // The panel and a controller name it.
        write(
            app,
            "app/Forms/Shared.php",
            "<?php\n\nnamespace App\\Forms;\n\nuse Filament\\Schemas\\Components\\Grid;\n\nclass Shared\n{\n    public static function grid(): Grid\n    {\n        return Grid::make(2);\n    }\n}\n",
        );
        write(
            app,
            "app/Filament/Resources/NoteResource.php",
            "<?php\n\nnamespace App\\Filament\\Resources;\n\nuse App\\Forms\\NoteFields;\nuse App\\Forms\\Shared;\n\nclass NoteResource\n{\n    public static function form($schema)\n    {\n        return NoteFields::configure($schema)->components([Shared::grid()]);\n    }\n}\n",
        );
        write(
            app,
            "app/Http/Controllers/NoteController.php",
            "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Forms\\Shared;\n\nclass NoteController\n{\n    public function grid()\n    {\n        return Shared::grid();\n    }\n}\n",
        );
        let facts = Facts::load(app, &app.join("php-facts.json"), None).expect("facts");
        let mut units = crate::services::analyze(&facts, &BTreeSet::new()).units;
        let third_party = |units: &[Unit], id: &str| {
            units
                .iter()
                .find(|u| u.id == id)
                .map(|u| {
                    u.gaps
                        .iter()
                        .filter(|g| g.class == GapClass::ThirdParty)
                        .count()
                })
                .unwrap_or_default()
        };
        assert!(third_party(&units, "service:App\\Forms\\NoteFields") > 0);
        assert!(third_party(&units, "service:App\\Forms\\Shared") > 0);

        // Without forwarded routes nothing changes.
        let mut unchanged = units.clone();
        bridge_forward_only_services(
            &facts,
            &BridgeWiring::default(),
            &mut unchanged,
            &mut Coverage::default(),
        );
        assert!(third_party(&unchanged, "service:App\\Forms\\NoteFields") > 0);

        let bridge = BridgeWiring {
            forward: vec![ForwardPrefix {
                prefix: "/admin".to_owned(),
                packages: vec!["filament/filament".to_owned()],
                routes: 3,
                session: true,
            }],
            ..BridgeWiring::default()
        };
        bridge_forward_only_services(&facts, &bridge, &mut units, &mut Coverage::default());
        let fields = units
            .iter()
            .find(|u| u.id == "service:App\\Forms\\NoteFields")
            .unwrap();
        assert_eq!(third_party(&units, "service:App\\Forms\\NoteFields"), 0);
        assert!(!fields.bridged.is_empty());
        assert!(
            fields
                .bridged
                .iter()
                .all(|b| b.strategy == Bridge::HttpForward)
        );
        assert!(
            fields
                .bridged
                .iter()
                .any(|b| b.how.contains("app/Filament/Resources/NoteResource.php"))
        );
        // A controller names `Shared`: the Rust app may call it, so its gaps stay.
        assert!(third_party(&units, "service:App\\Forms\\Shared") > 0);
    }

    #[test]
    fn a_method_only_the_panel_calls_is_forwarded() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        write(
            app,
            "composer.json",
            r#"{"autoload": {"psr-4": {"App\\": "app/"}}}"#,
        );
        write(
            app,
            "php-facts.json",
            r#"{"schema": "cognate.php-facts/1", "laravel": {"routes": [], "models": []}}"#,
        );
        // A catalog entry: a controller reads its key, only the panel builds its form.
        write(
            app,
            "app/Catalog/InvoiceKind.php",
            "<?php\n\nnamespace App\\Catalog;\n\nuse Filament\\Schemas\\Schema;\n\n/** form(): the panel renders it. */\nclass InvoiceKind\n{\n    public function key(): string\n    {\n        return 'invoice';\n    }\n\n    public function form(Schema $schema): Schema\n    {\n        return $schema;\n    }\n\n    public function columns(Schema $schema): Schema\n    {\n        return $schema;\n    }\n}\n",
        );
        write(
            app,
            "app/Filament/Resources/InvoiceResource.php",
            "<?php\n\nnamespace App\\Filament\\Resources;\n\nuse App\\Catalog\\InvoiceKind;\n\nclass InvoiceResource\n{\n    public static function form($schema)\n    {\n        return (new InvoiceKind)->form($schema);\n    }\n}\n",
        );
        write(
            app,
            "app/Http/Controllers/InvoiceController.php",
            "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Catalog\\InvoiceKind;\n\nclass InvoiceController\n{\n    public function show()\n    {\n        $kind = new InvoiceKind;\n\n        return [$kind->key(), [$kind, 'columns']];\n    }\n}\n",
        );
        let facts = Facts::load(app, &app.join("php-facts.json"), None).expect("facts");
        let mut units = crate::services::analyze(&facts, &BTreeSet::new()).units;
        let gaps_at = |units: &[Unit], line: &str| {
            units
                .iter()
                .find(|u| u.id == "service:App\\Catalog\\InvoiceKind")
                .map(|u| {
                    u.gaps
                        .iter()
                        .filter(|g| {
                            g.class == GapClass::ThirdParty
                                && g.location.as_deref().is_some_and(|l| l.ends_with(line))
                        })
                        .count()
                })
                .unwrap_or_default()
        };
        assert!(
            gaps_at(&units, ":15") > 0,
            "form()'s signature names a package type"
        );
        assert!(gaps_at(&units, ":20") > 0, "columns()'s too");
        let bridge = BridgeWiring {
            forward: vec![ForwardPrefix {
                prefix: "/admin".to_owned(),
                packages: vec!["filament/filament".to_owned()],
                routes: 3,
                session: true,
            }],
            ..BridgeWiring::default()
        };
        bridge_forward_only_services(&facts, &bridge, &mut units, &mut Coverage::default());
        // The controller names the class, so the class isn't forwarded-only; `form()` is: only
        // the panel's resource calls it (the docblock that mentions it isn't a call).
        assert_eq!(gaps_at(&units, ":15"), 0);
        let kind = units
            .iter()
            .find(|u| u.id == "service:App\\Catalog\\InvoiceKind")
            .unwrap();
        assert!(
            kind.bridged
                .iter()
                .any(|b| b.strategy == Bridge::HttpForward
                    && b.how.contains("`form()`")
                    && b.how.contains("app/Filament/Resources/InvoiceResource.php"))
        );
        // `columns()` is spelled in a callable array in a controller: its gap stays.
        assert!(gaps_at(&units, ":20") > 0);
    }

    #[test]
    fn names_are_whole_words() {
        assert!(names("use App\\Forms\\NoteFields;", "NoteFields"));
        assert!(!names("use App\\Forms\\NoteFieldsV2;", "NoteFields"));
        assert!(!names("$myNoteFields", "NoteFields"));
    }
}
