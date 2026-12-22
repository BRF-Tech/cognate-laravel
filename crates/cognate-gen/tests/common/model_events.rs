//! Which listeners PHP runs around a model's reads and writes: the rows both targets' tests
//! check, each on a copy of coll-app with one registration added to its code, and php-facts as
//! the collector writes them for it. The route `note` reads a `Book` and creates a `TrailEntry`.
//! It is complete only when every listener of the two is known and translated.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub const NOTE: &str = "handler:App\\Http\\Controllers\\ShelfController@note";

/// Where a row puts its PHP.
pub enum At {
    /// Nowhere: only php-facts differ (a package's listener, facts of an older collector).
    Facts,
    /// The start of `AppServiceProvider::boot()`.
    Boot(&'static str),
    /// The body of a method of a class of the app no provider calls.
    Later(&'static str),
}

pub struct Row {
    pub what: &'static str,
    pub at: At,
    /// Changes php-facts the way the collector's would differ.
    facts: fn(&mut Value),
    /// `None`: `note` is complete. `Some(text)`: it isn't, and the report says why with `text`.
    pub kept: Option<&'static str>,
}

fn same(_: &mut Value) {}

fn model<'a>(facts: &'a mut Value, name: &str) -> &'a mut Value {
    let class = format!("App\\Models\\{name}");
    let m = facts["laravel"]["models"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|m| m["class"] == class.as_str())
        .expect("the model's entry");
    &mut m["raw"]
}

fn observed(facts: &mut Value, name: &str, event: &str, listener: &str) {
    model(facts, name)["observers"] = json!([{"event": event, "observer": [listener]}]);
}

