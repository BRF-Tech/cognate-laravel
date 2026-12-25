//! The logged-in user in a handler, and logging in and out: translated to the framework's own
//! guard where that answers as PHP's does, and named in the report where it doesn't.

use std::path::Path;

use cognate_gen::Generated;
use cognate_gen::report::Status;
use serde_json::{Value, json};

use crate::framework_routes::route;
use crate::route_middleware::copy;

const CLASS: &str = "App\\Http\\Controllers\\DoorController";
const ENTER: &str = "$credentials = $request->validate(['email' => ['required', 'email'], 'password' => ['required']]);";
const LEAVE: &str = "$request->session()->invalidate();\n$request->session()->regenerateToken();\nreturn redirect('/');";

struct Case {
    what: &'static str,
    middleware: &'static [&'static str],
    body: String,
    /// What the report says of a body that isn't translated.
    why: Option<&'static str>,
}

fn case(
    what: &'static str,
    middleware: &'static [&'static str],
    body: impl Into<String>,
    why: Option<&'static str>,
) -> Case {
    Case {
        what,
        middleware,
        body: body.into(),
        why,
    }
}

fn cases() -> Vec<Case> {
    let attempt = |with: &str| {
        format!(
            "{ENTER}\nif (Auth::attempt({with})) {{\n$request->session()->regenerate();\nreturn redirect('/home');\n}}\nreturn redirect('/');"
        )
    };
    let auth: &[&str] = &["web", "auth"];
    let guest: &[&str] = &["web", "guest"];
    vec![
        case(
            "the user behind auth",
            auth,
            "return ['name' => $request->user()->name, 'id' => Auth::id(), 'in' => auth()->check()];",
            None,
        ),
        case(
            "the user under a name of the handler's",
            auth,
            "$who = $request->user();\nreturn ['name' => $who->name, 'mail' => auth()->user()->email];",
            None,
        ),
        case(
            "the user's own password, then a logout",
            auth,
            format!(
                "$request->validate(['password' => ['required', 'current_password']]);\n$user = $request->user();\n$name = $user->name;\nAuth::logout();\n{LEAVE}"
            ),
            None,
        ),
        case(
            "the password of whoever is logged in",
            &["web"],
            "$request->validate(['password' => 'required|current_password']);\nreturn redirect('/');",
            None,
        ),
        case(
            "whether there is a user",
            &["web"],
            "return ['in' => Auth::check(), 'out' => Auth::guest()];",
            None,
        ),
        case("a login", guest, attempt("$credentials"), None),
        case(
            "a login the browser may remember",
            guest,
            attempt("$credentials, $request->boolean('remember')"),
            None,
        ),
        case("a logout", auth, format!("Auth::logout();\n{LEAVE}"), None),
        case(
            "what the user may do, by the model's policy",
            auth,
            "$note = Note::findOrFail(1);\nGate::authorize('update', $note);\nif ($request->user()->cannot('view', $note)) {\nreturn redirect('/');\n}\nreturn ['may' => Gate::allows('update', $note)];",
            None,
        ),
        case(
            "an ability the policy hasn't",
            auth,
            "$note = Note::findOrFail(1);\nGate::authorize('share', $note);\nreturn redirect('/');",
            Some("has no method `share()`"),
        ),
        case(
            "an ability a guest may ask for",
            &["web"],
            "$note = Note::findOrFail(1);\nGate::authorize('update', $note);\nreturn redirect('/');",
            None,
        ),
        case(
            "a login with a condition on the user",
            guest,
            attempt(
                "['email' => $request->input('email'), 'password' => $request->input('password'), 'active' => 1]",
            ),
            Some("`active`"),
        ),
        case(
            "a login with a query",
            guest,
            attempt(
                "['email' => $request->input('email'), 'password' => $request->input('password'), fn ($q) => $q->where('id', '>', 1)]",
            ),
            Some("credentials whose keys"),
        ),
        case(
            "a logout that keeps the session",
            auth,
            "Auth::logout();\nreturn redirect('/');",
            Some("without `$request->session()->invalidate()`"),
        ),
        case(
            "the user after the logout",
            auth,
            format!("Auth::logout();\n$name = $request->user()?->name;\n{LEAVE}"),
            Some("where it also changes who that is"),
        ),
        case(
            "the user of a route without a session",
            &["api"],
            "return ['in' => Auth::check()];",
            Some("has no session"),
        ),
        case(
            "the user of another guard",
            &["web", "auth:admin"],
            "return ['name' => $request->user()->name];",
            Some("`auth:admin`"),
        ),
    ]
}

