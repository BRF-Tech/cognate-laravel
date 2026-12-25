//! Methods and properties PHP looks up by name on one of the app's objects and calls or reads when
//! they exist (`method_exists($policy, 'before')`, `$job->tries`, `$model->getPerPage()`).
//!
//! PHP finds them wherever the class takes them from: its own source, one of its traits, a trait of
//! a trait, the name a `use T { method as name; }` gives, or a parent. A reading of the class's own
//! source alone takes a hook that is there for one that isn't, and nothing in the generated app
//! says so. `find` walks all of them, and says when one of them isn't in the app's source.

use std::collections::BTreeSet;

use crate::facts::Facts;
use crate::php::{self, Expr};

/// What PHP looks for.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Member<'a> {
    Method(&'a str),
    Property(&'a str),
}

impl std::fmt::Display for Member<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Member::Method(name) => write!(f, "{name}()"),
            Member::Property(name) => write!(f, "${name}"),
        }
    }
}

/// One declaration of the member.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Place {
    /// The class or trait whose source has it.
    pub class: String,
    /// `file:line`.
    pub at: String,
    /// A method without a statement, or a property that starts as nothing: `null` or `[]`.
    pub inert: bool,
    /// The class gives a trait's method this name (`use T { method as name; }`).
    pub alias: bool,
}

/// Where PHP finds the member.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Found {
    /// Nowhere: every class it could come from was read.
    Absent,
    /// The class's own source declares it.
    Own(Place),
    /// A trait or a parent does. More than one place where two traits of a class declare it.
    Elsewhere(Vec<Place>),
    /// This parent or trait isn't in the app's source and may declare it.
    Unknown(String),
}

impl Found {
    /// What there is to say of a member that may come from outside of the class's own source.
    pub(crate) fn elsewhere(&self, member: Member<'_>) -> Option<String> {
        match self {
            Found::Absent | Found::Own(_) => None,
            Found::Elsewhere(places) => places
                .first()
                .map(|p| format!("`{member}` comes from `{}` ({})", p.class, p.at)),
            Found::Unknown(class) => Some(format!(
                "`{class}` isn't in the app's source and may have `{member}`"
            )),
        }
    }

    /// The declarations: none for a member that is absent or unknown.
    pub(crate) fn places(&self) -> &[Place] {
        match self {
            Found::Own(p) => std::slice::from_ref(p),
            Found::Elsewhere(p) => p,
            Found::Absent | Found::Unknown(_) => &[],
        }
    }
}

/// Classes outside of the app known not to declare the member.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Without {
    /// Whole names, or a namespace where the name ends in `\`.
    pub none: &'static [&'static str],
    /// Those of them that do declare it, in the same form.
    pub but: &'static [&'static str],
    /// The classes and traits of packages a model may be built from (`models::known_class`) too.
    pub models: bool,
}

/// Laravel's own classes, where none an app's class extends or uses declares the member.
pub(crate) const LARAVEL: Without = Without {
    none: &["Illuminate\\"],
    but: &[],
    models: false,
};

/// Laravel's own classes and the packages' a model may be built from.
pub(crate) const MODEL: Without = Without {
    models: true,
    ..LARAVEL
};

/// A job's options and hooks. Laravel's traits for jobs (`Queueable`, `Dispatchable`,
/// `InteractsWithQueue`, `SerializesModels`, `Batchable`) declare none of them but the empty
/// properties of `Bus\Queueable`; these classes of its own do (Laravel 12.77 and 13.49).
pub(crate) const JOB: Without = Without {
    but: &[
        "Illuminate\\Broadcasting\\BroadcastEvent",
        "Illuminate\\Events\\CallQueuedListener",
        "Illuminate\\Foundation\\Console\\QueuedCommand",
        "Illuminate\\Mail\\SendQueuedMailable",
        "Illuminate\\Notifications\\SendQueuedNotifications",
        "Illuminate\\Queue\\CallQueuedClosure",
        "Illuminate\\Queue\\Jobs\\",
        "Illuminate\\Queue\\Middleware\\",
    ],
    ..LARAVEL
};

/// A middleware's `terminate()`: Laravel's kernels and one of its middleware have it (Laravel
/// 12.77 and 13.49), none of `Stancl\Tenancy`'s classes (3.10).
pub(crate) const TERMINATE: Without = Without {
    none: &["Illuminate\\", "Stancl\\Tenancy\\"],
    but: &[
        "Illuminate\\Foundation\\Application",
        "Illuminate\\Foundation\\Console\\Kernel",
        "Illuminate\\Foundation\\Http\\Kernel",
        "Illuminate\\Foundation\\Http\\Middleware\\InvokeDeferredCallbacks",
    ],
    models: false,
};

impl Without {
    pub(crate) fn has(self, class: &str) -> bool {
        let listed = |list: &[&str]| {
            list.iter()
                .any(|w| class == *w || (w.ends_with('\\') && class.starts_with(w)))
        };
        (listed(self.none) || (self.models && crate::models::known_class(class)))
            && !listed(self.but)
    }
}

