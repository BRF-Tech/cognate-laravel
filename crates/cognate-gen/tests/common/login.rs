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
    for (what, page, why) in [
        (
            "a page with the user's name",
            "@auth\n{{ auth()->user()->name }}\n@endauth\n",
            None,
        ),
        (
            "a page that prints the user whole",
            "{{ auth()->user() }}\n",
            Some("`User::starred`"),
        ),
    ] {
        let case = case(what, &["web"], "return view('door');", why);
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
    let shares = "shares its session";
    let package = route(
        "sanctum/token",
        "Laravel\\Sanctum\\Http\\Controllers\\TokenController@show",
        &["web"],
        json!([]),
    );
    for mut case in cases().into_iter().filter(|c| c.why.is_none()) {
        case.why = Some(shares);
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
