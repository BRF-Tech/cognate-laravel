//! A method or property PHP finds on an object by name counts wherever the class takes it from: one
//! of its traits, a trait of a trait, an alias or a parent. The generated app does what it says or
//! the report names it, on both targets; one that may be in a package's source is named too.

use std::path::{Path, PathBuf};

use cognate_gen::report::{Status, Unit};
use cognate_gen::{Generated, Options, SchemaSource};
use cognate_go_gen::LaravelGo;
use serde_json::{Value, json};

#[path = "../../cognate-gen/tests/common/framework_routes.rs"]
#[allow(dead_code)]
mod framework_routes;
#[path = "../../cognate-gen/tests/common/route_middleware.rs"]
#[allow(dead_code)]
mod route_middleware;

const TARGETS: [&str; 2] = ["Rust", "Go"];

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// A fixture's app, its php-facts and its schema.
struct Fixture {
    app: PathBuf,
    facts: PathBuf,
    schema: PathBuf,
}

fn fixture(name: &str) -> Fixture {
    let dir = crates().join("cognate-gen/tests/fixtures").join(name);
    let app = match name {
        "diff-app" => crates().join("../php/tests/fixtures/diff-app"),
        _ => dir.join("app"),
    };
    Fixture {
        app,
        facts: dir.join("php-facts.json"),
        schema: dir.join("schema.json"),
    }
}

/// What changes in the app: a file, and either its text or (what is there, its replacement).
enum Edit {
    New(&'static str, String),
    In(&'static str, &'static str, String),
}

fn new(path: &'static str, code: &str) -> Edit {
    let namespace = path
        .rsplit_once('/')
        .unwrap()
        .0
        .replacen("app", "App", 1)
        .replace('/', "\\");
    Edit::New(path, format!("<?php\n\nnamespace {namespace};\n\n{code}\n"))
}

/// The fixture with `edits`, and with `route` beside its own, generated for both targets.
fn generate(fixture: &Fixture, edits: &[Edit], route: Option<&Value>) -> [Generated; 2] {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    route_middleware::copy(&fixture.app, &app);
    for edit in edits {
        let (path, text) = match edit {
            Edit::New(path, text) => (path, text.clone()),
            Edit::In(path, from, to) => {
                let text = std::fs::read_to_string(app.join(path)).unwrap();
                assert_eq!(text.matches(from).count(), 1, "{path}: {from}");
                (path, text.replace(from, to))
            }
        };
        let path = app.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut facts: Value =
        serde_json::from_str(&std::fs::read_to_string(&fixture.facts).unwrap()).unwrap();
    let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
    routes.extend(route.cloned());
    let php_facts = dir.path().join("php-facts.json");
    std::fs::write(&php_facts, facts.to_string()).unwrap();
    let options = Options {
        app_dir: app,
        php_facts,
        audit: None,
        schema: SchemaSource::File(fixture.schema.clone()),
        package: Some("hooks-fixture".to_owned()),
        cognate: Default::default(),
        decisions: None,
        php_session: false,
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
        diff: None,
    };
    let rust = cognate_gen::generate(&options).unwrap();
    let (facts, db) = cognate_gen::load(&options).unwrap();
    let ir = cognate_gen::analyze(&options, facts, db).unwrap();
    [rust, cognate_go_gen::render(ir, &LaravelGo::new(None))]
}

fn unit<'a>(got: &'a Generated, id: &str) -> &'a Unit {
    let found = got.report.units.iter().find(|u| u.id == id);
    found.unwrap_or_else(|| panic!("no unit {id}"))
}

/// What the Go target says of a job only PHP sends, whatever its class.
const UNSENT: &str = "laravel-go: a queued job no translated code sends";

struct Case {
    what: &'static str,
    edits: Vec<Edit>,
    /// What a gap of the unit says; `None`: it has none.
    why: Option<&'static str>,
}

fn case(what: &'static str, why: Option<&'static str>, edits: Vec<Edit>) -> Case {
    Case { what, edits, why }
}

