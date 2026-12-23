//! A small synthetic app for the relation tests of both targets: relations keyed on every key
//! argument Eloquent takes (positional and named), a pivot table without the column a relation
//! names, morph relations the child table can't hold, a string key and a composite key.
//! `write` puts the app, its php-facts and its schema in a directory; nothing in it is a golden.

use std::path::Path;

use serde_json::{Value, json};

/// A column: name, type, nullable.
type Column = (&'static str, &'static str, bool);

/// A model: class, table, columns (name, type, nullable), primary key, class body, relations
/// (method, kind, related class) as model:show lists them.
struct ModelRow {
    class: &'static str,
    table: &'static str,
    columns: &'static [Column],
    key: &'static [&'static str],
    body: &'static str,
    relations: &'static [(&'static str, &'static str, &'static str)],
}

const MODELS: &[ModelRow] = &[
    ModelRow {
        class: "Author",
        table: "authors",
        columns: &[
            ("id", "integer", false),
            ("code", "varchar", false),
            ("name", "varchar", false),
        ],
        key: &["id"],
        body: "    public function posts()
    {
        return $this->hasMany(Post::class, 'author_code', 'code');
    }

    public function entries()
    {
        return $this->hasMany(Post::class, localKey: 'code', foreignKey: 'author_code');
    }

    public function lead()
    {
        return $this->hasOne(Post::class, localKey: 'code', foreignKey: 'author_code');
    }

    public function marks()
    {
        return $this->morphMany(Mark::class, 'markable');
    }

    public function codeMarks()
    {
        return $this->morphMany(Mark::class, 'markable', localKey: 'code');
    }

    public function pins()
    {
        return $this->morphMany(Pin::class, 'pinnable');
    }

    public function seal()
    {
        return $this->morphOne(Seal::class, 'sealable');
    }
",
        relations: &[
            ("posts", "HasMany", "Post"),
            ("entries", "HasMany", "Post"),
            ("lead", "HasOne", "Post"),
            ("marks", "MorphMany", "Mark"),
            ("codeMarks", "MorphMany", "Mark"),
            ("pins", "MorphMany", "Pin"),
            ("seal", "MorphOne", "Seal"),
        ],
    },
    ModelRow {
        class: "Bin",
        table: "bins",
        columns: &[("code", "varchar", false), ("name", "varchar", false)],
        key: &["code"],
        body: "    protected $primaryKey = 'code';

    public $incrementing = false;

    protected $keyType = 'string';

    public function slats()
    {
        return $this->hasMany(Slat::class);
    }
",
        relations: &[("slats", "HasMany", "Slat")],
    },
    ModelRow {
        class: "Mark",
        table: "marks",
        columns: &[
            ("id", "integer", false),
            ("markable_type", "varchar", false),
            ("markable_id", "integer", false),
        ],
        key: &["id"],
        body: "    public function markable()
    {
        return $this->morphTo();
    }
",
        relations: &[("markable", "MorphTo", "Mark")],
    },
    ModelRow {
        class: "Pin",
        table: "pins",
        columns: &[("id", "integer", false), ("label", "varchar", false)],
        key: &["id"],
        body: "    public function pinnable()
    {
        return $this->morphTo();
    }
",
        relations: &[("pinnable", "MorphTo", "Pin")],
    },
    ModelRow {
        class: "Post",
        table: "posts",
        columns: &[
            ("id", "integer", false),
            ("author_id", "integer", false),
            ("author_code", "varchar", false),
            ("slug", "varchar", false),
        ],
        key: &["id"],
        body: "    public function author()
    {
        return $this->belongsTo(Author::class);
    }

    public function writer()
    {
        return $this->belongsTo(Author::class, 'author_code', 'code');
    }

    public function signer()
    {
        return $this->belongsTo(Author::class, ownerKey: 'code', foreignKey: 'author_code');
    }

    public function editor()
    {
        return $this->belongsTo(Author::class, relation: 'author');
    }

    public function helped()
    {
        return $this->linked(Author::class, 'code');
    }

    public function tags()
    {
        return $this->belongsToMany(Tag::class);
    }

    public function spelled()
    {
        return $this->belongsToMany(Tag::class, 'post_tag', 'post_id', 'tag_id', 'id', 'id');
    }

    public function labels()
    {
        return $this->belongsToMany(Tag::class, 'post_label', 'post_slug', 'tag_name', 'slug', 'name');
    }

    public function namedLabels()
    {
        return $this->belongsToMany(Tag::class, 'post_label', 'post_slug', 'tag_name', relatedKey: 'name', parentKey: 'slug');
    }

    public function ghosts()
    {
        return $this->belongsToMany(Tag::class, 'post_tag', 'post_ref', 'tag_id');
    }

    private function linked($class, $owner)
    {
        return $this->belongsTo($class, 'author_code', $owner);
    }
",
        relations: &[
            ("author", "BelongsTo", "Author"),
            ("writer", "BelongsTo", "Author"),
            ("signer", "BelongsTo", "Author"),
            ("editor", "BelongsTo", "Author"),
            ("helped", "BelongsTo", "Author"),
            ("tags", "BelongsToMany", "Tag"),
            ("spelled", "BelongsToMany", "Tag"),
            ("labels", "BelongsToMany", "Tag"),
            ("namedLabels", "BelongsToMany", "Tag"),
            ("ghosts", "BelongsToMany", "Tag"),
        ],
    },
    ModelRow {
        class: "Seal",
        table: "seals",
        columns: &[
            ("id", "integer", false),
            ("sealable_type", "varchar", false),
            ("sealable_id", "integer", false),
            ("sealable", "varchar", false),
        ],
        key: &["id"],
        body: "    public function sealable()
    {
        return $this->morphTo();
    }
",
        relations: &[("sealable", "MorphTo", "Seal")],
    },
    ModelRow {
        class: "Seat",
        table: "seats",
        columns: &[
            ("line", "integer", false),
            ("place", "integer", false),
            ("label", "varchar", false),
        ],
        key: &["line", "place"],
        body: "",
        relations: &[],
    },
    ModelRow {
        class: "Slat",
        table: "slats",
        columns: &[("id", "integer", false), ("bin_code", "varchar", false)],
        key: &["id"],
        body: "    public function bin()
    {
        return $this->belongsTo(Bin::class);
    }
",
        relations: &[("bin", "BelongsTo", "Bin")],
    },
    ModelRow {
        class: "Tag",
        table: "tags",
        columns: &[("id", "integer", false), ("name", "varchar", false)],
        key: &["id"],
        body: "",
        relations: &[],
    },
];

