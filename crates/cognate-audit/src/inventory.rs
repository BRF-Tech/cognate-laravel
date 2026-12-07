//! Sorts each file into a layer (model, controller, Filament resource, ...) from its path and
//! the classes it declares. Rules are listed in `docs/audit.md`.

use std::collections::HashMap;

use crate::scan::{ClassFacts, ClassKind, FileFacts};
use crate::walk::FileKind;

/// Layer identifiers, in the order the report lists them.
pub const LAYERS: &[&str] = &[
    "filament_resource",
    "filament_page",
    "filament_widget",
    "filament_other",
    "livewire",
    "mcp",
    "controller",
    "middleware",
    "form_request",
    "api_resource",
    "model",
    "migration",
    "factory_seeder",
    "job",
    "event_listener",
    "command",
    "provider",
    "policy",
    "notification_mail",
    "observer",
    "enum",
    "service",
    "route",
    "config",
    "lang",
    "view",
    "view_filament_livewire",
    "other",
    "test",
];

/// The class map of the whole app: fully qualified name -> parent's fully qualified name.
pub struct Classes {
    parents: HashMap<String, Option<String>>,
}

impl Classes {
    pub fn new<'a>(classes: impl Iterator<Item = &'a ClassFacts>) -> Self {
        let parents = classes
            .filter(|c| c.kind != ClassKind::Anonymous)
            .map(|c| (c.fqn.clone(), c.extends.clone()))
            .collect();
        Self { parents }
    }

    /// The class's parent, grandparent, ... as far as the app declares them, plus the first
    /// ancestor outside the app (a framework class, usually).
    pub fn ancestors(&self, class: &ClassFacts) -> Vec<String> {
        let mut out = Vec::new();
        let mut next = class.extends.clone();
        while let Some(parent) = next {
            if out.contains(&parent) || out.len() > 16 {
                break;
            }
            next = self.parents.get(&parent).cloned().flatten();
            out.push(parent);
        }
        out
    }
}

/// The nwidart module a path belongs to, and the path inside the module (or the app) with a
/// leading `app/` removed, lower-cased for matching.
pub fn split_module(rel: &str) -> (Option<String>, String) {
    let (module, inner) = match rel
        .strip_prefix("Modules/")
        .and_then(|rest| rest.split_once('/'))
    {
        Some((module, inner)) => (Some(module.to_owned()), inner),
        None => (None, rel),
    };
    let inner = inner.to_ascii_lowercase();
    let inner = inner
        .strip_prefix("app/")
        .map(str::to_owned)
        .unwrap_or(inner);
    (module, inner)
}

fn has_dir(path: &str, dir: &str) -> bool {
    path.split('/').rev().skip(1).any(|segment| segment == dir)
}

fn starts_dir(path: &str, prefix: &str) -> bool {
    path.starts_with(prefix)
}

pub struct Classified {
    pub layer: &'static str,
    pub module: Option<String>,
    pub class: Option<String>,
}

/// The primary class of a file: its first named class-like, or the anonymous class of a
/// migration file.
pub fn primary_class(facts: &FileFacts) -> Option<&ClassFacts> {
    facts
        .classes
        .iter()
        .find(|c| c.kind != ClassKind::Anonymous)
        .or_else(|| facts.classes.first())
}

pub fn classify(
    rel: &str,
    kind: FileKind,
    facts: Option<&FileFacts>,
    classes: &Classes,
) -> Classified {
    let (module, path) = split_module(rel);
    let primary = facts.and_then(primary_class);
    let class = primary
        .filter(|c| c.kind != ClassKind::Anonymous)
        .map(|c| c.fqn.clone());
    let layer = layer_for(&path, kind, facts, primary, classes);
    Classified {
        layer,
        module,
        class,
    }
}

fn layer_for(
    path: &str,
    kind: FileKind,
    facts: Option<&FileFacts>,
    primary: Option<&ClassFacts>,
    classes: &Classes,
) -> &'static str {
    if starts_dir(path, "tests/") || has_dir(path, "tests") {
        return "test";
    }
    if kind == FileKind::Blade {
        return if has_dir(path, "filament") || has_dir(path, "livewire") {
            "view_filament_livewire"
        } else {
            "view"
        };
    }
    if starts_dir(path, "database/migrations/") {
        return "migration";
    }
    if starts_dir(path, "database/factories/")
        || starts_dir(path, "database/seeders/")
        || starts_dir(path, "database/seeds/")
    {
        return "factory_seeder";
    }
    if starts_dir(path, "routes/") {
        return "route";
    }
    if starts_dir(path, "config/") {
        return "config";
    }
    if starts_dir(path, "lang/") || starts_dir(path, "resources/lang/") {
        return "lang";
    }
    if starts_dir(path, "resources/views/") {
        return "view";
    }

    if let Some(class) = primary
        && let Some(layer) = layer_from_class(class, facts, classes)
    {
        return layer;
    }

    if has_dir(path, "filament") {
        return if has_dir(path, "widgets") {
            "filament_widget"
        } else if has_dir(path, "pages") {
            "filament_page"
        } else if has_dir(path, "resources") {
            "filament_resource"
        } else {
            "filament_other"
        };
    }
    let dir_rules: &[(&str, &'static str)] = &[
        ("livewire", "livewire"),
        ("mcp", "mcp"),
        ("controllers", "controller"),
        ("middleware", "middleware"),
        ("requests", "form_request"),
        ("models", "model"),
        ("entities", "model"),
        ("jobs", "job"),
        ("events", "event_listener"),
        ("listeners", "event_listener"),
        ("console", "command"),
        ("providers", "provider"),
        ("policies", "policy"),
        ("notifications", "notification_mail"),
        ("mail", "notification_mail"),
        ("observers", "observer"),
        ("enums", "enum"),
    ];
    for (dir, layer) in dir_rules {
        if has_dir(path, dir) {
            return layer;
        }
    }
    if path.starts_with("http/resources/") {
        return "api_resource";
    }
    if primary.is_some() {
        "service"
    } else {
        "other"
    }
}