/// `generate` takes the app and its php-facts. The app keeps its session itself; one more route
/// that only PHP can answer (`also`) makes it share PHP's.
pub fn check(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path) {
    let facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    for case in cases() {
        run(generate, app, &facts, &case, None);
    }
    for (what, body, page, why) in [
        (
            "a page whose data compact() names",
            "$name = 'a';\nreturn view('door', compact('name'));",
            "{{ $name }} {{ app()->version() }}\n",
            None,
        ),
        (
            "a page whose data compact() takes from a variable",
            "$name = 'a';\n$names = ['name'];\nreturn view('door', compact($names));",
            "a page\n",
            Some("`compact($names)`"),
        ),
        (
            "compact() in a handler that isn't translated",
            "$name = shell_exec('id');\nreturn view('door', compact('name'));",
            "{{ $name }}\n",
            Some("`compact('name')`"),
        ),
        (
            "extract() before a page",
            "extract(['name' => 'a']);\nreturn view('door', compact('name'));",
            "a page\n",
            Some("`extract(["),
        ),
        (
            "a page with the user's name",
            "return view('door');",
            "@auth\n{{ auth()->user()->name }}\n@endauth\n",
            None,
        ),
        (
            "a page that prints the user whole",
            "return view('door');",
            "{{ auth()->user() }}\n",
            Some("`User::starred`"),
        ),
    ] {
        let case = case(what, &["web"], body, why);
        run_with(
            generate,
            app,
            &starred(&facts),
            &case,
            None,
            Some((page, STARRED)),
        );
    }
    // The login may hash the password again, and both store a remember token: the user's `save()`.
    let watched = "\n    protected static function booted(): void\n    {\n        static::saved(fn () => null);\n    }\n}\n";
    for mut case in cases().into_iter().filter(|c| c.why.is_none()) {
        if case.body.contains("Auth::attempt(") || case.body.contains("Auth::logout(") {
            case.why = Some("User::booted()");
            run_with(generate, app, &facts, &case, None, Some(("", watched)));
        }
    }
    // The generated app writes the `web` guard's remember cookie, kept as long as Laravel keeps it.
    let dir = tempfile::tempdir().unwrap();
    copy(app, dir.path());
    std::fs::create_dir_all(dir.path().join("config")).unwrap();
    for (guard, keeps, remember, why) in [
        ("web", "", "true", None),
        ("web", ", 'remember' => 60", "true", Some("a lifetime")),
        ("web", ", 'remember' => 60", "false", None),
        ("door", "", "true", Some("other than `web`")),
    ] {
        std::fs::write(
            dir.path().join("config/auth.php"),
            format!("<?php\n\nreturn [\n    'defaults' => ['guard' => '{guard}'],\n    'guards' => ['{guard}' => ['driver' => 'session', 'provider' => 'users'{keeps}]],\n    'providers' => ['users' => ['driver' => 'eloquent', 'model' => App\\Models\\User::class]],\n];\n"),
        )
        .unwrap();
        let body = format!(
            "{ENTER}\nif (Auth::attempt($credentials, {remember})) {{\nreturn redirect('/home');\n}}\nreturn redirect('/');"
        );
        let case = case("a remembered login", &["web", "guest"], body, why);
        run(generate, dir.path(), &facts, &case, None);
    }
    let auth: &[&str] = &["web", "auth"];
    for (what, body, why) in [
        (
            "the logged-in user as JSON",
            "return response()->json($request->user());",
            None,
        ),
        (
            "the logged-in user as JSON, a relation read before",
            "$n = count($request->user()->starred);\nreturn response()->json($request->user());",
            Some("`User::starred`"),
        ),
        (
            "the logged-in user as JSON, after a method of the class",
            "$this->pass($request);\nreturn response()->json($request->user());",
            Some("`User::starred`"),
        ),
    ] {
        let case = case(what, auth, body, why);
        run_with(
            generate,
            app,
            &starred(&facts),
            &case,
            None,
            Some(("a page\n", STARRED)),
        );
    }
    let shares = "shares its session";
    let package = route(
        "sanctum/token",
        "Laravel\\Sanctum\\Http\\Controllers\\TokenController@show",
        &["web"],
        json!([]),
    );
    for mut case in cases().into_iter().filter(|c| c.why.is_none()) {
        // Who is logged in comes from PHP's session; a login or logout here would be a second one.
        if case.body.contains("Auth::attempt(") || case.body.contains("Auth::logout()") {
            case.why = Some(shares);
        }
        run(generate, app, &facts, &case, Some(&package));
    }
}

