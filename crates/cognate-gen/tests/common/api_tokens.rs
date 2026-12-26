//! Sanctum's personal access tokens and `Hash::`: the generated app issues, reads and ends the same
//! tokens with Sanctum's defaults, and names the setting that stops it where the app has others.

use std::path::{Path, PathBuf};

use cognate_gen::Generated;
use cognate_gen::report::Status;
use serde_json::{Value, json};

use crate::framework_routes::route;
use crate::route_middleware::copy;

const CLASS: &str = "App\\Http\\Controllers\\TokenController";
const TOKEN: &str = "$user->createToken('api')->plainTextToken";

/// What an app has beside the defaults, and what the report then says of which handler.
struct Case {
    what: &'static str,
    /// A file of the app's.
    file: Option<(&'static str, &'static str)>,
    /// What the user model has beside `HasApiTokens`.
    user: &'static str,
    /// The expression that issues the token.
    token: &'static str,
    /// The middleware of the logout.
    leave: &'static [&'static str],
    table: bool,
    refused: &'static [(&'static str, &'static str)],
}

const PLAIN: Case = Case {
    what: "Sanctum's defaults",
    file: None,
    user: "",
    token: TOKEN,
    leave: &["api", "auth:sanctum"],
    table: true,
    refused: &[],
};

fn cases() -> Vec<Case> {
    vec![
        PLAIN,
        Case {
            what: "the published config",
            file: Some((
                "config/sanctum.php",
                "<?php\n\nreturn ['guard' => ['web'], 'expiration' => null, 'token_prefix' => env('SANCTUM_TOKEN_PREFIX', '')];\n",
            )),
            ..PLAIN
        },
        Case {
            what: "tokens that expire",
            file: Some((
                "config/sanctum.php",
                "<?php\n\nreturn ['expiration' => 60];\n",
            )),
            refused: &[("enter", "`expiration`"), ("leave", "")],
            ..PLAIN
        },
        Case {
            what: "a check of the app's own",
            file: Some((
                "app/Providers/TokenProvider.php",
                "<?php\n\nnamespace App\\Providers;\n\nuse Illuminate\\Support\\ServiceProvider;\nuse Laravel\\Sanctum\\Sanctum;\n\nclass TokenProvider extends ServiceProvider\n{\n    public function boot(): void\n    {\n        Sanctum::authenticateAccessTokensUsing(fn ($token, $valid) => $valid && $token->name === 'api');\n    }\n}\n",
            )),
            refused: &[("enter", "authenticateAccessTokensUsing"), ("leave", "")],
            ..PLAIN
        },
        Case {
            what: "a trait's way to issue a token",
            file: Some((
                "app/Models/Signs.php",
                "<?php\n\nnamespace App\\Models;\n\ntrait Signs\n{\n    public function createToken(string $name)\n    {\n        return $this->tokens()->make(['name' => $name]);\n    }\n}\n",
            )),
            user: "use Signs { Signs::createToken insteadof \\Laravel\\Sanctum\\HasApiTokens; }",
            refused: &[("enter", "`createToken()` comes from"), ("leave", "")],
            ..PLAIN
        },
        Case {
            what: "a database without the table",
            table: false,
            refused: &[
                ("enter", "no `personal_access_tokens` table"),
                ("leave", ""),
            ],
            ..PLAIN
        },
        Case {
            what: "a token with abilities",
            token: "$user->createToken('api', ['read'])->plainTextToken",
            refused: &[("enter", "with abilities")],
            ..PLAIN
        },
        Case {
            what: "a route with a session",
            leave: &["web", "auth:sanctum"],
            refused: &[("leave", "")],
            ..PLAIN
        },
        Case {
            what: "another hasher",
            file: Some((
                "config/hashing.php",
                "<?php\n\nreturn ['driver' => 'argon2id'];\n",
            )),
            refused: &[("enter", "`driver`")],
            ..PLAIN
        },
    ]
}