/// Where PHP finds `member` of an object of `class`: the nearest class that has it, a class's own
/// declaration before its traits', and those before its parent's.
pub(crate) fn find(facts: &Facts, class: &str, member: Member<'_>, list: Without) -> Found {
    let class = class.trim_start_matches('\\');
    for owner in std::iter::once(class.to_owned()).chain(facts.ancestors(class)) {
        let (mut places, unknown) = level(facts, vec![owner.clone()], member, list);
        if places.len() == 1 && places[0].class == class && !places[0].alias {
            return Found::Own(places.remove(0));
        }
        // Where two traits have it, a `use` picks one: the one that wasn't read may be it.
        if places.iter().any(|p| !p.inert) || (unknown.is_none() && !places.is_empty()) {
            return Found::Elsewhere(places);
        }
        if let Some(name) = unknown {
            return Found::Unknown(name);
        }
    }
    Found::Absent
}

/// Whether a trait of the class, or of one of its traits, may declare the method: PHP takes that
/// one before the parent's.
pub(crate) fn in_traits(facts: &Facts, class: &php::Class, method: &str, list: Without) -> bool {
    if class
        .trait_aliases
        .iter()
        .any(|a| a.eq_ignore_ascii_case(method))
    {
        return true;
    }
    let traits = traits_of(class).collect();
    let (places, unknown) = level(facts, traits, Member::Method(method), list);
    !places.is_empty() || unknown.is_some()
}

/// The method a place declares.
pub(crate) fn method_at(facts: &Facts, place: &Place, method: &str) -> Option<php::FunctionLike> {
    let (_, parsed) = facts.class(&place.class)?;
    parsed.class(&place.class)?.method(method).cloned()
}

/// The class, its parents and all of their traits, by name: those that weren't read too.
pub(crate) fn lineage(facts: &Facts, class: &str) -> BTreeSet<String> {
    let class = class.trim_start_matches('\\');
    let mut names = facts.ancestors(class);
    names.push(class.to_owned());
    let mut out = BTreeSet::new();
    while let Some(name) = names.pop() {
        if !out.insert(name.clone()) {
            continue;
        }
        if let Some(c) = facts
            .class(&name)
            .as_ref()
            .and_then(|(_, p)| p.class(&name))
        {
            names.extend(traits_of(c));
        }
    }
    out
}

fn traits_of(class: &php::Class) -> impl Iterator<Item = String> + '_ {
    class
        .traits
        .iter()
        .map(|t| t.trim_start_matches('\\').to_owned())
}

/// The declarations of `member` in the classes `names` and, where one hasn't its own, in its
/// traits; and the first of them that wasn't read.
fn level(
    facts: &Facts,
    mut names: Vec<String>,
    member: Member<'_>,
    list: Without,
) -> (Vec<Place>, Option<String>) {
    let mut places = Vec::new();
    let mut unknown = None;
    let mut seen = BTreeSet::new();
    while let Some(name) = names.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let read = facts.class(&name);
        let Some((file, c)) = read
            .as_ref()
            .and_then(|(file, parsed)| Some((file, parsed.class(&name)?)))
        else {
            if !list.has(&name) {
                unknown.get_or_insert(name);
            }
            continue;
        };
        match declared(c, member) {
            Some((line, inert, alias)) => places.push(Place {
                at: format!("{file}:{line}"),
                class: name,
                inert,
                alias,
            }),
            None => names.extend(traits_of(c)),
        }
    }
    (places, unknown)
}

/// The line `c` itself declares the member on, whether it is inert, and whether it is a trait's
/// method under another name.
fn declared(c: &php::Class, member: Member<'_>) -> Option<(u32, bool, bool)> {
    match member {
        Member::Method(name) => c
            .method(name)
            .filter(|m| !m.is_abstract)
            .map(|m| (m.line, m.body.is_empty(), false))
            .or_else(|| {
                c.trait_aliases
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(name))
                    .then_some((c.line, false, true))
            }),
        Member::Property(name) => c
            .property(name)
            .filter(|p| !p.is_static)
            .map(|p| {
                let inert = match &p.default {
                    None | Some(Expr::Null) => true,
                    Some(Expr::Array(items)) => items.is_empty(),
                    Some(_) => false,
                };
                (p.line, inert, false)
            })
            .or_else(|| {
                c.hooked
                    .iter()
                    .any(|p| p == name)
                    .then_some((c.line, false, false))
            })
            .or_else(|| {
                let ctor = c.method("__construct")?;
                ctor.params
                    .iter()
                    .any(|p| p.promoted.is_some() && p.name == name)
                    .then_some((ctor.line, false, false))
            }),
    }
}

