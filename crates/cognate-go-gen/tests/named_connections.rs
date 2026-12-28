//! What an action does with a model of a connection it names, in both targets: a query on the one
//! the generated application sets up is translated, and what PHP does there afterwards is refused by
//! name. A query on any other connection is refused itself, before the action writes.

use std::path::Path;

use cognate_gen::report::{Report, Status};
use cognate_gen::{Options, SchemaSource};
use cognate_go_gen::LaravelGo;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// The gaps of `LogbookController@list` with this body, on Rust and Go. `default` is the app's
/// default connection in config/database.php.
fn gaps(default: &str, body: &str) -> [Vec<String>; 2] {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cognate-gen/tests/fixtures/routes-app");
    let dir = tempfile::tempdir().unwrap();
    let app_dir = dir.path().join("app");
    copy(&fixture.join("app"), &app_dir);
    std::fs::write(
        app_dir.join("config/database.php"),
        format!(
            "<?php return ['default' => {default}, 'connections' => ['reporting' => ['driver' => 'sqlite', 'database' => env('DB_DATABASE'), 'prefix' => '', 'foreign_key_constraints' => true]]];"
        ),
    )
    .unwrap();
    let controller = app_dir.join("app/Http/Controllers/LogbookController.php");
    let text = std::fs::read_to_string(&controller).unwrap();
    let start = text
        .find("        $twins = Twin::on('reporting')->orderBy('id')->get();")
        .unwrap();
    let end = start + text[start..].find("\n    }").unwrap();
    std::fs::write(
        &controller,
        format!("{}        {body}{}", &text[..start], &text[end..])
            .replace("use App\\Models\\Twin;", "use App\\Models\\Barge;\nuse App\\Models\\Twin;")
            .replace(
                "\nclass LogbookController\n{",
                "\nclass LogbookController\n{\n    private function sink(Barge $barge): void\n    {\n        $barge->delete();\n    }\n",
            ),
    )
    .unwrap();
    let options = Options {
        app_dir,
        php_facts: fixture.join("php-facts.json"),
        audit: None,
        schema: SchemaSource::File(fixture.join("schema.json")),
        package: Some("named-fixture".to_owned()),
        cognate: Default::default(),
        decisions: None,
        php_session: false,
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
        diff: None,
    };
    let of = |report: &Report| -> Vec<String> {
        const ID: &str = r"handler:App\Http\Controllers\LogbookController@list";
        let unit = report.units.iter().find(|u| u.id == ID).unwrap();
        assert_eq!(unit.status == Status::Generated, unit.gaps.is_empty());
        (unit.gaps.iter())
            .map(|g| format!("{}: {}", g.construct, g.evidence))
            .collect()
    };
    let rust = cognate_gen::generate(&options).unwrap();
    let (facts, db) = cognate_gen::load(&options).unwrap();
    let ir = cognate_gen::analyze(&options, facts, db).unwrap();
    [
        of(&rust.report),
        of(&cognate_go_gen::render(ir, &LaravelGo::new(None)).report),
    ]
}

const SQLITE: &str = "'sqlite'";
/// The default connection has a name of the app's own, and a variable may say another.
const OTHER: &str = "env('DB_CONNECTION', 'reporting')";
const FIRST: &str = "$barge = Barge::on('sqlite')->firstOrFail();";
const DONE: &str = "return response()->json(['done' => true]);";

