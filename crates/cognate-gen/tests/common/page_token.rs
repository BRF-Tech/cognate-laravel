//! A handler that gives PHP's session a new CSRF token and renders a page: a 501 where the page
//! prints the token, since PHP prints the new one and the bridge has only the old one.

use std::path::Path;

use cognate_gen::Generated;
use serde_json::{Value, json};

use crate::framework_routes::route;
use crate::route_middleware::copy;

const CLASS: &str = "App\\Http\\Controllers\\DoorController";
const RENEW: &str = "$request->session()->regenerate();";
const FORM: Option<&str> = Some("the view `form` prints the one it had");

/// What it is, the handler's body, and what the report says of one that isn't translated.
type Case = (&'static str, String, Option<&'static str>);

fn cases() -> Vec<Case> {
    vec![
        (
            "a form with the new token",
            format!("{RENEW}\nreturn view('form');"),
            FORM,
        ),
        (
            "a page around the form",
            format!("{RENEW}\nreturn view('page');"),
            Some("the view `page` prints"),
        ),
        (
            "a page the class makes",
            format!("{RENEW}\nreturn $this->form();"),
            FORM,
        ),
        (
            "a form after either branch",
            format!("if ($request->boolean('new')) {{\n{RENEW}\n}}\nreturn view('form');"),
            FORM,
        ),
        (
            "a form on the other path",
            format!(
                "if ($request->boolean('new')) {{\n{RENEW}\nreturn view('plain');\n}}\nreturn view('form');"
            ),
            None,
        ),
        (
            "a page without a token",
            format!("{RENEW}\nreturn view('plain');"),
            None,
        ),
        (
            "a new ID, the token kept",
            "$request->session()->migrate();\nreturn view('form');".to_owned(),
            None,
        ),
        (
            "every key",
            "$request->session()->invalidate();\nreturn view('form');".to_owned(),
            Some("`$request->session()->invalidate()`"),
        ),
        (
            "the token alone",
            "$request->session()->regenerateToken();\nreturn view('form');".to_owned(),
            Some("`$request->session()->regenerateToken()`"),
        ),
    ]
}

/// `generate` takes the app and its php-facts; one route only PHP can answer makes the app share
/// PHP's session.
pub fn check(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path) {
    let facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    let mut wrong = Vec::new();
    for (what, body, why) in cases() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("app");
        copy(app, &to);
        let views = to.join("resources/views");
        std::fs::create_dir_all(&views).unwrap();
        for (name, text) in [
            ("form", "<form method=\"POST\">\n@csrf\n</form>\n"),
            ("page", "<main>\n@include('form')\n</main>\n"),
            ("plain", "<p>open</p>\n"),
        ] {
            std::fs::write(views.join(format!("{name}.blade.php")), text).unwrap();
        }
        std::fs::write(
            to.join("app/Http/Controllers/DoorController.php"),
            format!(
                "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse Illuminate\\Http\\Request;\nuse Illuminate\\View\\View;\n\nclass DoorController extends Controller\n{{\n    public function open(Request $request)\n    {{\n{body}\n    }}\n\n    private function form(): View\n    {{\n        return view('form');\n    }}\n}}\n"
            ),
        )
        .unwrap();
        let mut facts = facts.clone();
        let mut open = route("door", &format!("{CLASS}@open"), &["web"], json!([]));
        open["method"] = json!("POST");
        let package = route(
            "sanctum/token",
            "Laravel\\Sanctum\\Http\\Controllers\\TokenController@show",
            &["web"],
            json!([]),
        );
        facts["laravel"]["routes"]
            .as_array_mut()
            .unwrap()
            .extend([open, package]);
        let facts_file = dir.path().join("php-facts.json");
        std::fs::write(&facts_file, facts.to_string()).unwrap();
        let got = generate(&to, &facts_file);
        let id = format!("handler:{CLASS}@open");
        let unit = got
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .unwrap_or_else(|| panic!("{what}: no {id}"));
        let right = match why {
            None => unit.gaps.is_empty(),
            Some(why) => unit.gaps.iter().any(|g| g.evidence.contains(why)),
        };
        if !right {
            wrong.push(format!("{what}: {:?} {:?}", unit.status, unit.gaps));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