/// The first of `properties` that code run on every new object sets (`$this->tries = 5` in a
/// constructor or a model trait's `initialize..()`), and where.
pub(crate) fn set_when_built(
    facts: &Facts,
    class: &str,
    properties: &[&str],
) -> Option<(String, String)> {
    let class = class.trim_start_matches('\\');
    let mut names = facts.ancestors(class);
    names.push(class.to_owned());
    let mut seen = BTreeSet::new();
    while let Some(name) = names.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some((file, parsed)) = facts.class(&name) else {
            continue;
        };
        let Some(c) = parsed.class(&name) else {
            continue;
        };
        names.extend(traits_of(c));
        for m in &c.methods {
            let name = m.name.to_ascii_lowercase();
            if name != "__construct" && !name.starts_with("initialize") {
                continue;
            }
            let mut set = None;
            for s in &m.body {
                php::visit_stmt(s, &mut |e| {
                    if let Expr::Assign { target, .. } = e
                        && let Expr::Prop { object, name, .. } = &**target
                        && php::is_this(object)
                        && properties.contains(&name.as_str())
                    {
                        set.get_or_insert_with(|| name.clone());
                    }
                });
            }
            if let Some(property) = set {
                return Some((property, format!("{file}:{}", m.line)));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(files: &[(&str, &str)]) -> (tempfile::TempDir, Facts) {
        let dir = tempfile::tempdir().unwrap();
        for (name, body) in files {
            let path = dir.path().join(format!("app/{name}.php"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!("<?php\nnamespace App;\n{body}\n")).unwrap();
        }
        std::fs::write(
            dir.path().join("composer.json"),
            r#"{"autoload": {"psr-4": {"App\\": "app/"}}}"#,
        )
        .unwrap();
        let json = dir.path().join("php-facts.json");
        std::fs::write(
            &json,
            r#"{"schema": "cognate.php-facts/1", "laravel": {"routes": [], "models": []}}"#,
        )
        .unwrap();
        let facts = Facts::load(dir.path(), &json, None).unwrap();
        (dir, facts)
    }

    #[test]
    fn a_member_is_found_where_php_finds_it() {
        let (_dir, facts) = app(&[
            (
                "Has",
                "trait Has { public $size = 5; public $none; public function hook() { return 1; } }",
            ),
            ("Nested", "trait Nested { use Has; }"),
            ("Asks", "trait Asks { abstract function hook(); }"),
            (
                "Other",
                "trait Other { public function work() { return 1; } }",
            ),
            ("Own", "class Own { use Has; public function hook() {} }"),
            ("Direct", "class Direct { use Has; }"),
            ("Deep", "class Deep { use Nested; }"),
            ("Named", "class Named { use Other { work as HOOK; } }"),
            ("Child", "class Child extends Deep {}"),
            ("Asked", "class Asked { use Asks; }"),
            (
                "Bare",
                "class Bare extends \\Vendor\\Safe\\Base { use \\Vendor\\Known; }",
            ),
            ("Listed", "class Listed extends \\Vendor\\Safe\\Hooked {}"),
            ("Packed", "class Packed { use \\Vendor\\Tools; }"),
            ("Under", "class Under extends \\Vendor\\Base {}"),
            ("Both", "class Both extends Direct { use \\Vendor\\Tools; }"),
            (
                "Promoted",
                "class Promoted { public function __construct(public int $size = 3) {} }",
            ),
            (
                "Set",
                "class Set extends Promoted { public function __construct() { if (true) { $this->size = 3; } } }",
            ),
        ]);
        let list = Without {
            none: &["Vendor\\Known", "Vendor\\Safe\\"],
            but: &["Vendor\\Safe\\Hooked"],
            models: false,
        };
        let hook = |class: &str| {
            find(
                &facts,
                &format!("App\\{class}"),
                Member::Method("hook"),
                list,
            )
        };
        assert!(matches!(hook("Own"), Found::Own(p) if p.inert && p.at == "app/Own.php:3"));
        for class in ["Direct", "Deep", "Child"] {
            assert!(
                matches!(&hook(class), Found::Elsewhere(p) if p[0].class == "App\\Has" && !p[0].inert),
                "{class}: {:?}",
                hook(class)
            );
        }
        assert!(matches!(&hook("Named"), Found::Elsewhere(p) if p[0].alias));
        assert!(matches!(&hook("Listed"), Found::Unknown(_)));
        assert_eq!(hook("Asked"), Found::Absent);
        assert_eq!(hook("Bare"), Found::Absent);
        assert_eq!(hook("Packed"), Found::Unknown("Vendor\\Tools".to_owned()));
        assert_eq!(hook("Under"), Found::Unknown("Vendor\\Base".to_owned()));
        // A trait that wasn't read comes before the parent's method.
        assert_eq!(hook("Both"), Found::Unknown("Vendor\\Tools".to_owned()));
        let property = |class: &str, name: &str| {
            find(
                &facts,
                &format!("App\\{class}"),
                Member::Property(name),
                list,
            )
        };
        assert!(matches!(&property("Child", "size"), Found::Elsewhere(p) if !p[0].inert));
        assert!(matches!(&property("Child", "none"), Found::Elsewhere(p) if p[0].inert));
        assert!(matches!(property("Promoted", "size"), Found::Own(p) if !p.inert));
        assert_eq!(property("Own", "missing"), Found::Absent);
        assert_eq!(
            set_when_built(&facts, "App\\Set", &["size"]),
            Some(("size".to_owned(), "app/Set.php:3".to_owned()))
        );
        assert_eq!(set_when_built(&facts, "App\\Promoted", &["size"]), None);
    }
}