#[test]
fn what_uses_a_database_after_the_query_is_refused() {
    let mut bad = Vec::new();
    for (body, what) in [
        (format!("{FIRST} $barge->touch(); {DONE}"), "$barge->touch()"),
        (format!("{FIRST} $barge->delete(); {DONE}"), "$barge->delete()"),
        (
            format!("{FIRST} $same = $barge; $same->delete(); {DONE}"),
            "$same->delete()",
        ),
        (
            format!("{FIRST} if ($barge->name === 'a') {{ $barge->delete(); }} {DONE}"),
            "$barge->delete()",
        ),
        (
            format!("Barge::on('sqlite')->firstOrFail()->delete(); {DONE}"),
            "Barge->delete()",
        ),
        (
            format!("{FIRST} return response()->json(['name' => $barge->fresh()->name]);"),
            "$barge->fresh()",
        ),
        (
            format!("{FIRST} return response()->json(['n' => $barge->anchors->count()]);"),
            "$barge->anchors",
        ),
        (
            format!("{FIRST} return response()->json(['n' => $barge->anchors()->count()]);"),
            "$barge->anchors()",
        ),
        (
            "return response()->json(Barge::on('sqlite')->get()->map(fn (Barge $b): int => $b->anchors->count()));".to_owned(),
            "$b->anchors",
        ),
        (
            format!("foreach (Barge::on('sqlite')->get() as $b) {{ $b->update(['name' => 'x']); }} {DONE}"),
            "$b->update()",
        ),
        (format!("{FIRST} $this->sink($barge); {DONE}"), "$barge passed on"),
        (
            format!("$barge = Barge::find(1) ?? Barge::on('sqlite')->first(); $barge->delete(); {DONE}"),
            "$barge->delete()",
        ),
    ] {
        for (n, found) in gaps(SQLITE, &body).iter().enumerate() {
            let named = found
                .iter()
                .any(|g| g.starts_with("use of a model read on a named connection: ") && g.contains(what));
            if !named {
                bad.push(format!("target {n}: {body}\n  {found:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn what_uses_no_database_after_the_query_is_translated() {
    let mut bad = Vec::new();
    for body in [
        format!("{FIRST} return response()->json($barge);"),
        "return response()->json(Barge::on('sqlite')->with('anchors')->orderBy('id')->get());".to_owned(),
        "$barge = Barge::on('sqlite')->first(); if ($barge === null) { abort(404); } return response()->json(['name' => $barge->name]);".to_owned(),
        "$all = Barge::on('sqlite')->orderBy('id')->get(); return response()->json(['any' => $all->isNotEmpty(), 'names' => $all->map(fn (Barge $b): string => $b->name)]);".to_owned(),
        format!("Barge::on('sqlite')->where('name', 'a')->delete(); {DONE}"),
        format!("$barge = Barge::firstOrFail(); $barge->delete(); {DONE}"),
    ] {
        for (n, found) in gaps(SQLITE, &body).iter().enumerate() {
            if !found.is_empty() {
                bad.push(format!("target {n}: {body}\n  {found:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The generated application has PHP's default connection, by the name the files give it. A query
/// on another is refused, whatever the action did before it and wherever the query is.
#[test]
fn a_query_on_a_connection_that_is_not_set_up_is_refused() {
    const WRITE: &str = "Barge::query()->where('id', 1)->update(['name' => 'here']);";
    let mut bad = Vec::new();
    for (default, body, named) in [
        (
            SQLITE,
            format!("$n = Barge::on('reporting')->count(); {DONE}"),
            "`Barge` on `reporting`",
        ),
        // The same database may have two names: the generated application knows one.
        (
            SQLITE,
            format!("$n = Barge::on('pgsql')->count(); {DONE}"),
            "`Barge` on `pgsql`",
        ),
        (
            OTHER,
            format!("$n = Barge::on('sqlite')->count(); {DONE}"),
            "`Barge` on `sqlite`",
        ),
        (
            SQLITE,
            format!("$n = Barge::on('tenant')->count(); {DONE}"),
            "`Barge` on `tenant`",
        ),
        (
            SQLITE,
            format!("$b = Barge::on('reporting')->find(1); {DONE}"),
            "`Barge` on `reporting`",
        ),
        (
            SQLITE,
            format!("{WRITE} $n = Barge::on('reporting')->count(); {DONE}"),
            "`Barge` on `reporting`",
        ),
        (
            SQLITE,
            format!(
                "{WRITE} Barge::on('reporting')->where('id', 1)->update(['name' => 'x']); {DONE}"
            ),
            "`Barge` on `reporting`",
        ),
        (
            SQLITE,
            format!("{WRITE} Barge::on('reporting')->where('id', 1)->delete(); {DONE}"),
            "`Barge` on `reporting`",
        ),
        (
            SQLITE,
            format!("{WRITE} $b = Twin::on('reporting')->firstOrCreate(['name' => 'x']); {DONE}"),
            "`Twin` on `reporting`",
        ),
        (
            SQLITE,
            format!(
                "{WRITE} $b = Twin::on('reporting')->updateOrCreate(['name' => 'x'], ['depth' => 1]); {DONE}"
            ),
            "`Twin` on `reporting`",
        ),
        (
            SQLITE,
            format!(
                "{WRITE} $b = Twin::on('reporting')->firstOrNew(['name' => 'x']); $b->save(); {DONE}"
            ),
            "`Twin` on `reporting`",
        ),
        (
            SQLITE,
            format!(
                "\\Illuminate\\Support\\Facades\\DB::transaction(function () {{ {WRITE} Barge::on('reporting')->where('id', 1)->update(['name' => 'x']); }}); {DONE}"
            ),
            "`Barge` on `reporting`",
        ),
        (
            SQLITE,
            format!("{WRITE} $n = Logbook::query()->count(); {DONE}"),
            "`Logbook` on `reporting`",
        ),
        (
            SQLITE,
            format!("{WRITE} $book = Logbook::find(1); {DONE}"),
            "`Logbook` on `reporting`",
        ),
        (
            SQLITE,
            format!("{WRITE} $books = Logbook::with('above')->get(); {DONE}"),
            "`Logbook` on `reporting`",
        ),
        (
            SQLITE,
            format!("$book = Logbook::on('other')->firstOrFail(); $book->touch(); {DONE}"),
            "`Logbook` on `other`",
        ),
    ] {
        for (n, found) in gaps(default, &body).iter().enumerate() {
            let gap =
                format!("query on a connection the generated application doesn't set up: {named}");
            if !found.contains(&gap) {
                bad.push(format!("target {n}: {body}\n  {found:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// `protected $connection = 'reporting'` is the current connection where the file says that is the
/// default one, and no variable can say another.
#[test]
fn a_model_on_a_connection_of_its_own() {
    let write =
        format!("$book = Logbook::query()->firstOrFail(); $book->depth = 3; $book->save(); {DONE}");
    let [rust, go] = gaps("'reporting'", &write);
    assert!(rust.is_empty(), "{rust:?}");
    assert!(go.is_empty(), "{go:?}");
    let own = "use of a model with a connection of its own without a query of its own: `Logbook`";
    for (n, found) in gaps(OTHER, &write).iter().enumerate() {
        assert!(found.iter().any(|g| g == own), "target {n}: {found:?}");
    }
}

/// A relation between two models of one connection is asked there.
#[test]
fn a_relation_between_models_of_one_connection() {
    let first = "$book = Logbook::query()->firstOrFail();";
    let mut bad = Vec::new();
    for body in [
        format!("{first} return response()->json(['a' => $book->above?->name]);"),
        format!("{first} return response()->json(['n' => $book->below()->count()]);"),
        "return response()->json(Logbook::with('above')->orderBy('id')->get()->map(fn (Logbook $b): array => ['a' => $b->above?->name]));".to_owned(),
        // The query deletes the row by its key, on the model's connection.
        format!("{first} $book->delete(); {DONE}"),
    ] {
        for (n, found) in gaps(OTHER, &body).iter().enumerate() {
            // The Go target says of the table's `tinyint(1)` what it can't read, whoever asks.
            if !found.iter().all(|g| g.contains("tinyint(1)")) {
                bad.push(format!("target {n}: {body}\n  {found:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
