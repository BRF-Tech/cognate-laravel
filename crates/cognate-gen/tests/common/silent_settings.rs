//! A macro of the app's or a setting of Eloquent's changes what a call in an action does, though
//! nothing in the action says so: PHP comes to a macro before the method a class only passes on.

use std::path::Path;

use cognate_gen::Generated;
use cognate_gen::report::Status;
use serde_json::{Value, json};

use crate::framework_routes::route;
use crate::route_middleware::copy;

const CLASS: &str = "App\\Http\\Controllers\\PlainController";

struct Case {
    /// What a provider's `boot()` does.
    boot: &'static str,
    action: &'static str,
    /// What the report says; `None`: the action is translated as without the provider.
    why: Option<&'static str>,
}

const WHERE_IN: &str = "return Note::query()->whereIn('id', [1])->get();";
const ORDER_BY: &str = "return Note::query()->orderBy('id')->get();";
const VALIDATE: &str =
    "$v = $request->validate(['title' => 'required|string']);\nreturn ['v' => $v['title']];";

const CASES: &[Case] = &[
    Case {
        boot: "Builder::macro('whereIn', fn ($column, $values) => $this->whereNotIn($column, $values));",
        action: WHERE_IN,
        why: Some("whereIn"),
    },
    Case {
        boot: "Builder::macro('whereIn', fn ($column, $values) => $this->whereNotIn($column, $values));",
        action: ORDER_BY,
        why: None,
    },
    Case {
        boot: "$name = 'where'.'In';\nBuilder::macro($name, fn ($column, $values) => $this);",
        action: WHERE_IN,
        why: Some("whereIn"),
    },
    Case {
        boot: "Builder::mixin(new Words);",
        action: WHERE_IN,
        why: Some("whereIn"),
    },
    Case {
        boot: "Builder::mixin(new Words);",
        action: ORDER_BY,
        why: None,
    },
    Case {
        boot: "HasMany::macro('get', fn () => 'macro');",
        action: "$note = Note::findOrFail(1);\nreturn $note->attachments()->get();",
        why: Some("get"),
    },
    Case {
        boot: "Request::macro('validate', fn (array $rules) => ['title' => 'macro']);",
        action: VALIDATE,
        why: Some("validate"),
    },
    Case {
        boot: "DB::macro('transaction', fn ($callback) => null);",
        action: "DB::transaction(function () {\nNote::query()->where('title', 'a')->delete();\n});\nreturn ['ok' => true];",
        why: Some("transaction"),
    },
    // The class has the method: PHP never comes to the macro.
    Case {
        boot: "Collection::macro('pluck', fn ($value) => 'macro');\nBuilder::macro('get', fn () => 'macro');",
        action: "return ['v' => Note::query()->get()->pluck('title')];",
        why: None,
    },
    Case {
        boot: "Model::$snakeAttributes = false;",
        action: "return Note::with('attachments')->first();",
        why: Some("$snakeAttributes"),
    },
    Case {
        boot: "Model::$snakeAttributes = true;",
        action: "return Note::with('attachments')->first();",
        why: None,
    },
];

/// `generate` takes the app and its php-facts.
pub fn check(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path) {
    let facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    let mut wrong = Vec::new();
    for case in CASES {
        for boot in ["", case.boot] {
            let dir = tempfile::tempdir().unwrap();
            let to = dir.path().join("app");
            copy(app, &to);
            let write = |path: &str, text: String| {
                let path = to.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            };
            write(
                "app/Support/Words.php",
                "<?php\n\nnamespace App\\Support;\n\nclass Words\n{\n    public function whereIn()\n    {\n        return fn ($column, $values) => $this;\n    }\n}\n".to_owned(),
            );
            write(
                "app/Providers/WordsProvider.php",
                format!(
                    "<?php\n\nnamespace App\\Providers;\n\nuse App\\Support\\Words;\nuse Illuminate\\Database\\Eloquent\\Builder;\nuse Illuminate\\Database\\Eloquent\\Model;\nuse Illuminate\\Database\\Eloquent\\Relations\\HasMany;\nuse Illuminate\\Http\\Request;\nuse Illuminate\\Support\\Collection;\nuse Illuminate\\Support\\Facades\\DB;\nuse Illuminate\\Support\\ServiceProvider;\n\nclass WordsProvider extends ServiceProvider\n{{\n    public function boot(): void\n    {{\n{boot}\n    }}\n}}\n"
                ),
            );
            write(
                "app/Http/Controllers/PlainController.php",
                format!(
                    "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Models\\Note;\nuse Illuminate\\Http\\Request;\nuse Illuminate\\Support\\Facades\\DB;\n\nclass PlainController extends Controller\n{{\n    public function answer(Request $request)\n    {{\n{}\n    }}\n}}\n",
                    case.action
                ),
            );
            let mut facts = facts.clone();
            let mut plain = route(
                "plain",
                &format!("{CLASS}@answer"),
                &["web", "auth"],
                json!([]),
            );
            plain["method"] = json!("POST");
            let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
            routes.push(plain);
            let file = dir.path().join("php-facts.json");
            std::fs::write(&file, facts.to_string()).unwrap();
            let got = generate(&to, &file);
            let id = format!("handler:{CLASS}@answer");
            let unit = got.report.units.iter().find(|u| u.id == id).unwrap();
            let why = case.why.filter(|_| !boot.is_empty());
            let said = |why: &str| {
                unit.gaps
                    .iter()
                    .any(|g| g.construct.contains(why) || g.evidence.contains(why))
            };
            let right = match why {
                None => unit.status == Status::Generated,
                Some(why) => unit.status != Status::Generated && said(why),
            };
            if !right {
                wrong.push(format!(
                    "{boot:?}, {:?}: {:?} {:?}",
                    case.action, unit.status, unit.gaps
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