/// The facts of `User` with a many-to-many relation (`STARRED`), which PHP's JSON shows with a
/// `pivot`.
fn starred(facts: &Value) -> Value {
    let mut facts = facts.clone();
    let user = facts["laravel"]["models"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|m| m["class"] == "App\\Models\\User")
        .unwrap();
    user["raw"]["relations"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "name": "starred", "type": "BelongsToMany", "related": "App\\Models\\Note"
        }));
    facts
}

const STARRED: &str = "\n    const LOADS = 'starred';\n\n    public function starred()\n    {\n        return $this->belongsToMany(Note::class, 'notes', 'user_id', 'id');\n    }\n}\n";

/// A model made column by column is one create, whose JSON is known. Text no rule says is a number
/// goes into an integer column as the number it spells, unless the answer shows the model: PHP's
/// still holds the text.
pub fn check_writes(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path) {
    let facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    let update = "$data = $request->validate(['user_id' => ['required', 'exists:users,id']]);\n$note = Note::findOrFail(1);\n$note->update($data);";
    for (what, body, why) in [
        (
            "a new model",
            "$request->validate(['title' => 'required|string']);\n$note = new Note;\n$note->title = $request->title;\n$note->save();\nreturn response()->json($note, 201);".to_owned(),
            None,
        ),
        (
            "text in an integer column",
            format!("{update}\nreturn redirect('/');"),
            None,
        ),
        (
            "text in an integer column, shown",
            format!("{update}\nreturn response()->json($note);"),
            Some("Str into Int"),
        ),
        (
            "text in an integer column of a model the gate was asked about",
            format!("$old = Note::findOrFail(1);\nif (! $request->user()->can('update', $old)) {{\nabort(403);\n}}\n{}\nreturn redirect('/');", update.replace("$note = Note::findOrFail(1);\n$note->", "$old->")),
            None,
        ),
        (
            "text in an integer column, and the gate asked after it",
            format!("{update}\nGate::authorize('update', $note);\nreturn redirect('/');"),
            Some("Str into Int"),
        ),
    ] {
        run(generate, app, &facts, &case(what, &["web", "auth"], body, why), None);
    }
}

/// A file the handler validates is stored as PHP's `UploadedFile` stores it; a body that could take
/// the file for a value, or a disk that isn't known, is named.
pub fn check_uploads(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path) {
    let facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    const RULES: &str = "$request->validate(['cover' => 'nullable|image|max:64']);";
    let store = "if ($request->hasFile('cover')) {\n$path = $request->file('cover')->store('covers', 'local');\nreturn redirect('/covers');\n}\nreturn redirect('/');";
    for (what, body, why) in [
        ("a stored picture", format!("{RULES}\n{store}"), None),
        (
            "all without validation",
            "return $request->all();".to_owned(),
            None,
        ),
        (
            "text only",
            "return response()->json(['title' => $request->input('title')]);".to_owned(),
            None,
        ),
        (
            "a file no rule asks for",
            store.to_owned(),
            Some("only a file the handler validates"),
        ),
        (
            "the whole request beside the file",
            format!("{RULES}\n$all = $request->all();\n{store}"),
            Some("only a file the handler validates"),
        ),
        (
            "the environment's disk",
            format!(
                "{RULES}\n$path = $request->file('cover')->store('covers');\nreturn redirect('/');"
            ),
            Some("a disk that isn't named"),
        ),
        (
            "a disk the app hasn't",
            format!(
                "{RULES}\n$path = $request->file('cover')->store('covers', 'attic');\nreturn redirect('/');"
            ),
            Some("disk `attic`"),
        ),
    ] {
        run(
            generate,
            app,
            &facts,
            &case(what, &["web"], body, why),
            None,
        );
    }
}

