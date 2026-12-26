//! What Eloquent does on a model's write beyond the values the code gives: the timestamps it
//! stamps (`HasTimestamps`), the parents it touches (`$touches`) and the keys mass assignment
//! keeps (`GuardsAttributes`). Each is read from the classes the model is built from, in PHP's
//! order (the class, its traits, its parent), and is known exactly or not at all: what isn't
//! proven answers 501 on the write that depends on it.

use std::collections::BTreeMap;

use crate::facts::{Facts, PhpModel};
use crate::models::{self, declared};
use crate::php::{self, Expr};

/// The write rules of a model (`ir::Model::writes`).
#[derive(Debug, Clone)]
pub struct Writes {
    created: Stamp,
    updated: Stamp,
    /// Why a write that fires the model's events isn't translated: PHP touches its parents then
    /// (`Model::finishSave()`), or whether it does isn't known.
    touches: Option<String>,
    fills: Fills,
    text_key: Option<bool>,
}

/// What PHP does with one of a model's two timestamps on a write.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stamp {
    /// Stamps the column of that name.
    On,
    /// `$timestamps = false`, or the constant that names the column is null.
    Off,
    /// Not known, or another column; why.
    Unknown(String),
}

/// What mass assignment does with a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fill {
    Kept,
    /// Left out without a word: PHP's `fill()` goes on.
    Dropped,
    /// PHP throws, or what it does isn't known; why.
    Unknown(String),
}

/// What decides whether a key is filled (`GuardsAttributes::isFillable()`).
#[derive(Debug, Clone)]
struct Fills {
    /// `$fillable` and `$guarded` with the class's attributes merged; `Err`: why they aren't known.
    lists: Result<(Vec<String>, Vec<String>), String>,
    /// The table's columns: with `$guarded`, a key that isn't one is guarded too.
    columns: Vec<String>,
    /// `isFillable()` of each column in the booted app, as model:show printed it.
    shown: BTreeMap<String, bool>,
    /// `Model::unguard()` holds for every request.
    unguarded: bool,
    /// `Err`: why PHP may throw on a key that isn't fillable, or fill it, instead of dropping it.
    drops: Result<(), String>,
}

impl Writes {
    /// Whether PHP stamps the column `created_at` or `updated_at`, when it is known.
    pub fn stamps(&self, column: &str) -> bool {
        match column {
            "created_at" => self.created == Stamp::On,
            "updated_at" => self.updated == Stamp::On,
            _ => false,
        }
    }

    /// Why what a write stamps isn't known (`insert`: the write may insert a row).
    pub fn stamps_unknown(&self, insert: bool) -> Option<&str> {
        [insert.then_some(&self.created), Some(&self.updated)]
            .into_iter()
            .flatten()
            .find_map(|s| match s {
                Stamp::Unknown(why) => Some(why.as_str()),
                _ => None,
            })
    }

    /// Why a write that fires the model's events isn't translated for the parents it touches.
    pub fn touches(&self) -> Option<&str> {
        self.touches.as_deref()
    }

    /// Whether the model's `getKeyType()` is `string`: `find()` and `whereKey()` then compare the
    /// key with the text of their value (`Builder::whereKey()`), not with the value. `None`: not
    /// known.
    pub fn text_key(&self) -> Option<bool> {
        self.text_key
    }

    /// What `fill()` does with `key` (`GuardsAttributes`; the same on Laravel 12 and 13).
    pub fn fill(&self, key: &str) -> Fill {
        self.fills.of(key)
    }
}

impl Fills {
    fn of(&self, key: &str) -> Fill {
        let kept = match (&self.lists, self.unguarded) {
            (_, true) => Ok(true),
            (Ok((fillable, guarded)), _) => self.is_fillable(key, fillable, guarded),
            (Err(why), _) => Err(why.clone()),
        };
        match (kept, self.shown.get(key)) {
            (Err(why), _) => Fill::Unknown(why),
            (Ok(kept), Some(shown)) if *shown != kept => Fill::Unknown(format!(
                "the model's source says `{key}` {} fillable, model:show says the opposite",
                if kept { "is" } else { "isn't" }
            )),
            (Ok(true), _) => Fill::Kept,
            (Ok(false), _) => match &self.drops {
                Ok(()) => Fill::Dropped,
                Err(why) => Fill::Unknown(why.clone()),
            },
        }
    }