pub fn rows() -> Vec<Row> {
    let row = |what, at, facts, kept| Row {
        what,
        at,
        facts,
        kept,
    };
    vec![
        row("no listener", At::Facts, same, None),
        row(
            "a closure a provider registers",
            At::Boot("\\App\\Models\\TrailEntry::creating(fn ($e) => $e->actor = 'boot');"),
            |f| observed(f, "TrailEntry", "creating", "Closure"),
            Some("PHP runs a closure on `TrailEntry`'s `creating` event"),
        ),
        row(
            "a named event a provider listens for",
            At::Boot(
                "\\Illuminate\\Support\\Facades\\Event::listen('eloquent.created: App\\Models\\TrailEntry', fn () => null);",
            ),
            |f| observed(f, "TrailEntry", "created", "Closure"),
            Some("PHP runs a closure on `TrailEntry`'s `created` event"),
        ),
        row(
            "a wildcard listener",
            At::Boot("\\Illuminate\\Support\\Facades\\Event::listen('eloquent.*', fn () => null);"),
            |f| f["laravel"]["events"]["wildcards"] = json!(["eloquent.*"]),
            Some("wildcard listeners of `eloquent.*`"),
        ),
        row(
            "a wildcard listener of another model",
            At::Boot(
                "\\Illuminate\\Support\\Facades\\Event::listen('eloquent.*: App\\Models\\Locker', fn () => null);",
            ),
            |f| f["laravel"]["events"]["wildcards"] = json!(["eloquent.*: App\\Models\\Locker"]),
            None,
        ),
        row(
            "a package's observer",
            At::Facts,
            |f| observed(f, "TrailEntry", "created", "Acme\\Audit\\Recorder@created"),
            Some("`Acme\\Audit\\Recorder::created()`"),
        ),
        row(
            "a listener of the rows read",
            At::Boot("\\App\\Models\\Book::retrieved(fn ($b) => $b->price = 0);"),
            |f| {
                model(f, "Book")["observers"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"event": "retrieved", "observer": ["Closure"]}));
            },
            Some("PHP runs a closure on `Book`'s `retrieved` event"),
        ),
        row(
            "events the model dispatches",
            At::Facts,
            |f| {
                model(f, "TrailEntry")["events"] =
                    json!([{"event": "created", "class": "App\\Events\\Noted"}]);
            },
            Some("`$dispatchesEvents` sends `Noted` on `created`"),
        ),
        row(
            "a listener registered during a request",
            At::Later("\\App\\Models\\TrailEntry::creating(fn ($e) => $e->actor = 'late');"),
            same,
            Some("may register a listener for `TrailEntry`'s events"),
        ),
        row(
            "a listener registered during a request, for another model",
            At::Later("\\App\\Models\\Locker::creating(fn ($e) => $e->code = 'late');"),
            same,
            None,
        ),
        row(
            "a listener registered during a request, for a computed model",
            At::Later("$model = $this->model; $model::created(fn () => null);"),
            same,
            Some("may register a listener for `TrailEntry`'s events"),
        ),
        row(
            "a listener registered during a request, for a computed event",
            At::Later("app('events')->listen($this->event, fn () => null);"),
            same,
            Some("may register a listener for"),
        ),
        row(
            "a listener registered in a statement the parser doesn't read",
            At::Later(
                "for (;;) { goto end; } end: \\App\\Models\\TrailEntry::creating(fn () => null);",
            ),
            same,
            Some("may register a listener for `TrailEntry`'s events"),
        ),
        row(
            "a provider's listener under a condition",
            At::Boot(
                "if (getenv('NOTES')) { \\App\\Models\\TrailEntry::creating(fn () => null); }",
            ),
            same,
            Some("may register a listener for `TrailEntry`'s events"),
        ),
        row(
            "a computed event name on every boot",
            At::Boot(
                "foreach ([\\App\\Models\\Locker::class] as $m) { \\Illuminate\\Support\\Facades\\Event::listen('eloquent.created: '.$m, fn () => null); }",
            ),
            |f| observed(f, "Locker", "created", "Closure"),
            None,
        ),
        row(
            "an observer the queue runs",
            At::Boot("\\App\\Models\\TrailEntry::observe(\\App\\Observers\\Queued::class);"),
            |f| observed(f, "TrailEntry", "created", "App\\Observers\\Queued@created"),
            Some("implements `ShouldQueue`"),
        ),
        row(
            "facts without the models' listeners",
            At::Facts,
            |f| {
                model(f, "TrailEntry")
                    .as_object_mut()
                    .unwrap()
                    .remove("observers");
            },
            Some("collect the facts again"),
        ),
        row(
            "facts without the wildcard listeners",
            At::Facts,
            |f| {
                f["laravel"].as_object_mut().unwrap().remove("events");
            },
            Some("collect the facts again"),
        ),
    ]
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// Writes the row's app and php-facts under `dir`: their paths.
pub fn write(row: &Row, fixture: &Path, dir: &Path) -> (PathBuf, PathBuf) {
    let app = dir.join("app");
    copy(&fixture.join("app"), &app);
    match row.at {
        At::Facts => {}
        At::Boot(code) => {
            let path = app.join("app/Providers/AppServiceProvider.php");
            let text = std::fs::read_to_string(&path).unwrap();
            let head = "    public function boot(): void\n    {\n";
            assert!(text.contains(head), "{text}");
            std::fs::write(path, text.replace(head, &format!("{head}        {code}\n"))).unwrap();
        }
        At::Later(code) => std::fs::write(
            app.join("app/Support/Late.php"),
            format!(
                "<?php\n\nnamespace App\\Support;\n\nclass Late\n{{\n    public function __construct(private string $model, private string $event) {{}}\n\n    public function run(): void\n    {{\n        {code}\n    }}\n}}\n"
            ),
        )
        .unwrap(),
    }
    std::fs::write(
        app.join("app/Observers/Queued.php"),
        "<?php\n\nnamespace App\\Observers;\n\nuse Illuminate\\Contracts\\Queue\\ShouldQueue;\n\nclass Queued implements ShouldQueue\n{\n    public function created(\\App\\Models\\TrailEntry $entry): void\n    {\n    }\n}\n",
    )
    .unwrap();
    let mut facts: Value =
        serde_json::from_str(&std::fs::read_to_string(fixture.join("php-facts.json")).unwrap())
            .unwrap();
    (row.facts)(&mut facts);
    let path = dir.join("php-facts.json");
    std::fs::write(&path, facts.to_string()).unwrap();
    (app, path)
}

/// What is wrong with the row's report, if anything.
pub fn wrong(row: &Row, report: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(report).unwrap();
    let unit = parsed["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == NOTE)
        .expect("note's unit");
    let complete = unit["status"] == "generated";
    match row.kept {
        None if !complete => Some(format!("{}: kept in PHP: {unit}", row.what)),
        Some(_) if complete => Some(format!("{}: translated without it", row.what)),
        Some(why) if !texts(&parsed).iter().any(|t| t.contains(why)) => Some(format!(
            "{}: the report doesn't say {why:?}: {unit}",
            row.what
        )),
        _ => None,
    }
}

fn texts(v: &Value) -> Vec<&str> {
    match v {
        Value::String(s) => vec![s],
        Value::Array(a) => a.iter().flat_map(texts).collect(),
        Value::Object(o) => o.values().flat_map(texts).collect(),
        _ => Vec::new(),
    }
}