/// The pivot tables (no model).
const PIVOTS: &[(&str, &[Column])] = &[
    (
        "post_label",
        &[
            ("post_slug", "varchar", false),
            ("tag_name", "varchar", false),
        ],
    ),
    (
        "post_tag",
        &[("post_id", "integer", false), ("tag_id", "integer", false)],
    ),
];

/// The controller's methods: each returns a model's rows with one relation loaded (`None`: the
/// rows alone), ordered by a column.
pub const METHODS: &[(&str, &str, Option<&str>, &str)] = &[
    ("author", "Post", Some("author"), "id"),
    ("bin", "Slat", Some("bin"), "id"),
    ("codeMarks", "Author", Some("codeMarks"), "id"),
    ("editor", "Post", Some("editor"), "id"),
    ("entries", "Author", Some("entries"), "id"),
    ("ghosts", "Post", Some("ghosts"), "id"),
    ("helped", "Post", Some("helped"), "id"),
    ("labels", "Post", Some("labels"), "id"),
    ("lead", "Author", Some("lead"), "id"),
    ("markable", "Mark", Some("markable"), "id"),
    ("marks", "Author", Some("marks"), "id"),
    ("namedLabels", "Post", Some("namedLabels"), "id"),
    ("pinnable", "Pin", Some("pinnable"), "id"),
    ("pins", "Author", Some("pins"), "id"),
    ("posts", "Author", Some("posts"), "id"),
    ("seal", "Author", Some("seal"), "id"),
    ("sealable", "Seal", Some("sealable"), "id"),
    ("seats", "Seat", None, "line"),
    ("signer", "Post", Some("signer"), "id"),
    ("slats", "Bin", Some("slats"), "code"),
    ("spelled", "Post", Some("spelled"), "id"),
    ("tags", "Post", Some("tags"), "id"),
    ("writer", "Post", Some("writer"), "id"),
];

fn increments(key: &[&str], column: &str) -> bool {
    column == "id" && key == ["id"]
}

fn table(name: &str, columns: &[Column], key: &[&str]) -> Value {
    json!({
        "name": name,
        "columns": columns.iter().map(|(c, ty, nullable)| json!({
            "name": c,
            "type": ty,
            "nullable": nullable,
            "auto_increment": increments(key, c),
        })).collect::<Vec<_>>(),
        "primary_key": key,
        "indexes": [],
        "foreign_keys": [],
    })
}

