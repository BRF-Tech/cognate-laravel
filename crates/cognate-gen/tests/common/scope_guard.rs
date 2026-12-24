//! A model with local scopes that also has a global scope stays in PHP: every handler that reads it
//! answers 501, so no translated scope runs without that condition. The model and its handlers are
//! the ones `parcel_counts` answers as PHP does; only the global scope is new here.

use std::path::Path;

use cognate_gen::Generated;
use cognate_gen::report::{Kind, Status, Unit};

use crate::route_middleware::copy;

const MODEL: &str = "app/Models/Parcel.php";
const CONTROLLER: &str = "handler:App\\Http\\Controllers\\ParcelCountController@";
/// Its handlers that are translated without the global scope.
const HANDLERS: &[&str] = &["all", "chosen", "depot", "listed", "loaded", "scoped"];

/// A handler whose gap is the relation it loaded and counts, not the model PHP keeps.
const COUNTS_LOADED: &str = "loaded";

/// A way an app gives `Parcel` a global scope: what it is, what the report says of it, the edit of
/// the model (from, to) and a file it adds.
type Way = (
    &'static str,
    &'static str,
    (&'static str, &'static str),
    (&'static str, &'static str),
);

const WAYS: &[Way] = &[
    (
        "a closure added in booted()",
        "global scope",
        (
            "    protected $guarded = [];\n",
            "    protected $guarded = [];\n\n    protected static function booted(): void\n    {\n        static::addGlobalScope('stored', fn (Builder $query) => $query->whereNotNull('depot_id'));\n    }\n",
        ),
        ("", ""),
    ),
    (
        "#[ScopedBy]",
        "ScopedBy",
        (
            "class Parcel extends Model",
            "#[\\Illuminate\\Database\\Eloquent\\Attributes\\ScopedBy(Scopes\\StoredScope::class)]\nclass Parcel extends Model",
        ),
        (
            "app/Models/Scopes/StoredScope.php",
            "<?php\n\nnamespace App\\Models\\Scopes;\n\nuse Illuminate\\Database\\Eloquent\\Builder;\nuse Illuminate\\Database\\Eloquent\\Model;\nuse Illuminate\\Database\\Eloquent\\Scope;\n\nclass StoredScope implements Scope\n{\n    public function apply(Builder $builder, Model $model): void\n    {\n        $builder->whereNotNull('depot_id');\n    }\n}\n",
        ),
    ),
    (
        "one a provider adds",
        "global scope",
        ("", ""),
        (
            "app/Providers/ParcelServiceProvider.php",
            "<?php\n\nnamespace App\\Providers;\n\nuse App\\Models\\Parcel;\nuse Illuminate\\Support\\ServiceProvider;\n\nclass ParcelServiceProvider extends ServiceProvider\n{\n    public function boot(): void\n    {\n        Parcel::addGlobalScope('stored', fn ($query) => $query->whereNotNull('depot_id'));\n    }\n}\n",
        ),
    ),
];

fn unit<'a>(got: &'a Generated, id: &str) -> &'a Unit {
    got.report
        .units
        .iter()
        .find(|u| u.id == id)
        .unwrap_or_else(|| panic!("no unit {id}"))
}

/// `generate` takes the app and its php-facts; `model_file` is `Parcel`'s generated file.
pub fn check(
    generate: &dyn Fn(&Path, &Path) -> Generated,
    app: &Path,
    facts: &Path,
    model_file: &str,
) {
    let plain = generate(app, facts);
    assert!(plain.files.iter().any(|f| f.path == model_file));
    for handler in HANDLERS {
        let unit = unit(&plain, &format!("{CONTROLLER}{handler}"));
        assert_eq!(unit.status, Status::Generated, "{handler}: {:?}", unit.gaps);
    }

    let mut wrong = Vec::new();
    for &(what, says, (from, to), (added, text)) in WAYS {
        let dir = tempfile::tempdir().unwrap();
        let copied = dir.path().join("app");
        copy(app, &copied);
        if !from.is_empty() {
            let file = copied.join(MODEL);
            let model = std::fs::read_to_string(&file).unwrap();
            assert_eq!(model.matches(from).count(), 1, "{what}");
            std::fs::write(&file, model.replace(from, to)).unwrap();
        }
        if !added.is_empty() {
            let file = copied.join(added);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let got = generate(&copied, facts);
        let model = unit(&got, "model:App\\Models\\Parcel");
        if model.status != Status::KeptInPhp
            || !model.reasons.iter().any(|r| r.contains(says))
            || got.files.iter().any(|f| f.path == model_file)
        {
            wrong.push(format!("{what}: {:?} {:?}", model.status, model.reasons));
        }
        // The controller's every handler, so that one added later is checked too.
        let handlers: Vec<&Unit> = got
            .report
            .units
            .iter()
            .filter(|u| u.kind == Kind::Handler && u.id.starts_with(CONTROLLER))
            .collect();
        assert!(handlers.len() >= HANDLERS.len(), "{what}");
        for unit in handlers {
            let gaps = serde_json::to_string(&unit.gaps).unwrap();
            let named = unit.id.ends_with(&format!("@{COUNTS_LOADED}")) || gaps.contains(says);
            if unit.status != Status::Partial || unit.gaps.is_empty() || !named {
                wrong.push(format!("{what}, {}: {:?} {gaps}", unit.id, unit.status));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