fn run(
    generate: &dyn Fn(&Path, &Path) -> Generated,
    app: &Path,
    facts: &Value,
    case: &Case,
    also: Option<&Value>,
) {
    run_with(generate, app, facts, case, also, None);
}

/// With a `page`: the view `door`, in an app whose user model ends with the code beside it.
fn run_with(
    generate: &dyn Fn(&Path, &Path) -> Generated,
    app: &Path,
    facts: &Value,
    case: &Case,
    also: Option<&Value>,
    page: Option<(&str, &str)>,
) {
    let what = case.what;
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("app");
    copy(app, &to);
    if let Some((page, code)) = page {
        std::fs::create_dir_all(to.join("resources/views")).unwrap();
        std::fs::write(to.join("resources/views/door.blade.php"), page).unwrap();
        let file = to.join("app/Models/User.php");
        let text = std::fs::read_to_string(&file).unwrap();
        let end = text.rfind('}').unwrap();
        std::fs::write(&file, format!("{}{code}", &text[..end])).unwrap();
    }
    std::fs::write(
        to.join("app/Http/Controllers/DoorController.php"),
        format!(
            "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse Illuminate\\Http\\Request;\nuse App\\Models\\Note;\nuse Illuminate\\Support\\Facades\\Auth;\nuse Illuminate\\Support\\Facades\\Gate;\n\nclass DoorController extends Controller\n{{\n    public function pass(Request $request)\n    {{\n{}\n    }}\n}}\n",
            case.body
        ),
    )
    .unwrap();
    std::fs::create_dir_all(to.join("app/Policies")).unwrap();
    std::fs::write(
        to.join("app/Policies/NotePolicy.php"),
        "<?php\n\nnamespace App\\Policies;\n\nuse App\\Models\\Note;\nuse App\\Models\\User;\n\nclass NotePolicy\n{\n    public function view(User $user, Note $note): bool\n    {\n        return true;\n    }\n\n    public function update(User $user, Note $note): bool\n    {\n        return $user->id === $note->user_id;\n    }\n}\n",
    )
    .unwrap();
    let mut facts = facts.clone();
    let mut door = route("door", &format!("{CLASS}@pass"), case.middleware, json!([]));
    door["method"] = json!("POST");
    let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
    routes.push(door);
    routes.extend(also.cloned());
    let facts_file = dir.path().join("php-facts.json");
    std::fs::write(&facts_file, facts.to_string()).unwrap();
    let got = generate(&to, &facts_file);

    // Only Rust refuses file names, so only its apps list the routes that read files.
    let rust = got.files.iter().any(|f| f.path.ends_with(".rs"));
    if rust && what == "a file no rule asks for" {
        let check = got
            .files
            .iter()
            .find(|f| f.path == "src/route_check.rs")
            .unwrap();
        let early = check
            .contents
            .split_once("// No application middleware")
            .unwrap()
            .1
            .split_once("return Err")
            .unwrap()
            .0;
        assert!(early.contains("\"POST door\""), "{early}");
    }
    if rust
        && matches!(
            what,
            "a stored picture" | "all without validation" | "text only"
        )
    {
        let input = got
            .files
            .iter()
            .find(|f| f.path == "src/http/php_input.rs")
            .unwrap();
        let routes = input
            .contents
            .split_once("const FILE_ROUTES:")
            .unwrap()
            .1
            .split_once("];")
            .unwrap()
            .0;
        assert_eq!(
            routes.contains("\"/door\""),
            what != "text only",
            "{what}: {routes}"
        );
    }
    let id = format!("handler:{CLASS}@pass");
    let unit = got
        .report
        .units
        .iter()
        .find(|u| u.id == id)
        .unwrap_or_else(|| panic!("{what}: no {id}"));
    assert_eq!(
        got.report.needs_php.is_empty(),
        also.is_none(),
        "{what}: {:?}",
        got.report.needs_php
    );
    match case.why {
        None => assert_eq!(unit.status, Status::Generated, "{what}: {:?}", unit.gaps),
        Some(why) => {
            assert_ne!(unit.status, Status::Generated, "{what}");
            assert!(
                unit.gaps.iter().any(|g| g.evidence.contains(why)),
                "{what}: {:?}",
                unit.gaps
            );
        }
    }
}