    /// `isFillable()`; `Err`: PHP throws instead of dropping the key, or the answer isn't known.
    fn is_fillable(
        &self,
        key: &str,
        fillable: &[String],
        guarded: &[String],
    ) -> Result<bool, String> {
        if !fillable.is_empty() {
            return Ok(fillable.iter().any(|f| f == key));
        }
        if guarded == ["*"] {
            return Err(
                "the model guards every key, so PHP throws a MassAssignmentException".to_owned(),
            );
        }
        if !guarded.is_empty() {
            let studly = studly(key);
            if guarded
                .iter()
                .any(|g| same_text(g, key) || same_text(&self::studly(g), &studly))
            {
                return Ok(false);
            }
            // `isGuardableColumn()`: a key the table hasn't got is guarded, unless a mutator or a
            // cast class takes it.
            if !self.columns.iter().any(|c| c == key) {
                return Err(format!("`{key}` isn't a column of its table"));
            }
        }
        Ok(!key.contains('.') && !key.starts_with('_'))
    }
}

/// PHP's `/^..$/i` on the two names.
fn same_text(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Laravel's `Str::studly()` up to the case of its letters, which `isGuarded()` ignores.
fn studly(name: &str) -> String {
    name.split(['-', '_', ' ']).collect()
}

/// Methods whose override decides what `HasTimestamps` stamps.
const STAMP_METHODS: &[&str] = &[
    "usesTimestamps",
    "getCreatedAtColumn",
    "getUpdatedAtColumn",
    "updateTimestamps",
    "setCreatedAt",
    "setUpdatedAt",
    "freshTimestamp",
    "freshTimestampString",
    "isIgnoringTimestamps",
    "initializeHasTimestamps",
];

/// Methods whose override decides which parents a write touches.
const TOUCH_METHODS: &[&str] = &[
    "getTouchedRelations",
    "setTouchedRelations",
    "touches",
    "touchOwners",
    "finishSave",
    "initializeHasRelationships",
];

/// Methods whose override decides which keys `fill()` keeps.
const FILL_METHODS: &[&str] = &[
    "fill",
    "getFillable",
    "getGuarded",
    "fillable",
    "guard",
    "mergeFillable",
    "mergeGuarded",
    "isFillable",
    "isGuarded",
    "isGuardableColumn",
    "totallyGuarded",
    "fillableFromArray",
    "newInstance",
    "initializeGuardsAttributes",
];

/// Calls on `$this` that change what `fill()` keeps.
const FILL_CALLS: &[&str] = &["fillable", "guard", "mergeFillable", "mergeGuarded"];

/// What the app does to every model's mass assignment, from its source and the booted app.
pub(crate) struct AppWide {
    unguarded: bool,
    drops: Result<(), String>,
}

/// Reads [`AppWide`]: php-facts' `mass_assignment` says what holds once the app has booted, and
/// the app's own calls say whether a request can change it.
pub(crate) fn app_wide(facts: &Facts) -> AppWide {
    // The calls that turn the guards off or on, and those that make `fill()` throw.
    let mut turns: Vec<(String, String)> = Vec::new();
    let mut strict: Option<String> = None;
    for rel in facts.app_php_files() {
        // Seeders, factories and tests run in processes of their own.
        if rel
            .split('/')
            .any(|d| d.eq_ignore_ascii_case("database") || d.eq_ignore_ascii_case("tests"))
        {
            continue;
        }
        let Some(file) = facts.parse(&rel) else {
            continue;
        };
        let mut look = |e: &Expr| {
            let (method, bare) = match e {
                Expr::StaticCall { method, args, .. }
                | Expr::VarStaticCall { method, args, .. }
                | Expr::MethodCall { method, args, .. } => {
                    (method.to_ascii_lowercase(), args.is_empty())
                }
                _ => return,
            };
            match method.as_str() {
                // `unguard(false)` turns them on again.
                "unguard" if !bare => turns.push(("reguard".to_owned(), rel.clone())),
                "unguard" | "reguard" | "unguarded" => turns.push((method, rel.clone())),
                "shouldbestrict"
                | "preventsilentlydiscardingattributes"
                | "handlediscardedattributeviolationusing" => {
                    strict.get_or_insert_with(|| {
                        format!(
                            "the app calls `{method}()` in {rel}: PHP may throw on a key that isn't fillable"
                        )
                    });
                }
                _ => {}
            }
        };
        let mut bodies: Vec<&[php::Stmt]> = vec![file.statements.as_slice()];
        bodies.extend(file.functions.iter().map(|f| f.body.as_slice()));
        for c in &file.classes {
            bodies.extend(c.methods.iter().map(|m| m.body.as_slice()));
        }
        for s in bodies.into_iter().flatten() {
            php::visit_stmt(s, &mut look);
        }
    }
    let Some(booted) = &facts.mass_assignment else {
        return AppWide {
            unguarded: false,
            drops: Err(
                "php-facts doesn't say whether the app turns mass assignment's guards off or makes a dropped key throw (`laravel.mass_assignment`)"
                    .to_owned(),
            ),
        };
    };
    // Booted unguarded, and nothing guards again (`unguarded()` does when its callback ends only
    // if the guards were on).
    let unguarded = booted.unguarded && !turns.iter().any(|(m, _)| m == "reguard");
    let drops = if booted.prevents_silent_discards {
        Err("the app makes PHP throw on a key that isn't fillable (`preventSilentlyDiscardingAttributes()`)".to_owned())
    } else if let Some(why) = strict {
        Err(why)
    } else if booted.unguarded {
        Err(
            "the booted app has mass assignment's guards off (`Model::unguard()`), and its code turns them on again"
                .to_owned(),
        )
    } else if let Some((method, rel)) = turns.first() {
        Err(format!(
            "the app calls `{method}()` in {rel}, which turns mass assignment's guards off or on while it runs"
        ))
    } else {
        Ok(())
    };
    AppWide { unguarded, drops }
}

/// The write rules of model `m`, whose table has `columns`.
pub(crate) fn of(facts: &Facts, m: &PhpModel, columns: Vec<String>, app: &AppWide) -> Writes {
    let shown = m
        .attributes
        .iter()
        .filter(|a| a.column)
        .map(|a| (a.name.clone(), a.fillable))
        .collect();
    let fills = |lists| Fills {
        lists,
        columns,
        shown,
        unguarded: app.unguarded,
        drops: app.drops.clone(),
    };
    let text_key = text_key(facts, &m.class);
    let chain = match chain(facts, &m.class) {
        Ok(chain) => chain,
        Err(why) => {
            return Writes {
                created: Stamp::Unknown(why.clone()),
                updated: Stamp::Unknown(why.clone()),
                touches: Some(why.clone()),
                fills: fills(Err(why)),
                text_key,
            };
        }
    };
    let (created, updated) = if models::tenant_model(facts, &m.class) {
        let why = "stancl/virtualcolumn writes the attributes into the `data` column".to_owned();
        (Stamp::Unknown(why.clone()), Stamp::Unknown(why))
    } else {
        stamps(&chain)
    };
    Writes {
        created,
        updated,
        touches: touches(&chain),
        fills: fills(lists(facts, &chain)),
        text_key,
    }
}

/// `getKeyType()` of `class` ([`Writes::text_key`]): `$keyType`, `string` where a framework trait
/// gives the key, and `string` for stancl/tenancy's tenant when the app has an `id_generator`
/// (`GeneratesIds`).
fn text_key(facts: &Facts, class: &str) -> Option<bool> {
    const TENANT: &str = "Stancl\\Tenancy\\Database\\Models\\Tenant";
    const GENERATES: &str = "Stancl\\Tenancy\\Database\\Concerns\\GeneratesIds";
    let mut classes = Vec::new();
    let mut current = class.trim_start_matches('\\').to_owned();
    let base = loop {
        if classes.len() > 32 {
            return None;
        }
        let c = source(facts, &current)?;
        let (parent, traits) = (c.extends.clone(), c.traits.clone());
        classes.push(c);
        for t in &traits {
            add_trait(facts, t.trim_start_matches('\\'), &mut classes).ok()?;
        }
        let parent = parent?.trim_start_matches('\\').to_owned();
        if parent == TENANT || models::cast_base(&parent) {
            break parent;
        }
        current = parent;
    };
    let chain = Chain {
        classes,
        pivot: base == models::PIVOT,
    };
    let methods = [
        "getKeyType",
        "setKeyType",
        "getKeyName",
        "setKeyName",
        "uniqueIds",
        "usesUniqueIds",
        "getIncrementing",
        "shouldGenerateId",
    ];
    let props = ["keyType", "usesUniqueIds"];
    if chain
        .decided(&methods, &props, &["setKeyType", "setKeyName"])
        .is_some()
        || chain.classes.iter().any(|c| {
            c.attributes
                .iter()
                .any(|a| a.name.strip_prefix(models::ELOQUENT_ATTRIBUTES) == Some("Table"))
        })
    {
        return None;
    }
    let uses = |name: &str| {
        chain
            .classes
            .iter()
            .flat_map(|c| &c.traits)
            .any(|t| t.trim_start_matches('\\') == name)
    };
    if [
        "HasUuids",
        "HasUlids",
        "HasVersion4Uuids",
        "HasVersion7Uuids",
    ]
    .iter()
    .any(|t| uses(&format!("Illuminate\\Database\\Eloquent\\Concerns\\{t}")))
    {
        return Some(true);
    }
    if base == TENANT || uses(GENERATES) {
        match id_generator(facts)? {
            Expr::ClassName(_) => return Some(true),
            Expr::Null => {}
            _ => return None,
        }
    }
    match chain.declared("keyType") {
        None => Some(false),
        Some(Expr::Str(s)) => Some(s == "string"),
        Some(_) => None,
    }
}

/// `id_generator` as `config/tenancy.php` writes it.
fn id_generator(facts: &Facts) -> Option<Expr> {
    let parsed = facts.parse("config/tenancy.php")?;
    parsed.statements.iter().find_map(|s| match s {
        php::Stmt::Return(_, Some(Expr::Array(items))) => items
            .iter()
            .find(|i| matches!(&i.key, Some(Expr::Str(k)) if k == "id_generator"))
            .map(|i| i.value.clone()),
        _ => None,
    })
}

/// The classes a model is built from, in the order PHP looks a property or a constant up.
struct Chain {
    classes: Vec<php::Class>,
    /// The parent the app's classes end at extends Eloquent's `Pivot`.
    pivot: bool,
}

/// `class`, its traits, its parent and so on up to a class of the framework's a model may extend,
/// whose own rules are Eloquent's defaults. `Err`: the class on the way whose rules aren't known
/// (a package's).
fn chain(facts: &Facts, class: &str) -> Result<Chain, String> {
    let mut classes = Vec::new();
    let mut current = class.trim_start_matches('\\').to_owned();
    for _ in 0..16 {
        let Some(c) = source(facts, &current) else {
            return Err(if current == class.trim_start_matches('\\') {
                "no source for the model".to_owned()
            } else {
                format!("its parent `{current}` isn't the app's")
            });
        };
        let (parent, traits) = (c.extends.clone(), c.traits.clone());
        classes.push(c);
        for t in &traits {
            add_trait(facts, t.trim_start_matches('\\'), &mut classes)?;
        }
        match parent.as_deref().map(|p| p.trim_start_matches('\\')) {
            Some(p) if models::cast_base(p) => {
                return Ok(Chain {
                    classes,
                    pivot: p == models::PIVOT,
                });
            }
            Some(p) => current = p.to_owned(),
            None => return Err("it extends no class".to_owned()),
        }
    }
    Err("its parents go on too long".to_owned())
}

fn source(facts: &Facts, class: &str) -> Option<php::Class> {
    facts
        .class(class)
        .and_then(|(_, file)| file.class(class).cloned())
}

/// A trait and the traits it uses. The framework's and the checked packages' (`MODEL_CLASSES`)
/// declare none of the properties, constants and methods read here.
fn add_trait(facts: &Facts, name: &str, classes: &mut Vec<php::Class>) -> Result<(), String> {
    if name.starts_with("Illuminate\\") || models::known_trait(name) {
        return Ok(());
    }
    if classes.iter().any(|c| c.fqn == name) {
        return Ok(());
    }
    let Some(c) = source(facts, name) else {
        return Err(format!("its trait `{name}` isn't the app's"));
    };
    let inner = c.traits.clone();
    classes.push(c);
    for t in &inner {
        add_trait(facts, t.trim_start_matches('\\'), classes)?;
    }
    Ok(())
}

impl Chain {
    /// The first declaration of `$name`, or of the constant `name`.
    fn declared(&self, name: &str) -> Option<Expr> {
        self.classes
            .iter()
            .find_map(|c| declared(c, name))
            .map(|(_, e)| e)
    }

    /// Why the app's code decides on it at run time: a class overrides one of `methods`, writes
    /// the property `props` names or calls one of `calls` on itself, or hooks the property.
    fn decided(&self, methods: &[&str], props: &[&str], calls: &[&str]) -> Option<String> {
        for c in &self.classes {
            if let Some(m) = c
                .methods
                .iter()
                .find(|m| methods.iter().any(|n| n.eq_ignore_ascii_case(&m.name)))
            {
                return Some(format!("`{}::{}()` overrides Eloquent's", c.fqn, m.name));
            }
            if let Some(p) = c.hooked.iter().find(|p| props.contains(&p.as_str())) {
                return Some(format!("`{}` hooks its property `${p}`", c.fqn));
            }
            for m in &c.methods {
                let mut found = None;
                for s in &m.body {
                    php::visit_stmt(s, &mut |e| match e {
                        Expr::Assign { target, .. } => {
                            if let Some(p) = props.iter().find(|p| writes(target, p)) {
                                found.get_or_insert_with(|| format!("writes `${p}`"));
                            }
                        }
                        Expr::MethodCall { object, method, .. }
                            if php::is_this(object)
                                && calls.iter().any(|n| n.eq_ignore_ascii_case(method)) =>
                        {
                            found.get_or_insert_with(|| format!("calls `{method}()`"));
                        }
                        _ => {}
                    });
                }
                if let Some(what) = found {
                    return Some(format!("`{}::{}()` {what}", c.fqn, m.name));
                }
            }
        }
        None
    }
}

/// Whether an assignment to `e` writes the property `prop`, or an item of it, of some object.
fn writes(e: &Expr, prop: &str) -> bool {
    match e {
        Expr::Prop { name, .. } => name == prop,
        Expr::Index(inner, _) => writes(inner, prop),
        _ => false,
    }
}

fn stamps(chain: &Chain) -> (Stamp, Stamp) {
    let why = chain
        .decided(STAMP_METHODS, &["timestamps"], &[])
        .or_else(|| match chain.declared("timestamps") {
            None | Some(Expr::Bool(_)) => None,
            Some(_) => Some("`$timestamps` isn't a literal".to_owned()),
        });
    if let Some(why) = why {
        return (Stamp::Unknown(why.clone()), Stamp::Unknown(why));
    }
    if chain.declared("timestamps") == Some(Expr::Bool(false)) {
        return (Stamp::Off, Stamp::Off);
    }
    let one = |constant: &str, column: &str| match chain.declared(constant) {
        None => Stamp::On,
        Some(Expr::Null) => Stamp::Off,
        Some(Expr::Str(s)) if s == column => Stamp::On,
        Some(Expr::Str(s)) => Stamp::Unknown(format!("`{constant}` names the column `{s}`")),
        Some(_) => Stamp::Unknown(format!("`{constant}` isn't a literal")),
    };
    (
        one("CREATED_AT", "created_at"),
        one("UPDATED_AT", "updated_at"),
    )
}

fn touches(chain: &Chain) -> Option<String> {
    if let Some(why) = chain.decided(TOUCH_METHODS, &["touches"], &["setTouchedRelations"]) {
        return Some(why);
    }
    match chain.declared("touches").as_ref().map(names) {
        None => None,
        Some(Some(relations)) if relations.is_empty() => None,
        Some(Some(relations)) => Some(format!(
            "`$touches` names {}, whose `updated_at` PHP writes after the save",
            relations
                .iter()
                .map(|r| format!("`{r}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
        Some(None) => Some("`$touches` isn't a literal array of names".to_owned()),
    }
}

/// `$fillable` and `$guarded` as a new model holds them: the properties, and from Laravel 13 the
/// class's attributes (`initializeGuardsAttributes()`; Laravel 12 reads none).
fn lists(facts: &Facts, chain: &Chain) -> Result<(Vec<String>, Vec<String>), String> {
    if let Some(why) = chain.decided(FILL_METHODS, &["fillable", "guarded"], FILL_CALLS) {
        return Err(why);
    }
    let default: Vec<String> = if chain.pivot {
        Vec::new()
    } else {
        vec!["*".to_owned()]
    };
    let list = |name: &str, default: Vec<String>| match chain.declared(name) {
        None => Ok(default),
        Some(e) => names(&e).ok_or_else(|| format!("`${name}` isn't a literal array of names")),
    };
    let mut fillable = list("fillable", Vec::new())?;
    let mut guarded = list("guarded", default.clone())?;
    let mut attributes: BTreeMap<&str, &php::Attr> = BTreeMap::new();
    for (i, c) in chain.classes.iter().enumerate() {
        for a in &c.attributes {
            let Some(n) = a.name.strip_prefix(models::ELOQUENT_ATTRIBUTES) else {
                continue;
            };
            if !matches!(n, "Fillable" | "Guarded" | "Unguarded") {
                continue;
            }
            if i > 0 {
                return Err(format!("`{}` carries `#[{n}]`", c.fqn));
            }
            attributes.entry(n).or_insert(a);
        }
    }
    if attributes.is_empty() {
        return Ok((fillable, guarded));
    }
    match major(facts) {
        Some(12) => return Ok((fillable, guarded)),
        Some(13) => {}
        _ => {
            return Err(
                "php-facts doesn't say whether the app's Laravel reads the class's mass assignment attributes"
                    .to_owned(),
            );
        }
    }
    let named = |a: &php::Attr| {
        models::attribute_names(&a.args)
            .ok_or_else(|| "a mass assignment attribute's columns aren't literal names".to_owned())
    };
    if let Some(a) = attributes.get("Fillable") {
        fillable.extend(named(a)?);
    }
    if guarded == default {
        if attributes.contains_key("Unguarded") {
            guarded = Vec::new();
        } else if let Some(a) = attributes.get("Guarded") {
            guarded = named(a)?;
        }
    }
    Ok((fillable, guarded))
}

/// The major version of the app's Laravel.
fn major(facts: &Facts) -> Option<u32> {
    facts
        .laravel_version
        .as_deref()?
        .trim_start_matches('v')
        .split('.')
        .next()?
        .parse()
        .ok()
}

/// A literal list of names.
fn names(e: &Expr) -> Option<Vec<String>> {
    let Expr::Array(items) = e else {
        return None;
    };
    items
        .iter()
        .map(|i| match (i.spread, &i.key, &i.value) {
            (false, None, Expr::Str(v)) => Some(v.clone()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `isFillable()` of the models and keys tests/fixtures/writes-app/record.php asks PHP about,
    /// on both Laravel versions: a key is kept or dropped as PHP does, or its answer isn't known.
    #[test]
    fn a_key_is_filled_as_php_fills_it() {
        let read = |major: u32| -> serde_json::Value {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
                "tests/fixtures/writes-app/answers-laravel-{major}.json"
            ));
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
        };
        let list = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let star = || list(&["*"]);
        let own = || list(&["label", "note"]);
        // (model, `$fillable`, `$guarded`) as each version holds them.
        let models = |major: u32| {
            let read = major == 13;
            vec![
                ("Narrow", own(), star()),
                ("Fenced", list(&[]), list(&["rank"])),
                ("Shut", list(&[]), star()),
                ("Stamped", list(&[]), list(&[])),
                ("Marked", if read { own() } else { list(&[]) }, star()),
                (
                    "Walled",
                    list(&[]),
                    if read { list(&["rank"]) } else { star() },
                ),
                ("Opened", list(&[]), if read { list(&[]) } else { star() }),
            ]
        };
        for major in [12, 13] {
            let php = read(major);
            for (model, fillable, guarded) in models(major) {
                let fills = Fills {
                    lists: Ok((fillable, guarded)),
                    columns: list(&["id", "label", "note", "rank", "created_at", "updated_at"]),
                    shown: BTreeMap::new(),
                    unguarded: false,
                    drops: Ok(()),
                };
                let keys = php["keys"][model].as_object().expect(model);
                assert!(keys.len() > 8);
                for (key, answer) in keys {
                    let got = fills.of(key);
                    let same = match answer.as_str().unwrap() {
                        "kept" => got == Fill::Kept,
                        "dropped" => {
                            // A key the table hasn't got, on a model with `$guarded`.
                            got == Fill::Dropped
                                || matches!(&got, Fill::Unknown(why) if why.contains("isn't a column"))
                        }
                        _ => matches!(&got, Fill::Unknown(why) if why.contains("throws")),
                    };
                    assert!(
                        same,
                        "Laravel {major} {model}::{key}: {answer}, not {got:?}"
                    );
                }
            }
        }
    }
}
