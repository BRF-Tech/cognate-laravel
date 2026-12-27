//! What an action does with a model of another connection than the current one, in both targets:
//! the query that names it is translated, and what PHP does there afterwards is refused by name.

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
        format!("<?php return ['default' => {default}];"),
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
const FIRST: &str = "$barge = Barge::on('reporting')->firstOrFail();";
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
            format!("Barge::on('reporting')->firstOrFail()->delete(); {DONE}"),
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
            "return response()->json(Barge::on('reporting')->get()->map(fn (Barge $b): int => $b->anchors->count()));".to_owned(),
            "$b->anchors",
        ),
        (
            format!("foreach (Barge::on('reporting')->get() as $b) {{ $b->update(['name' => 'x']); }} {DONE}"),
            "$b->update()",
        ),
        (format!("{FIRST} $this->sink($barge); {DONE}"), "$barge passed on"),
        (
            format!("$barge = Barge::find(1) ?? Barge::on('reporting')->first(); $barge->delete(); {DONE}"),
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

/// The Go target has the app's default connection alone, and says so.
#[test]
fn what_uses_no_database_after_the_query_is_translated() {
    let mut bad = Vec::new();
    for body in [
        format!("{FIRST} return response()->json($barge);"),
        "return response()->json(Barge::on('reporting')->with('anchors')->orderBy('id')->get());".to_owned(),
        "$barge = Barge::on('reporting')->first(); if ($barge === null) { abort(404); } return response()->json(['name' => $barge->name]);".to_owned(),
        "$all = Barge::on('reporting')->orderBy('id')->get(); return response()->json(['any' => $all->isNotEmpty(), 'names' => $all->map(fn (Barge $b): string => $b->name)]);".to_owned(),
        format!("Barge::on('reporting')->where('name', 'a')->delete(); {DONE}"),
        format!("$barge = Barge::firstOrFail(); $barge->delete(); {DONE}"),
    ] {
        let [rust, go] = gaps(SQLITE, &body);
        if !rust.is_empty() {
            bad.push(format!("{body}\n  {rust:?}"));
        }
        let named = body.contains("on('reporting')");
        if named != go.iter().any(|g| g.contains("a connection other than the app's default")) {
            bad.push(format!("Go: {body}\n  {go:?}"));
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
    for default in [SQLITE, "env('DB_CONNECTION', 'reporting')"] {
        for (n, found) in gaps(default, &write).iter().enumerate() {
            assert!(
                found.iter().any(|g| g == own),
                "target {n}, {default}: {found:?}"
            );
        }
    }
    // `on()` takes the place of `$connection`, and the model keeps that one.
    let moved = format!("$book = Logbook::on('other')->firstOrFail(); $book->touch(); {DONE}");
    for found in gaps(SQLITE, &moved) {
        assert!(
            found.iter().any(|g| g.contains("`$book->touch()`")),
            "{found:?}"
        );
    }
}

/// A relation between two models of one connection is asked there. One that starts from a model
/// `on()` took to another place isn't: the related model keeps the name of its own class.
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
        let [rust, go] = gaps(SQLITE, &body);
        if !rust.is_empty() {
            bad.push(format!("{body}\n  {rust:?}"));
        }
        if !go
            .iter()
            .any(|g| g.contains("a connection other than the app's default"))
        {
            bad.push(format!("Go: {body}\n  {go:?}"));
        }
    }
    let moved =
        "return response()->json(Logbook::on('other')->with('above')->orderBy('id')->get());";
    for (n, found) in gaps(SQLITE, moved).iter().enumerate() {
        if !found
            .iter()
            .any(|g| g.contains("with a connection of its own") && g.contains("`Logbook`"))
        {
            bad.push(format!("target {n}: {moved}\n  {found:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