fn facts() -> Value {
    let models: Vec<Value> = MODELS
        .iter()
        .map(|m| {
            let class = format!("App\\Models\\{}", m.class);
            json!({
                "class": class,
                "raw": {
                    "class": class,
                    "database": "sqlite",
                    "table": m.table,
                    "attributes": m.columns.iter().map(|(c, ty, nullable)| json!({
                        "name": c,
                        "type": ty,
                        "increments": increments(m.key, c),
                        "nullable": nullable,
                        "default": null,
                        "unique": m.key == [*c],
                        "fillable": false,
                        "hidden": false,
                        "appended": null,
                        "cast": increments(m.key, c).then_some("int"),
                    })).collect::<Vec<_>>(),
                    "relations": m.relations.iter().map(|(name, kind, related)| json!({
                        "name": name,
                        "type": kind,
                        "related": format!("App\\Models\\{related}"),
                    })).collect::<Vec<_>>(),
                    "events": [],
                    "observers": [],
                },
            })
        })
        .collect();
    let routes: Vec<Value> = METHODS
        .iter()
        .enumerate()
        .map(|(i, (method, ..))| {
            json!({
                "domain": null,
                "method": "GET|HEAD",
                "uri": format!("api/{method}"),
                "name": null,
                "action": format!("App\\Http\\Controllers\\LinkController@{method}"),
                "middleware": ["api"],
                "path": "app/Http/Controllers/LinkController.php:1",
                "order": i,
            })
        })
        .collect();
    // A default app's middleware, as tx-app's facts have it.
    let tx: Value =
        serde_json::from_str(include_str!("../fixtures/tx-app/php-facts.json")).unwrap();
    json!({
        "schema": "cognate.php-facts/1",
        "generated_at": "2026-12-04T00:00:00Z",
        "generator": {
            "package": "brf-tech/cognate-laravel",
            "version": "0.0.1",
            "laravel": "13.45.0",
        },
        "app_root": "app",
        "types": {
            "models": MODELS.iter().map(|m| json!({
                "class": format!("App\\Models\\{}", m.class),
                "file": format!("app/Models/{}.php", m.class),
                "line": 7,
                "abstract": false,
            })).collect::<Vec<_>>(),
        },
        "laravel": {
            "routes": routes,
            "models": models,
            "providers": [],
            "events": { "events": {}, "wildcards": [] },
            "http_middleware": tx["laravel"]["http_middleware"],
        },
        "errors": [],
    })
}

/// Writes `app/`, `php-facts.json` and `schema.json` under `dir`.
pub fn write(dir: &Path) {
    let put = |path: String, text: String| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    for m in MODELS {
        put(
            format!("app/app/Models/{}.php", m.class),
            format!(
                "<?php\n\nnamespace App\\Models;\n\nuse Illuminate\\Database\\Eloquent\\Model;\n\nclass {} extends Model\n{{\n    public $timestamps = false;\n\n{}}}\n",
                m.class, m.body
            ),
        );
    }
    let mut controller = String::from(
        "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse Illuminate\\Http\\JsonResponse;\n",
    );
    for m in MODELS {
        controller.push_str(&format!("use App\\Models\\{};\n", m.class));
    }
    controller.push_str("\nclass LinkController\n{\n");
    let mut routes = String::from(
        "<?php\n\nuse App\\Http\\Controllers\\LinkController;\nuse Illuminate\\Support\\Facades\\Route;\n\n",
    );
    for (method, model, relation, order) in METHODS {
        let query = match relation {
            Some(r) => format!("{model}::with('{r}')->orderBy('{order}')->get()"),
            None => format!("{model}::orderBy('{order}')->get()"),
        };
        controller.push_str(&format!(
            "    public function {method}(): JsonResponse\n    {{\n        return response()->json(['rows' => {query}]);\n    }}\n\n"
        ));
        routes.push_str(&format!(
            "Route::get('{method}', [LinkController::class, '{method}']);\n"
        ));
    }
    controller.push_str("}\n");
    put(
        "app/app/Http/Controllers/LinkController.php".to_owned(),
        controller,
    );
    put("app/routes/api.php".to_owned(), routes);
    put(
        "app/bootstrap/app.php".to_owned(),
        "<?php\n\nuse Illuminate\\Foundation\\Application;\nuse Illuminate\\Foundation\\Configuration\\Exceptions;\nuse Illuminate\\Foundation\\Configuration\\Middleware;\n\nreturn Application::configure(basePath: dirname(__DIR__))\n    ->withRouting(api: __DIR__.'/../routes/api.php')\n    ->withMiddleware(function (Middleware $middleware): void {\n        //\n    })\n    ->withExceptions(function (Exceptions $exceptions): void {\n        //\n    })->create();\n"
            .to_owned(),
    );
    put(
        "app/composer.json".to_owned(),
        "{\n    \"name\": \"cognate/relations-fixture\",\n    \"require\": {\n        \"php\": \"^8.3\"\n    },\n    \"autoload\": {\n        \"psr-4\": {\n            \"App\\\\\": \"app/\"\n        }\n    }\n}\n"
            .to_owned(),
    );
    put("php-facts.json".to_owned(), facts().to_string());
    let mut tables: Vec<Value> = MODELS
        .iter()
        .map(|m| table(m.table, m.columns, m.key))
        .chain(
            PIVOTS
                .iter()
                .map(|(name, columns)| table(name, columns, &[])),
        )
        .collect();
    tables.sort_by_key(|t| t["name"].as_str().unwrap().to_owned());
    put(
        "schema.json".to_owned(),
        json!({ "schema": "cognate.db-schema/1", "driver": "sqlite", "tables": tables })
            .to_string(),
    );
}