fn layer_from_class(
    class: &ClassFacts,
    facts: Option<&FileFacts>,
    classes: &Classes,
) -> Option<&'static str> {
    if class.kind == ClassKind::Enum {
        return Some("enum");
    }
    let ancestors = classes.ancestors(class);
    let any = |pred: &dyn Fn(&str) -> bool| ancestors.iter().any(|a| pred(a));
    if any(&|a| a.starts_with("Filament\\Resources\\Pages\\") || a.starts_with("Filament\\Pages\\"))
    {
        return Some("filament_page");
    }
    if any(&|a| {
        a == "Filament\\Resources\\Resource"
            || a.starts_with("Filament\\Resources\\RelationManagers\\")
    }) {
        return Some("filament_resource");
    }
    if any(&|a| a.starts_with("Filament\\Widgets\\")) {
        return Some("filament_widget");
    }
    if any(&|a| a.starts_with("Filament\\")) {
        return Some("filament_other");
    }
    if any(&|a| a.starts_with("Livewire\\")) {
        return Some("livewire");
    }
    let mcp_import =
        facts.is_some_and(|f| f.imports.iter().any(|i| i.starts_with("Laravel\\Mcp\\")));
    if mcp_import || any(&|a| a.starts_with("Laravel\\Mcp\\")) {
        return Some("mcp");
    }
    let rules: &[(&[&str], &'static str)] = &[
        (
            &[
                "Illuminate\\Database\\Eloquent\\Model",
                "Illuminate\\Foundation\\Auth\\User",
                "Illuminate\\Database\\Eloquent\\Relations\\Pivot",
                "Illuminate\\Database\\Eloquent\\Relations\\MorphPivot",
                "MongoDB\\Laravel\\Eloquent\\Model",
            ],
            "model",
        ),
        (
            &["Illuminate\\Foundation\\Http\\FormRequest"],
            "form_request",
        ),
        (
            &["Illuminate\\Database\\Migrations\\Migration"],
            "migration",
        ),
        (&["Illuminate\\Console\\Command"], "command"),
        (&["Illuminate\\Support\\ServiceProvider"], "provider"),
        (
            &[
                "Illuminate\\Notifications\\Notification",
                "Illuminate\\Mail\\Mailable",
            ],
            "notification_mail",
        ),
        (
            &[
                "Illuminate\\Http\\Resources\\Json\\JsonResource",
                "Illuminate\\Http\\Resources\\Json\\ResourceCollection",
            ],
            "api_resource",
        ),
        (
            &[
                "Illuminate\\Database\\Seeder",
                "Illuminate\\Database\\Eloquent\\Factories\\Factory",
            ],
            "factory_seeder",
        ),
        (&["Illuminate\\Routing\\Controller"], "controller"),
        (
            &[
                "Illuminate\\Foundation\\Http\\Kernel",
                "Illuminate\\Foundation\\Console\\Kernel",
                "Illuminate\\Foundation\\Exceptions\\Handler",
            ],
            "other",
        ),
    ];
    for (bases, layer) in rules {
        if any(&|a| bases.contains(&a)) {
            return Some(layer);
        }
    }
    if ancestors
        .iter()
        .any(|a| a.rsplit('\\').next() == Some("Controller"))
    {
        return Some("controller");
    }
    if class
        .implements
        .iter()
        .any(|i| i == "Illuminate\\Contracts\\Queue\\ShouldQueue")
        && !class.fqn.contains("\\Listeners\\")
    {
        return Some("job");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_modules() {
        assert_eq!(
            split_module("app/Models/User.php"),
            (None, "models/user.php".to_owned())
        );
        assert_eq!(
            split_module("Modules/Blog/app/Http/Controllers/A.php"),
            (Some("Blog".to_owned()), "http/controllers/a.php".to_owned())
        );
        assert_eq!(
            split_module("Modules/Blog/Database/Migrations/x.php"),
            (
                Some("Blog".to_owned()),
                "database/migrations/x.php".to_owned()
            )
        );
    }

    #[test]
    fn path_rules() {
        let classes = Classes::new(std::iter::empty());
        let layer = |rel: &str| classify(rel, FileKind::Php, None, &classes).layer;
        assert_eq!(layer("routes/web.php"), "route");
        assert_eq!(layer("config/app.php"), "config");
        assert_eq!(layer("Modules/Blog/routes/api.php"), "route");
        assert_eq!(layer("Modules/Blog/tests/Feature/A.php"), "test");
        assert_eq!(
            layer("app/Filament/Resources/PostResource/Pages/ListPosts.php"),
            "filament_page"
        );
        assert_eq!(
            layer("app/Http/Controllers/HomeController.php"),
            "controller"
        );
        assert_eq!(layer("lang/tr/messages.php"), "lang");
        assert_eq!(layer("bootstrap/app.php"), "other");
        assert_eq!(
            classify(
                "resources/views/livewire/x.blade.php",
                FileKind::Blade,
                None,
                &classes
            )
            .layer,
            "view_filament_livewire"
        );
    }
}