/// Every case on both targets, before the first failure is told.
fn check(fixture: &Fixture, id: &str, route: Option<&Value>, cases: &[Case]) {
    let mut wrong = Vec::new();
    for case in cases {
        for (got, target) in generate(fixture, &case.edits, route).iter().zip(TARGETS) {
            let unit = unit(got, id);
            let right = match case.why {
                None => unit.gaps.iter().all(|g| g.construct == UNSENT),
                Some(why) => {
                    unit.status != Status::Generated
                        && unit
                            .gaps
                            .iter()
                            .any(|g| g.construct.contains(why) || g.evidence.contains(why))
                }
            };
            if !right {
                wrong.push(format!(
                    "{target}: {}: {:?} {:?}",
                    case.what, unit.status, unit.gaps
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const DOOR: &str = "handler:App\\Http\\Controllers\\DoorController@pass";

/// A route `POST door` behind a login.
fn door_route(middleware: &[&str]) -> Value {
    let action = "App\\Http\\Controllers\\DoorController@pass";
    let mut route = framework_routes::route("door", action, middleware, json!([]));
    route["method"] = json!("POST");
    route
}

fn door(uses: &str, body: &str) -> Edit {
    new(
        "app/Http/Controllers/DoorController.php",
        &format!(
            "use App\\Models\\Note;\nuse Illuminate\\Http\\Request;\nuse Illuminate\\Support\\Facades\\Gate;\n\nclass DoorController extends Controller\n{{\n    {uses}\n    public function pass(Request $request)\n    {{\n{body}\n    }}\n}}"
        ),
    )
}

const UPDATE: &str = "public function update(\\App\\Models\\User $user, \\App\\Models\\Note $note): bool { return $user->id === $note->user_id; }";
const BEFORE: &str =
    "public function before($user, $ability) { return $user->id === 1 ? true : null; }";

fn policy(class: &str) -> Edit {
    new("app/Policies/NotePolicy.php", class)
}

/// `Gate::callPolicyBefore` asks a policy's `before()` whenever the object has one.
#[test]
fn a_policy_s_before_counts_wherever_it_comes_from() {
    let asks = || {
        door(
            "",
            "$note = Note::findOrFail(1);\nGate::authorize('update', $note);\nreturn redirect('/');",
        )
    };
    let with = |what, why, policies: Vec<Edit>| {
        let mut edits = vec![asks()];
        edits.extend(policies);
        case(what, why, edits)
    };
    let admins = || {
        new(
            "app/Policies/Admins.php",
            &format!("trait Admins {{ {BEFORE} }}"),
        )
    };
    let from = Some("`before()` comes from");
    let unread = Some("isn't in the app's source and may have `before()`");
    let cases = [
        with(
            "no before()",
            None,
            vec![policy(&format!("class NotePolicy {{ {UPDATE} }}"))],
        ),
        with(
            "Laravel's own trait",
            None,
            vec![policy(&format!(
                "class NotePolicy {{ use \\Illuminate\\Auth\\Access\\HandlesAuthorization; {UPDATE} }}"
            ))],
        ),
        with(
            "a parent without one",
            None,
            vec![
                new(
                    "app/Policies/Base.php",
                    &format!("abstract class Base {{ {UPDATE} }}"),
                ),
                policy("class NotePolicy extends Base {}"),
            ],
        ),
        with(
            "its own",
            Some("::before()` answers first"),
            vec![policy(&format!("class NotePolicy {{ {BEFORE} {UPDATE} }}"))],
        ),
        with(
            "a trait's",
            from,
            vec![
                admins(),
                policy(&format!("class NotePolicy {{ use Admins; {UPDATE} }}")),
            ],
        ),
        with(
            "a trait's trait's",
            from,
            vec![
                admins(),
                new("app/Policies/Staff.php", "trait Staff { use Admins; }"),
                policy(&format!("class NotePolicy {{ use Staff; {UPDATE} }}")),
            ],
        ),
        with(
            "an alias",
            from,
            vec![
                new(
                    "app/Policies/Admins.php",
                    "trait Admins { public function admin($user) { return $user->id === 1 ? true : null; } }",
                ),
                policy(&format!(
                    "class NotePolicy {{ use Admins {{ admin as before; }} {UPDATE} }}"
                )),
            ],
        ),
        with(
            "a parent's",
            from,
            vec![
                new(
                    "app/Policies/Base.php",
                    &format!("abstract class Base {{ {BEFORE} }}"),
                ),
                policy(&format!("class NotePolicy extends Base {{ {UPDATE} }}")),
            ],
        ),
        with(
            "a parent's trait's",
            from,
            vec![
                admins(),
                new(
                    "app/Policies/Base.php",
                    "abstract class Base { use Admins; }",
                ),
                policy(&format!("class NotePolicy extends Base {{ {UPDATE} }}")),
            ],
        ),
        with(
            "a package's trait",
            unread,
            vec![policy(&format!(
                "class NotePolicy {{ use \\Acme\\Access\\Admins; {UPDATE} }}"
            ))],
        ),
        with(
            "a package's parent",
            unread,
            vec![policy(&format!(
                "class NotePolicy extends \\Acme\\Access\\Policy {{ {UPDATE} }}"
            ))],
        ),
        // PHP takes the trait's method, not the parent's.
        with(
            "an ability a trait takes from the parent",
            Some("has no method `update()`"),
            vec![
                new(
                    "app/Policies/Base.php",
                    &format!("abstract class Base {{ {UPDATE} }}"),
                ),
                new(
                    "app/Policies/Closed.php",
                    "trait Closed { public function update($user, $note): bool { return false; } }",
                ),
                policy("class NotePolicy extends Base { use Closed; }"),
            ],
        ),
    ];
    let route = door_route(&["web", "auth"]);
    check(&fixture("diff-app"), DOOR, Some(&route), &cases);
}

/// `$this->authorize()` is the gate's only where it is Laravel's `AuthorizesRequests`.
#[test]
fn a_controller_s_own_authorize_counts_wherever_it_comes_from() {
    let asks = |uses: &str| {
        door(
            uses,
            "$note = Note::findOrFail(1);\n$this->authorize('update', $note);\nreturn redirect('/');",
        )
    };
    let policy = || policy(&format!("class NotePolicy {{ {UPDATE} }}"));
    let cases = [
        case(
            "Laravel's",
            None,
            vec![
                asks("use \\Illuminate\\Foundation\\Auth\\Access\\AuthorizesRequests;"),
                policy(),
            ],
        ),
        case(
            "a trait's",
            Some("authorize"),
            vec![
                asks("use Asks;"),
                policy(),
                new(
                    "app/Http/Controllers/Asks.php",
                    "trait Asks { public function authorize($ability, $on) { return true; } }",
                ),
            ],
        ),
        case(
            "a package's trait",
            Some("authorize"),
            vec![asks("use \\Acme\\Access\\Asks;"), policy()],
        ),
    ];
    let route = door_route(&["web", "auth"]);
    check(&fixture("diff-app"), DOOR, Some(&route), &cases);
}

const JOB: &str = "app/Jobs/NotifyPartnerOfPaidInvoice.php";
const TRIES: &str = "    public int $tries = 3;\n";
const BACKOFF: &str = "    public function backoff(): array";
const CLASS: &str = "class NotifyPartnerOfPaidInvoice implements";

/// What PHP reads of a job beside `handle()` (`Queue::createObjectPayload`, `CallQueuedHandler`).
#[test]
fn a_job_s_options_and_hooks_count_wherever_they_come_from() {
    let uses = |code: &str| Edit::In(JOB, TRIES, format!("{TRIES}    {code}\n"));
    let shared = |code: &str| new("app/Jobs/Shared.php", &format!("trait Shared {{ {code} }}"));
    let elsewhere = Some("job option or hook from a trait or a parent class");
    let unmapped = Some("job option that isn't mapped");
    let mut cases = vec![
        case("as it is", None, vec![]),
        case(
            "Laravel's traits",
            None,
            vec![uses(
                "use \\Illuminate\\Bus\\Batchable, \\Illuminate\\Queue\\InteractsWithQueue, \\Illuminate\\Queue\\SerializesModels, \\Illuminate\\Foundation\\Bus\\Dispatchable;",
            )],
        ),
        case(
            "a trait with nothing of it",
            None,
            vec![
                uses("use Shared;"),
                shared("public $backoff; private function label(): string { return 'a'; }"),
            ],
        ),
        case(
            "the class's own before its trait's",
            None,
            vec![
                uses("use Shared;"),
                shared("public function backoff(): array { return [1]; }"),
            ],
        ),
        case(
            "a trait's trait's",
            elsewhere,
            vec![
                uses("use Outer;"),
                new("app/Jobs/Outer.php", "trait Outer { use Shared; }"),
                shared("public function failed($e): void { report($e); }"),
            ],
        ),
        case(
            "an alias",
            elsewhere,
            vec![
                uses("use Shared { give as failed; }"),
                shared("public function give($e): void { report($e); }"),
            ],
        ),
        case(
            "a parent's",
            elsewhere,
            vec![
                Edit::In(JOB, CLASS, "class NotifyPartnerOfPaidInvoice extends Base implements".to_owned()),
                new("app/Jobs/Base.php", "abstract class Base { public $timeout = 5; }"),
            ],
        ),
        case(
            "a package's trait",
            Some("isn't in the app's source and may have one"),
            vec![uses("use \\Acme\\Jobs\\Tagged;")],
        ),
        case(
            "one of Laravel's classes that has them",
            Some("isn't in the app's source and may have one"),
            vec![Edit::In(
                JOB,
                CLASS,
                "class NotifyPartnerOfPaidInvoice extends \\Illuminate\\Queue\\CallQueuedClosure implements".to_owned(),
            )],
        ),
        case(
            "tries in a trait",
            elsewhere,
            vec![
                Edit::In(JOB, TRIES, "    use Shared;\n".to_owned()),
                shared("public $tries = 9;"),
            ],
        ),
        case(
            "backoff() in a trait",
            elsewhere,
            vec![
                Edit::In(
                    JOB,
                    BACKOFF,
                    "    use Shared { pauses as backoff; }\n\n    public function own(): array".to_owned(),
                ),
                Edit::In(JOB, "$this->backoff()[", "$this->own()[".to_owned()),
                shared("public function pauses(): array { return [1]; }"),
            ],
        ),
        case(
            "set in the constructor",
            Some("job option set when the job is built"),
            vec![Edit::In(
                JOB,
                "        public string $currency,\n    ) {}",
                "        public string $currency,\n    ) {\n        $this->timeout = 9;\n    }".to_owned(),
            )],
        ),
        case(
            "tries that isn't a number",
            unmapped,
            vec![Edit::In(
                JOB,
                TRIES,
                "    public $tries = PHP_INT_SIZE;\n".to_owned(),
            )],
        ),
    ];
    for (what, code) in [
        (
            "retryUntil()",
            "public function retryUntil() { return now()->addMinute(); }",
        ),
        (
            "middleware()",
            "public function middleware() { return [new \\Illuminate\\Queue\\Middleware\\WithoutOverlapping('a')]; }",
        ),
        (
            "failed()",
            "public function failed($e): void { report($e); }",
        ),
        ("$timeout", "public $timeout = 5;"),
        ("$maxExceptions", "public $maxExceptions = 1;"),
        ("$failOnTimeout", "public $failOnTimeout = true;"),
        (
            "$deleteWhenMissingModels",
            "public $deleteWhenMissingModels = true;",
        ),
    ] {
        cases.push(case(
            what,
            elsewhere,
            vec![uses("use Shared;"), shared(code)],
        ));
    }
    for (what, code) in [
        (
            "its own tries()",
            "public function tries(): int { return 9; }",
        ),
        (
            "its own queue()",
            "public function queue($queue, $job) { return $queue->push($job); }",
        ),
        ("its own $retryUntil", "public $retryUntil = 1900000000;"),
        (
            "its own $shouldBeEncrypted",
            "public $shouldBeEncrypted = true;",
        ),
    ] {
        cases.push(case(what, unmapped, vec![uses(code)]));
    }
    let id = "job:App\\Jobs\\NotifyPartnerOfPaidInvoice";
    check(&fixture("worker-app"), id, None, &cases);
}

/// A parent or trait the app hasn't the source of may set the job's connection or queue. A job that
/// isn't generated, whatever stops it, is refused by the code that sends it, before that code
/// writes.
#[test]
fn a_dispatch_of_a_job_that_is_not_generated_is_named() {
    const JOB: &str = "app/Jobs/IssueInvoice.php";
    let uses = |list: &str| {
        vec![Edit::In(
            JOB,
            "    use Queueable;\n",
            format!("    use {list};\n"),
        )]
    };
    let refused = Some("whose job isn't generated");
    let stopped = |what, code: &str| {
        case(
            what,
            refused,
            vec![Edit::In(
                JOB,
                "    use Queueable;\n",
                format!("    use Queueable;\n\n    {code}\n"),
            )],
        )
    };
    let cases = [
        case(
            "Laravel's",
            None,
            uses("Queueable, \\Illuminate\\Bus\\Batchable"),
        ),
        case(
            "a package's",
            Some("whose queue options aren't read"),
            uses("Queueable, \\Acme\\Jobs\\Tagged"),
        ),
        case("a trait's failed()", refused, {
            let mut edits = uses("Queueable, Tells");
            edits.push(new(
                "app/Jobs/Tells.php",
                "trait Tells { public function failed($e): void { report($e); } }",
            ));
            edits
        }),
        stopped(
            "its own middleware()",
            "public function middleware(): array { return [new \\App\\Jobs\\Held]; }",
        ),
        stopped(
            "Laravel's middleware",
            "public function middleware(): array { return [new \\Illuminate\\Queue\\Middleware\\WithoutOverlapping]; }",
        ),
        stopped(
            "retryUntil()",
            "public function retryUntil() { return now()->addHour(); }",
        ),
        stopped("an option", "public $failOnTimeout = true;"),
        stopped(
            "a failed() that isn't translated",
            "public function failed($e): void { shell_exec('true'); }",
        ),
        case(
            "a handle() that isn't translated",
            refused,
            vec![Edit::In(
                JOB,
                "        if ($issued > 0) {\n",
                "        shell_exec('true');\n        if ($issued > 0) {\n".to_owned(),
            )],
        ),
        // The job it sends stops it, and so the handler.
        case(
            "a job that sends one",
            refused,
            vec![
                Edit::In(
                    JOB,
                    "        if ($issued > 0) {\n",
                    "        Stopped::dispatch();\n        if ($issued > 0) {\n".to_owned(),
                ),
                new(
                    "app/Jobs/Stopped.php",
                    "class Stopped implements \\Illuminate\\Contracts\\Queue\\ShouldQueue { use \\Illuminate\\Foundation\\Queue\\Queueable; public function handle(): void { shell_exec('true'); } }",
                ),
            ],
        ),
    ];
    let id = "handler:App\\Http\\Controllers\\OrderController@bill";
    check(&fixture("tx-app"), id, None, &cases);
}

/// `$perPage ?: $model->getPerPage()`.
#[test]
fn a_model_s_page_size_counts_wherever_it_comes_from() {
    const BOOK: &str = "app/Models/Book.php";
    let uses = |name: &str| {
        Edit::In(
            BOOK,
            "    protected $guarded = [];\n",
            format!("    use {name};\n\n    protected $guarded = [];\n"),
        )
    };
    let sized = |code: &str| new("app/Models/Sized.php", &format!("trait Sized {{ {code} }}"));
    let why = Some("paginate() on a model whose page size may be its own");
    let own = "handler:App\\Http\\Controllers\\BookPageController@own";
    let rest = "handler:App\\Http\\Controllers\\BookPageController@rest";
    let books = fixture("routes-app");
    let method = "public function getPerPage() { return 3; }";
    check(
        &books,
        own,
        None,
        &[case(
            "a size of the call's own",
            None,
            vec![uses("Sized"), sized(method)],
        )],
    );
    check(
        &books,
        rest,
        None,
        &[
            case("no size", None, vec![]),
            case(
                "Laravel's trait",
                None,
                vec![uses(
                    "\\Illuminate\\Database\\Eloquent\\Factories\\HasFactory",
                )],
            ),
            case("a trait's method", why, vec![uses("Sized"), sized(method)]),
        ],
    );
}

/// `InvokeDeferredCallbacks` is the middleware of Laravel's that has a `terminate()`.
#[test]
fn a_middleware_that_extends_one_of_laravel_s_with_terminate_is_named() {
    let later = |parent: &str| {
        vec![
            door("", "return redirect('/');"),
            new(
                "app/Http/Middleware/Later.php",
                &format!(
                    "class Later extends \\Illuminate\\{parent} {{ public function handle($request, \\Closure $next) {{ return $next($request); }} }}"
                ),
            ),
        ]
    };
    let why = "middleware with a `terminate()` method";
    let route = door_route(&["web", "App\\Http\\Middleware\\Later"]);
    let mut wrong = Vec::new();
    for (parent, named) in [
        (
            "Foundation\\Http\\Middleware\\InvokeDeferredCallbacks",
            true,
        ),
        ("Http\\Middleware\\FrameGuard", false),
    ] {
        for got in &generate(&fixture("diff-app"), &later(parent), Some(&route)) {
            let units = got.report.units.iter().filter(|u| u.id.contains("Later"));
            let gaps: Vec<_> = units.flat_map(|u| &u.gaps).collect();
            if gaps.iter().any(|g| g.construct == why) != named {
                wrong.push(format!("{parent}: {gaps:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What a model's trait gives it: a boot method of its own and an accessor.
#[test]
fn what_a_model_takes_from_a_trait_counts() {
    let given = |code: &str| {
        vec![
            Edit::In(
                "app/Models/Note.php",
                "    protected $fillable",
                "    use Given;\n\n    protected $fillable".to_owned(),
            ),
            new("app/Models/Given.php", &format!("trait Given {{ {code} }}")),
        ]
    };
    let with = |what, why, body: &str, code: &str| {
        let mut edits = vec![door("", body)];
        if !code.is_empty() {
            edits.extend(given(code));
        }
        case(what, why, edits)
    };
    let made = "$request->validate(['title' => 'required|string']);\n$note = Note::create(['user_id' => 1, 'title' => $request->title]);\nreturn response()->json($note, 201);";
    let read = "$note = Note::findOrFail(1);\nreturn ['shout' => $note->getAttribute('shout')];";
    let route = door_route(&["web", "auth"]);
    check(
        &fixture("diff-app"),
        DOOR,
        Some(&route),
        &[
            with("a new note", None, made, ""),
            with(
                "nothing of it",
                None,
                made,
                "public function label(): string { return 'a'; }",
            ),
            with(
                "booted()",
                Some("Given::booted()"),
                made,
                "protected static function booted(): void { static::creating(fn ($note) => $note->body = 'set'); }",
            ),
            with("an attribute it hasn't", None, read, ""),
            with(
                "an accessor",
                Some("getAttribute() of an accessor"),
                read,
                "public function getShoutAttribute(): string { return 'a'; }",
            ),
        ],
    );
}

/// The connection a model's trait names is the one its queries use, as the model's own is.
#[test]
fn a_model_s_connection_counts_from_a_trait() {
    const METHOD: &str = "public function getConnectionName(): string { return 'ledger'; }";
    const ORDER: &str = "app/Models/Order.php";
    let edit = |code: &str| {
        Edit::In(
            ORDER,
            "    protected $guarded = [];\n",
            format!("    {code}\n\n    protected $guarded = [];\n"),
        )
    };
    let tx = fixture("tx-app");
    let own = generate(&tx, &[edit(METHOD)], None);
    let pinned = new(
        "app/Models/Pinned.php",
        &format!("trait Pinned {{ {METHOD} }}"),
    );
    let taken = generate(&tx, &[edit("use Pinned;"), pinned], None);
    for ((own, taken), target) in own.iter().zip(&taken).zip(TARGETS) {
        let gaps = |g: &Generated| -> Vec<(String, String)> {
            let units = g.report.units.iter();
            units
                .flat_map(|u| u.gaps.iter().map(|g| (u.id.clone(), g.evidence.clone())))
                .filter(|(_, evidence)| evidence.contains("`Order` on `ledger`"))
                .collect()
        };
        assert!(!gaps(own).is_empty(), "{target}");
        assert_eq!(gaps(own), gaps(taken), "{target}");
    }
}

/// How often the code outside the models asks for the rows of `model`, on Rust and on Go, in the
/// files whose path has `within`.
fn queries(got: &[Generated; 2], model: &str, within: &str) -> [usize; 2] {
    let calls: [Vec<String>; 2] = [
        ["::query(", "::find(", "::all("]
            .map(|call| format!("{model}{call}"))
            .into_iter()
            .chain([format!("create!({model} {{")])
            .collect(),
        ["model.Query", "php.Find", "php.Create", "php.FirstOrCreate"]
            .map(|call| format!("{call}[models.{model}]("))
            .to_vec(),
    ];
    let count = |n: usize| {
        let files = got[n].files.iter().filter(|f| {
            (f.path.ends_with(".rs") || f.path.ends_with(".go"))
                && !f.path.ends_with("_test.go")
                && f.path.contains(within)
                && !f.path.trim_start_matches("src/").starts_with("models")
        });
        files
            .flat_map(|f| f.contents.lines())
            .filter(|line| !line.trim_start().starts_with("//"))
            .map(|line| calls[n].iter().map(|c| line.matches(c).count()))
            .map(Iterator::sum::<usize>)
            .sum()
    };
    [count(0), count(1)]
}

/// A model on a connection the generated application doesn't set up is asked for nowhere, on both
/// targets: in actions, transactions, jobs, commands, observers, policies, services and the app's
/// functions, by a route's parameter, through a relation or as the user of a login.
#[test]
fn nothing_asks_a_connection_that_is_not_set_up() {
    const POST: &str = "app/Policies/PostPolicy.php";
    // A policy that asks for the rows of its model.
    let policy = || {
        Edit::In(
            POST,
            "        return $post->title !== '' && $user->name === 'editor';",
            "        return Post::query()->where('title', $user->name)->exists();".to_owned(),
        )
    };
    let mut wrong = Vec::new();
    for (app, model, path, class, edits) in [
        // An action, a job and a command.
        (
            "errors-app",
            "Trashlet",
            "app/Models/Trashlet.php",
            "class Trashlet extends Model\n{\n",
            vec![],
        ),
        // Transactions, jobs and functions of the app.
        (
            "tx-app",
            "Order",
            "app/Models/Order.php",
            "class Order extends Model\n{\n",
            vec![],
        ),
        // Relations and eager loads, from both sides.
        (
            "coll-app",
            "Shelf",
            "app/Models/Shelf.php",
            "class Shelf extends Model\n{\n",
            vec![],
        ),
        (
            "coll-app",
            "Book",
            "app/Models/Book.php",
            "class Book extends Model\n{\n",
            vec![],
        ),
        // What an observer of another model writes, a route's parameter, and a service.
        (
            "routes-app",
            "Logline",
            "app/Models/Logline.php",
            "class Logline extends Model\n{\n",
            vec![],
        ),
        (
            "routes-app",
            "Barge",
            "app/Models/Barge.php",
            "class Barge extends Model\n{\n",
            vec![],
        ),
        (
            "routes-app",
            "Coupon",
            "app/Models/Coupon.php",
            "class Coupon extends Model\n{\n",
            vec![],
        ),
        // A policy, a job and a command; the user of a login.
        (
            "translate-app",
            "Post",
            "app/Models/Post.php",
            "class Post extends Model\n{\n",
            vec![policy()],
        ),
        (
            "translate-app",
            "User",
            "app/Models/User.php",
            "class User extends Authenticatable\n{\n",
            vec![],
        ),
    ] {
        let fixture = fixture(app);
        let control = generate(&fixture, &edits, None);
        let before = queries(&control, model, "");
        // The Go target writes no policies.
        if !edits.is_empty() && queries(&control, model, "polic")[0] == 0 {
            wrong.push(format!("{app}: the policy asks nothing"));
        }
        let connection = format!("{class}    protected $connection = 'reporting';\n\n");
        let edits: Vec<Edit> = edits
            .into_iter()
            .chain([Edit::In(path, class, connection)])
            .collect();
        let after = queries(&generate(&fixture, &edits, None), model, "");
        if before.contains(&0) || after != [0, 0] {
            wrong.push(format!("{app}, {model}: {before:?}, then {after:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `getTenantKey()` of the app's own isn't the tenant's `id`.
#[test]
fn a_tenant_s_key_counts_from_a_trait() {
    let id = "handler:App\\Http\\Controllers\\NoteController@board";
    let tenant = |uses: &str| {
        Edit::In(
            "app/Models/Tenant.php",
            "class Tenant extends BaseTenant\n{\n",
            format!("class Tenant extends BaseTenant\n{{\n    {uses}\n"),
        )
    };
    check(
        &fixture("tenant-app"),
        id,
        None,
        &[
            case("stancl's", None, vec![]),
            case(
                "a trait's",
                Some("getTenantKey"),
                vec![
                    tenant("use Keyed;"),
                    new(
                        "app/Models/Keyed.php",
                        "trait Keyed { public function getTenantKey() { return 'a'; } }",
                    ),
                ],
            ),
        ],
    );
}

/// The dispatcher broadcasts an event whose parent says so.
#[test]
fn an_event_s_interfaces_count_from_its_parent() {
    const EVENT: &str = "app/Events/RefundNoted.php";
    let id = "handler:App\\Http\\Controllers\\RefundController@note";
    let parent = |name: &str| {
        Edit::In(
            EVENT,
            "final class RefundNoted\n",
            format!("final class RefundNoted extends {name}\n"),
        )
    };
    check(
        &fixture("events-app"),
        id,
        None,
        &[
            case(
                "its parent's",
                Some("that implements `ShouldBroadcast`"),
                vec![
                    parent("Told"),
                    new(
                        "app/Events/Told.php",
                        "abstract class Told implements \\Illuminate\\Contracts\\Broadcasting\\ShouldBroadcast {}",
                    ),
                ],
            ),
            case(
                "a package's parent",
                Some("of a parent class that isn't in the app's code"),
                vec![parent("\\Acme\\Events\\Told")],
            ),
        ],
    );
}

/// What a provider's `boot()` puts in a singleton, where the method is a trait's.
#[test]
fn a_provider_s_boot_counts_from_a_trait() {
    const PROVIDER: &str = "app/Formats/FormatProvider.php";
    let boot = "    public function boot(): void\n    {\n        $this->app->make(FormatShelf::class)->add($this->format());\n    }\n";
    check(
        &fixture("catalog-app"),
        "service:App\\Formats\\FormatShelf",
        None,
        &[
            case("the provider's own", None, vec![]),
            case(
                "a trait's",
                Some("from a trait"),
                vec![
                    Edit::In(PROVIDER, boot, "    use Shelves;\n".to_owned()),
                    new(
                        "app/Formats/Shelves.php",
                        &format!("trait Shelves\n{{\n{boot}}}"),
                    ),
                ],
            ),
        ],
    );
}