/// Each method's status in the report, and the text of its gaps and of the gap its relation's
/// model carries for it: `method: status | ...`.
pub fn rows(report: &Value) -> Vec<(String, String, String)> {
    let units = report["units"].as_array().unwrap();
    let unit = |id: &str| {
        units
            .iter()
            .find(|u| u["id"] == id)
            .unwrap_or_else(|| panic!("no unit {id}"))
    };
    METHODS
        .iter()
        .map(|(method, model, relation, _)| {
            let handler = unit(&format!(
                "handler:App\\Http\\Controllers\\LinkController@{method}"
            ));
            let of = unit(&format!("model:App\\Models\\{model}"));
            let mut why: Vec<String> = Vec::new();
            if let Some(r) = relation {
                let name = format!("`{model}::{r}()`");
                for g in of["gaps"].as_array().into_iter().flatten() {
                    if g["evidence"].as_str().is_some_and(|e| e.contains(&name)) {
                        why.push(g["construct"].as_str().unwrap().to_owned());
                    }
                }
            } else {
                why.push(of["status"].as_str().unwrap().to_owned());
            }
            // The one gap that is the answer's and not the relation's.
            for g in handler["gaps"].as_array().into_iter().flatten() {
                if g["construct"] == PIVOT_JSON {
                    why.push(PIVOT_JSON.to_owned());
                }
            }
            (
                (*method).to_owned(),
                handler["status"].as_str().unwrap().to_owned(),
                why.join("; "),
            )
        })
        .collect()
}

/// PHP's JSON of a many-to-many relation's models has their `pivot`, which the generated model
/// doesn't read: the relation is generated, an answer that shows it is 501.
const PIVOT_JSON: &str = "JSON of a many-to-many relation's models";

/// What each method must be. `generated`: PHP's relation, on PHP's keys. `rust`: the same on
/// Laravel Rust; the Go target doesn't render the relation's kind (501). Otherwise a 501, and the
/// text is the gap the relation leaves on its model, or `PIVOT_JSON`.
const EXPECTED: &[(&str, &str)] = &[
    ("author", "generated"),
    ("bin", "generated"),
    ("codeMarks", "morph relation with custom columns"),
    ("editor", "relation under another name"),
    ("entries", "generated"),
    ("ghosts", "relation whose key column isn't in the schema"),
    (
        "helped",
        "relation whose definition isn't a plain `return $this->...()`",
    ),
    (
        "labels",
        "many-to-many relation on another key than the models' own",
    ),
    ("lead", "generated"),
    ("markable", "rust"),
    ("marks", "rust"),
    (
        "namedLabels",
        "many-to-many relation on another key than the models' own",
    ),
    (
        "pinnable",
        "morph relation whose columns aren't in the schema",
    ),
    ("pins", "morph relation whose other side isn't modelled"),
    ("posts", "generated"),
    ("seal", "morph relation whose other side isn't modelled"),
    ("sealable", "morph-to field name taken"),
    ("seats", "kept-in-PHP"),
    ("signer", "generated"),
    ("slats", "generated"),
    ("spelled", PIVOT_JSON),
    ("tags", PIVOT_JSON),
    ("writer", "generated"),
];

/// Every method of [`rows`] is what `EXPECTED` says; `every_kind`: the target renders
/// many-to-many and morph relations (Laravel Rust).
pub fn check(rows: &[(String, String, String)], every_kind: bool) {
    assert_eq!(rows.len(), EXPECTED.len());
    let bad: Vec<String> = rows
        .iter()
        .zip(EXPECTED)
        .filter(|((method, status, why), (name, want))| {
            assert_eq!(method, name);
            let generated = status == "generated";
            match *want {
                "generated" => !generated || !why.is_empty(),
                "rust" => generated != every_kind || !why.is_empty(),
                gap => generated || why != gap,
            }
        })
        .map(|((method, status, why), (_, want))| {
            format!("{method}: {status} ({why}), want {want}")
        })
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
