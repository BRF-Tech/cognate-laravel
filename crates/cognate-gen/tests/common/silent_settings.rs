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
    /// The macros the booted app then holds, as php-facts has them: the class and the name.
    booted: &'static [(&'static str, &'static str)],
    action: &'static str,
    /// What the report says; `None`: the action is translated as without the provider.
    why: Option<&'static str>,
}

const BUILDER: &str = "Illuminate\\Database\\Eloquent\\Builder";
const WHERE_IN: &str = "return Note::query()->whereIn('id', [1])->get();";
const ORDER_BY: &str = "return Note::query()->orderBy('id')->get();";
const VALIDATE: &str =
    "$v = $request->validate(['title' => 'required|string']);\nreturn ['v' => $v['title']];";

const CASES: &[Case] = &[
    Case {
        boot: "Builder::macro('whereIn', fn ($column, $values) => $this->whereNotIn($column, $values));",
        booted: &[(BUILDER, "whereIn")],
        action: WHERE_IN,
        why: Some("whereIn"),
    },
    Case {
        boot: "Builder::macro('whereIn', fn ($column, $values) => $this->whereNotIn($column, $values));",
        booted: &[(BUILDER, "whereIn")],
        action: ORDER_BY,
        why: None,
    },
    Case {
        boot: "$name = 'where'.'In';\nBuilder::macro($name, fn ($column, $values) => $this);",
        booted: &[(BUILDER, "whereIn")],
        action: WHERE_IN,
        why: Some("whereIn"),
    },
    Case {
        boot: "Builder::mixin(new Words);",
        booted: &[(BUILDER, "whereIn")],
        action: WHERE_IN,
        why: Some("whereIn"),
    },
    Case {
        boot: "Builder::mixin(new Words);",
        booted: &[(BUILDER, "whereIn")],
        action: ORDER_BY,
        why: None,
    },
    Case {
        boot: "HasMany::macro('get', fn () => 'macro');",
        booted: &[("Illuminate\\Database\\Eloquent\\Relations\\Relation", "get")],
        action: "$note = Note::findOrFail(1);\nreturn $note->attachments()->get();",
        why: Some("get"),
    },
    Case {
        boot: "Request::macro('validate', fn (array $rules) => ['title' => 'macro']);",
        booted: &[("Illuminate\\Http\\Request", "validate")],
        action: VALIDATE,
        why: Some("validate"),
    },
    Case {
        boot: "DB::macro('transaction', fn ($callback) => null);",
        booted: &[("Illuminate\\Database\\DatabaseManager", "transaction")],
        action: "DB::transaction(function () {\nNote::query()->where('title', 'a')->delete();\n});\nreturn ['ok' => true];",
        why: Some("transaction"),
    },
    // The class has the method: PHP never comes to the macro.
    Case {
        boot: "Collection::macro('count', fn () => 'macro');\nBuilder::macro('get', fn () => 'macro');",
        booted: &[(BUILDER, "get")],
        action: "return ['v' => Note::query()->get()->count()];",
        why: None,
    },
    Case {
        boot: "Model::$snakeAttributes = false;",
        booted: &[],
        action: "return Note::with('attachments')->first();",
        why: Some("$snakeAttributes"),
    },
    Case {
        boot: "Model::$snakeAttributes = true;",
        booted: &[],
        action: "return Note::with('attachments')->first();",
        why: None,
    },
];

/// `generate` takes the app and its php-facts.
pub fn check(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path) {
    let facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    let mut wrong = Vec::new();
    for case in CASES {
        // Without the provider; with it, and facts from before php-facts had the booted app's macros
        // and settings; with it, and facts collected again. Facts that are older than the provider
        // don't tell of a macro whose name the code computes.
        for (boot, fresh) in [("", true), (case.boot, false), (case.boot, true)] {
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
            let laravel = facts["laravel"].as_object_mut().unwrap();
            if fresh {
                let mut macros = serde_json::Map::new();
                for (class, name) in case.booted.iter().filter(|_| !boot.is_empty()) {
                    macros.insert((*class).to_owned(), json!([name]));
                }
                laravel.insert("macros".to_owned(), macros.into());
                laravel.insert(
                    "mass_assignment".to_owned(),
                    json!({
                        "unguarded": false,
                        "prevents_silent_discards": false,
                        "snake_attributes": !boot.contains("$snakeAttributes = false"),
                    }),
                );
            } else {
                laravel.remove("macros");
                laravel.remove("mass_assignment");
            }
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
                    "{boot:?}, {:?}, facts collected again {fresh}: {:?} {:?}",
                    case.action, unit.status, unit.gaps
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The `signed` middleware asks a macro of the request's, which a provider may replace.
pub fn signature(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path) {
    let facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    for (macro_name, refused) in [
        ("hasValidSignatureWhileIgnoring", true),
        ("hasValidSignature", false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("app");
        copy(app, &to);
        std::fs::create_dir_all(to.join("app/Providers")).unwrap();
        std::fs::write(
            to.join("app/Providers/WordsProvider.php"),
            format!(
                "<?php\n\nnamespace App\\Providers;\n\nuse Illuminate\\Http\\Request;\nuse Illuminate\\Support\\ServiceProvider;\n\nclass WordsProvider extends ServiceProvider\n{{\n    public function boot(): void\n    {{\n        Request::macro('{macro_name}', fn () => true);\n    }}\n}}\n"
            ),
        )
        .unwrap();
        std::fs::write(
            to.join("app/Http/Controllers/PlainController.php"),
            "<?php\n\nnamespace App\\Http\\Controllers;\n\nclass PlainController extends Controller\n{\n    public function answer()\n    {\n        return ['ok' => true];\n    }\n}\n",
        )
        .unwrap();
        let mut facts = facts.clone();
        let signed = route(
            "signed-page",
            &format!("{CLASS}@answer"),
            &["web", "signed"],
            json!([]),
        );
        let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
        routes.push(signed);
        let file = dir.path().join("php-facts.json");
        std::fs::write(&file, facts.to_string()).unwrap();
        let got = generate(&to, &file);
        let gaps: Vec<&str> = got
            .report
            .routes
            .route_gaps
            .iter()
            .filter(|g| g.route.contains("signed-page"))
            .map(|g| g.gap.as_str())
            .collect();
        let named = gaps.iter().any(|g| g.contains(macro_name));
        assert_eq!(named, refused, "{macro_name}: {gaps:?}");
        assert!(refused || gaps.is_empty(), "{macro_name}: {gaps:?}");
    }
}