/// `generate` takes the app, its php-facts and its schema.
pub fn check(
    generate: &dyn Fn(&Path, &Path, &Path) -> Generated,
    app: &Path,
    facts: &Path,
    schema: &Path,
) {
    for case in cases() {
        let what = case.what;
        let dir = tempfile::tempdir().unwrap();
        let (to, facts_file, schema_file) = written(&case, app, facts, schema, dir.path());
        let got = generate(&to, &facts_file, &schema_file);
        // The database reads the token's ID: one past 64 bits is PostgreSQL's error, as in PHP.
        let keys = ["int_key(id, 64, ", "IntKey(r, id, 64, "];
        assert!(
            what != PLAIN.what
                || got
                    .files
                    .iter()
                    .any(|f| keys.iter().any(|key| f.contents.contains(key)))
        );
        for name in ["enter", "leave"] {
            let id = format!("route:POST api/{name}");
            let unit = got.report.units.iter().find(|u| u.id == id).unwrap();
            let refused = case.refused.iter().find(|(n, _)| *n == name);
            assert_eq!(
                unit.status == Status::Generated,
                refused.is_none(),
                "{what}: {name}: {:?}",
                got.report
                    .units
                    .iter()
                    .filter(|u| u.id.contains("TokenController") || u.id.contains("Authenticate"))
                    .map(|u| (&u.id, &u.gaps))
                    .collect::<Vec<_>>()
            );
            if let Some((_, why)) = refused {
                let handler = format!("handler:{CLASS}@{name}");
                let handler = got.report.units.iter().find(|u| u.id == handler).unwrap();
                assert!(
                    why.is_empty() || handler.gaps.iter().any(|g| g.evidence.contains(why)),
                    "{what}: {name}: {:?}",
                    handler.gaps
                );
            }
        }
    }
}

/// Sanctum's defaults: the app, its facts and its schema.
#[allow(dead_code)]
pub fn write(app: &Path, facts: &Path, schema: &Path, dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    written(&PLAIN, app, facts, schema, dir)
}

fn written(
    case: &Case,
    app: &Path,
    facts: &Path,
    schema: &Path,
    dir: &Path,
) -> (PathBuf, PathBuf, PathBuf) {
    let read = |path: &Path| -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let to = dir.join("app");
    copy(app, &to);
    let write = |path: &str, text: &str| {
        let path = to.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let user = std::fs::read_to_string(to.join("app/Models/User.php")).unwrap();
    let at = user.find("class User").expect("the user model");
    let brace = at + user[at..].find('{').unwrap() + 1;
    write(
        "app/Models/User.php",
        &format!(
            "{}\n    use \\Laravel\\Sanctum\\HasApiTokens;\n    {}\n{}",
            &user[..brace],
            case.user,
            &user[brace..]
        ),
    );
    let lock = to.join("composer.lock");
    let mut packages = if lock.is_file() {
        read(&lock)
    } else {
        json!({"packages": []})
    };
    packages["packages"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "laravel/sanctum", "version": "v4.3.0"}));
    write("composer.lock", &packages.to_string());
    write(
        "app/Http/Controllers/TokenController.php",
        &format!(
            "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Models\\User;\nuse Illuminate\\Http\\Request;\nuse Illuminate\\Support\\Facades\\Hash;\nuse Illuminate\\Validation\\ValidationException;\n\nclass TokenController extends Controller\n{{\n    public function enter(Request $request)\n    {{\n        $request->validate(['email' => 'required|email', 'password' => 'required']);\n        $user = User::where('email', $request->email)->first();\n        if (! $user || ! Hash::check($request->password, $user->password)) {{\n            throw ValidationException::withMessages(['email' => ['Wrong.']]);\n        }}\n\n        return response()->json(['token' => {}]);\n    }}\n\n    public function leave(Request $request)\n    {{\n        $request->user()->currentAccessToken()->delete();\n\n        return response()->json(['message' => 'Out']);\n    }}\n}}\n",
            case.token
        ),
    );
    if let Some((path, text)) = case.file {
        write(path, text);
    }
    let mut facts = read(facts);
    for (name, middleware) in [("enter", &["api"][..]), ("leave", case.leave)] {
        let mut r = route(
            &format!("api/{name}"),
            &format!("{CLASS}@{name}"),
            middleware,
            json!([]),
        );
        r["method"] = json!("POST");
        facts["laravel"]["routes"].as_array_mut().unwrap().push(r);
    }
    let mut schema = read(schema);
    if case.table {
        let columns: Vec<Value> = [
            ("id", "integer"),
            ("tokenable_type", "varchar"),
            ("tokenable_id", "integer"),
            ("name", "text"),
            ("token", "varchar"),
            ("abilities", "text"),
            ("last_used_at", "datetime"),
            ("expires_at", "datetime"),
            ("created_at", "datetime"),
            ("updated_at", "datetime"),
        ]
        .iter()
        .enumerate()
        .map(|(i, (name, ty))| json!({"name": name, "type": ty, "nullable": i > 4}))
        .collect();
        schema["tables"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "personal_access_tokens", "columns": columns, "primary_key": ["id"]}));
    }
    let (facts_file, schema_file) = (dir.join("php-facts.json"), dir.join("schema.json"));
    std::fs::write(&facts_file, facts.to_string()).unwrap();
    std::fs::write(&schema_file, schema.to_string()).unwrap();
    (to, facts_file, schema_file)
}
