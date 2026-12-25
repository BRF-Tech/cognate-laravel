//! A method of the app's services that isn't translated fails closed: it throws
//! `Cognate\NotTranslated`, which no `catch` of the app's takes, and the route that runs it
//! answers Cognate's 501. So a route whose code can reach one isn't complete, whatever the code
//! that reaches it looks like: the rows both targets' tests check, each on a copy of
//! herbarium-app with a few service classes added.
//!
//! A row is checked more than once, with another method in the place of its `@`: one that is
//! translated (the route is complete, so the row's shape itself is), one that isn't, and one only
//! the Go target doesn't render (complete on Rust).
//!
//! The translated method rounds a float, and the app's PHP range admits versions that round some
//! differently: the route that reaches it names the call (`details.run_time_guards`) and stays
//! complete, and one that doesn't has none.

use std::path::{Path, PathBuf};

/// Where a row puts its code.
pub enum At {
    /// The body of `Labels::of(string $code): string`, which the route's handler calls.
    Service(&'static str),
    /// The handler itself: statements, and the value it answers with.
    Handler(&'static str, &'static str),
    /// An expression of a route middleware's `handle()`.
    Middleware(&'static str),
    /// What a service provider's `boot()` hands the container's `Shelf` singleton, which the
    /// handler reads.
    Provider(&'static str),
}

pub struct Row {
    /// What makes the call: its receiver, mostly.
    pub what: &'static str,
    pub at: At,
    /// What `@` stands for: `METHODS`, `OBJECTS`, `INJECTED` or `VALUES`.
    names: [&'static str; 3],
}

/// A method of the rows' classes: translated; not translated; translated by the analysis and by
/// the Rust target, not rendered by the Go target.
const METHODS: [&str; 3] = ["plain", "text", "fixed"];
/// A class whose constructor calls a method of each of those kinds.
const OBJECTS: [&str; 3] = ["Straight", "Twisted", "Pinned"];
/// The controller's injected property of each of those classes.
const INJECTED: [&str; 3] = ["straight", "twisted", "pinned"];
/// What those methods answer with.
const VALUES: [&str; 3] = ["'plain'", "php_uname()", "number_format(2.5, 1)"];

/// Which of a row's three names stands in the place of its `@`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Reaches {
    Translated = 0,
    NotTranslated = 1,
    GoStub = 2,
}

const fn row(what: &'static str, at: At) -> Row {
    Row {
        what,
        at,
        names: METHODS,
    }
}

const fn object_row(what: &'static str, at: At) -> Row {
    Row {
        what,
        at,
        names: OBJECTS,
    }
}

/// A service's call of a method, by its receiver, as the translator types it.
pub const RECEIVERS: &[Row] = &[
    row(
        "a local from new",
        At::Service("$s = new Stamp; return $s->@();"),
    ),
    row(
        "a local from a call",
        At::Service("$s = $this->stamp(); return $s->@();"),
    ),
    row("a chained call", At::Service("return $this->stamp()->@();")),
    row("new", At::Service("return (new Stamp)->@();")),
    row(
        "a static call's result",
        At::Service("return Stamp::make()->@();"),
    ),
    row(
        "a property of another object",
        At::Service("$h = new Holder(new Stamp); return $h->stamp->@();"),
    ),
    row(
        "a nullable property",
        At::Service("return $this->@Loose(new Loose(new Stamp));"),
    ),
    row(
        "a conditional's result",
        At::Service("return ($code === 'x' ? new Stamp : Stamp::make())->@();"),
    ),
    row(
        "a closure's parameter",
        At::Service(
            "return implode(',', array_map(fn (Stamp $s): string => $s->@(), [new Stamp]));",
        ),
    ),
    row(
        "a constructor in a parameter's default",
        At::Service("return $this->@Defaulted();"),
    ),
];

/// An enum's method.
pub const ENUMS: &[Row] = &[
    row(
        "an enum parameter",
        At::Service("return $this->@Marked(Mark::Faded);"),
    ),
    row("an enum's case", At::Service("return Mark::Faded->@();")),
    row(
        "$this in an enum",
        At::Service("return $this->@Doubled(Mark::Faded);"),
    ),
];

/// A handler's own expressions over the services' objects (islands), by the call's receiver.
pub const ISLANDS: &[Row] = &[
    row(
        "a nullable variable in a handler",
        At::Handler(r"$s = \App\Services\Flora\Stamp::known($code);", "$s?->@()"),
    ),
    row(
        "new in a handler",
        At::Handler("", r"(new \App\Services\Flora\Stamp)->@()"),
    ),
    row(
        "a static call's result in a handler",
        At::Handler("", r"\App\Services\Flora\Stamp::make()->@()"),
    ),
    row(
        "a property in a handler",
        At::Handler(
            r"$h = new \App\Services\Flora\Holder(new \App\Services\Flora\Stamp);",
            "$h->stamp->@()",
        ),
    ),
    row(
        "a chained result in a handler",
        At::Handler("", r"\App\Services\Flora\Stamp::make()->again()->@()"),
    ),
    row(
        "an enum's case in a handler",
        At::Handler("", r"\App\Services\Flora\Mark::Faded->@()"),
    ),
    row(
        "a nullable enum in a handler",
        At::Handler("", r"\App\Services\Flora\Mark::tryFrom($code)?->@()"),
    ),
    row(
        "a loop's body in a handler",
        At::Handler(
            r"$names = []; foreach (['a', 'b'] as $n) { $names[] = (new \App\Services\Flora\Stamp)->@().$n; }",
            "$names",
        ),
    ),
    row(
        "a controller's own method",
        At::Handler("", "$this->@Label()"),
    ),
    row(
        "a middleware",
        At::Middleware(r"(new \App\Services\Flora\Stamp)->@()"),
    ),
];

/// A constructor that is translated itself and calls a method, run by the container.
pub const CONSTRUCTORS: &[Row] = &[
    object_row(
        "app(X::class)",
        At::Handler("", r"app(\App\Services\Flora\@::class)->plain()"),
    ),
    Row {
        what: "an injected service",
        at: At::Handler("", "$this->@->plain()"),
        names: INJECTED,
    },
    row(
        "a singleton a provider fills",
        At::Provider(r"(new \App\Services\Flora\Stamp)->@()"),
    ),
];

/// A call on an interface: any class that implements it may answer.
pub const INTERFACES: &[Row] = &[
    row(
        "an interface parameter",
        At::Service("return $this->@Printed(new Ink);"),
    ),
    row(
        "a property typed as an interface",
        At::Service("return $this->@Pressed(new Pressed(new Ink));"),
    ),
    row(
        "a class of an extending interface",
        At::Service("return $this->@Worded(new Calm);"),
    ),
    row(
        "an enum that implements the interface",
        At::Service("return $this->@Toned(new Flat);"),
    ),
    row(
        "an interface's object in a handler",
        At::Handler("", r"\App\Services\Flora\Ink::press()->@()"),
    ),
];

/// Guards: calls the analysis follows without the receiver's type. They keep being followed.
pub const GUARDS: &[Row] = &[
    row("$this", At::Service("return $this->@Own();")),
    row("a parameter", At::Service("return $this->@Of(new Stamp);")),
    row(
        "a property",
        At::Service("return $this->@Held(new Holder(new Stamp));"),
    ),
    object_row(
        "a constructor, new in a service",
        At::Service("return (new @)->plain();"),
    ),
    object_row(
        "a constructor, new in a handler",
        At::Handler("", r"(new \App\Services\Flora\@)->plain()"),
    ),
    row(
        "a variable in a handler",
        At::Handler(r"$s = \App\Services\Flora\Stamp::make();", "$s->@()"),
    ),
    row(
        "a static method in a handler",
        At::Handler("", r"\App\Services\Flora\Stamp::@Now()"),
    ),
    Row {
        what: "a provider's own expression",
        at: At::Provider("@"),
        names: VALUES,
    },
];

/// `@` replaced by the row's name for `reaches`.
fn filled(row: &Row, code: &str, reaches: Reaches) -> String {
    code.replace('@', row.names[reaches as usize])
}

/// One copy of `code` per kind of method, `@` replaced by its name and `%` by its body's value.
fn each(code: &str) -> String {
    let values = [
        "round(2.5) > 1.0 ? 'plain' : 'flat'",
        "php_uname()",
        "number_format(2.5, 1)",
    ];
    METHODS
        .iter()
        .zip(values)
        .map(|(name, value)| code.replace('@', name).replace('%', value))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A class `name` whose `text()` isn't translated and whose other methods are, `decl` its
/// declaration up to the name's end.
fn printed(decl: &str) -> String {
    format!(
        "{decl}
{{
{}
}}
",
        each("    public function @(): string { return %; }")
    )
}

/// The same, with every method translated on both targets.
fn whole(decl: &str, rest: &str) -> String {
    format!(
        "{decl}
{{
{rest}
{}
}}
",
        each("    public function @(): string { return 'whole'; }")
    )
}

/// The classes every copy gets, in `app/Services/Flora`.
fn classes() -> Vec<(String, String)> {
    let interface = each("    public function @(): string;");
    let mut out: Vec<(String, String)> = [
        (
            "Stamp",
            format!(
                "final class Stamp
{{
    public static function make(): self {{ return new self; }}

    public static function known(string $code): ?self {{ return $code === '' ? null : new self; }}

    public function again(): self {{ return new self; }}

{}
}}
",
                each("    public function @(): string { return %; }\n\n    public static function @Now(): string { return %; }")
            ),
        ),
        (
            "Mark",
            format!(
                "enum Mark: string
{{
    case Faded = 'faded';
    case Fresh = 'fresh';

{}
}}
",
                each("    public function @(): string { return %; }\n\n    public function @Twice(): string { return $this->@().$this->@(); }")
            ),
        ),
        (
            "Holder",
            format!(
                "final class Holder
{{
    public function __construct(public readonly Stamp $stamp) {{}}

{}
}}
",
                each("    public function @(): string { return $this->stamp->@(); }")
            ),
        ),
        (
            "Loose",
            format!(
                "final class Loose
{{
    public function __construct(private readonly ?Stamp $stamp = null) {{}}

{}
}}
",
                each("    public function @(): string { return $this->stamp?->@() ?? 'none'; }")
            ),
        ),
        (
            "Shelf",
            "final class Shelf
{
    private string $label = '';

    public function put(string $label): void { $this->label = $label; }

    public function label(): string { return $this->label; }
}
"
            .to_owned(),
        ),
        (
            "Pressed",
            format!(
                "final class Pressed
{{
    public function __construct(private readonly Printed $printed) {{}}

{}
}}
",
                each("    public function @(): string { return $this->printed->@(); }")
            ),
        ),
        ("Printed", format!("interface Printed\n{{\n{interface}\n}}\n")),
        (
            "Ink",
            whole(
                "final class Ink implements Printed",
                "    public static function press(): Printed { return new self; }\n",
            ),
        ),
        ("Wax", printed("final class Wax implements Printed")),
        ("Worded", format!("interface Worded\n{{\n{interface}\n}}\n")),
        ("Loud", "interface Loud extends Worded\n{\n}\n".to_owned()),
        ("Calm", whole("final class Calm implements Worded", "")),
        ("Shout", printed("final class Shout implements Loud")),
        ("Toned", format!("interface Toned\n{{\n{interface}\n}}\n")),
        ("Flat", whole("final class Flat implements Toned", "")),
        (
            "Sharp",
            printed("enum Sharp: string implements Toned")
                .replacen("{\n", "{\n    case High = 'high';\n\n", 1),
        ),
    ]
    .into_iter()
    .map(|(name, code)| (name.to_owned(), code))
    .collect();
    for (object, method) in OBJECTS.iter().zip(METHODS) {
        out.push((
            (*object).to_owned(),
            format!(
                "final class {object}
{{
    private string $name;

    public function __construct() {{ $this->name = $this->{method}Name(); }}

    public function plain(): string {{ return 'plain'; }}

{}
}}
",
                each("    private function @Name(): string { return %; }")
            ),
        ));
    }
    out
}

/// `Labels`, the service the rows' handler calls. Its own untranslated method is `textOwn()`.
fn labels(body: &str) -> String {
    let helpers = each(
        "    private function @Own(): string { return %; }

    private function @Of(Stamp $s): string { return $s->@(); }

    private function @Held(Holder $h): string { return $h->@(); }

    private function @Loose(Loose $l): string { return $l->@(); }

    private function @Marked(Mark $m): string { return $m->@(); }

    private function @Doubled(Mark $m): string { return $m->@Twice(); }

    private function @Printed(Printed $p): string { return $p->@(); }

    private function @Pressed(Pressed $p): string { return $p->@(); }

    private function @Worded(Worded $w): string { return $w->@(); }

    private function @Toned(Toned $t): string { return $t->@(); }
",
    );
    let defaulted: String = METHODS
        .iter()
        .zip(OBJECTS)
        .map(|(m, o)| {
            format!(
                "    private function {m}Defaulted({o} $o = new {o}): string {{ return $o->plain(); }}\n\n"
            )
        })
        .collect();
    format!(
        "final class Labels
{{
    public function of(string $code): string
    {{
        {body}
    }}

    private function stamp(): Stamp {{ return new Stamp; }}

{defaulted}{helpers}}}
"
    )
}

/// Puts `row`'s code into `app`, a copy of herbarium-app, reaching what `reaches` says, and
/// answers with the PHP facts to generate it from: `facts`, or a copy beside `app`.
pub fn write(app: &Path, facts: &Path, row: &Row, reaches: Reaches) -> PathBuf {
    let put = |name: &str, code: &str| {
        std::fs::write(
            app.join(format!("app/Services/Flora/{name}.php")),
            format!(
                "<?php\n\ndeclare(strict_types=1);\n\nnamespace App\\Services\\Flora;\n\n{code}"
            ),
        )
        .unwrap();
    };
    for (name, code) in classes() {
        put(&name, &code);
    }
    let (of, before, value) = match &row.at {
        At::Service(of) => (*of, "", "$this->labels->of($code)"),
        At::Handler(before, value) => ("return 'unused';", *before, *value),
        At::Middleware(_) => ("return 'unused';", "", "'unused'"),
        At::Provider(_) => (
            "return 'unused';",
            "",
            r"app(\App\Services\Flora\Shelf::class)->label()",
        ),
    };
    put("Labels", &labels(&filled(row, of, reaches)));
    let mut edits = vec![
        (
            "app/Http/Controllers/TaxonController.php",
            "class TaxonController\n{\n",
            format!(
                "class TaxonController\n{{\n    public function __construct(private readonly \\App\\Services\\Flora\\Labels $labels{}) {{}}\n\n{}\n",
                INJECTED
                    .iter()
                    .zip(OBJECTS)
                    .map(|(p, o)| format!(", private readonly \\App\\Services\\Flora\\{o} ${p}"))
                    .collect::<String>(),
                each(
                    "    private function @Label(): string { return (new \\App\\Services\\Flora\\Stamp)->@(); }\n"
                )
            ),
        ),
        (
            "app/Http/Controllers/TaxonController.php",
            "'fern' => $taxon->isFern(),",
            format!("'fern' => {},", filled(row, value, reaches)),
        ),
        (
            "app/Http/Controllers/TaxonController.php",
            "abort(404, 'No such taxon.');\n        }\n",
            format!(
                "abort(404, 'No such taxon.');\n        }}\n        {}\n",
                filled(row, before, reaches)
            ),
        ),
    ];
    if let At::Middleware(value) = &row.at {
        edits.push((
            "app/Http/Middleware/StampHerbarium.php",
            "tenancy()->initialized ? 'tenant' : 'central'",
            filled(row, value, reaches),
        ));
    }
    for (path, from, to) in edits {
        let path = app.join(path);
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n");
        assert_eq!(text.matches(from).count(), 1, "{from}");
        std::fs::write(&path, text.replace(from, &to)).unwrap();
    }
    let At::Provider(value) = &row.at else {
        return facts.to_owned();
    };
    std::fs::write(
        app.join("app/Providers/ShelfServiceProvider.php"),
        format!(
            r"<?php

namespace App\Providers;

use App\Services\Flora\Shelf;
use Illuminate\Support\ServiceProvider;

class ShelfServiceProvider extends ServiceProvider
{{
    public function register(): void
    {{
        $this->app->singleton(Shelf::class);
    }}

    public function boot(): void
    {{
        $this->app->make(Shelf::class)->put({});
    }}
}}
",
            filled(row, value, reaches)
        ),
    )
    .unwrap();
    let mut with: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    with["laravel"]["providers"] = serde_json::json!([r"App\Providers\ShelfServiceProvider"]);
    let path = app.with_file_name("php-facts.json");
    std::fs::write(&path, with.to_string()).unwrap();
    path
}

/// What is wrong with `row`'s report, if anything: the route is complete or not, as `complete`
/// says, and the service that calls the method is translated itself.
pub fn check(
    row: &Row,
    reaches: Reaches,
    complete: bool,
    report: &serde_json::Value,
) -> Vec<String> {
    let what = format!("{} (`{}`)", row.what, row.names[reaches as usize]);
    let unit = |id: &str| {
        report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id)
            .unwrap_or_else(|| panic!("{what}: no unit {id}"))
    };
    let mut bad = Vec::new();
    // `textOwn()`'s is its one gap of the analysis: `of()` is translated.
    let gaps: Vec<&serde_json::Value> = unit(r"service:App\Services\Flora\Labels")["gaps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|g| {
            !g["evidence"]
                .as_str()
                .unwrap_or("")
                .contains("`number_format`")
        })
        .collect();
    if gaps.len() != 1 {
        bad.push(format!("{what}: the service that calls it has {gaps:?}"));
    }
    let route = unit(match row.at {
        At::Middleware(_) => "route:GET|HEAD api/herbaria/{herbarium}/shelf",
        _ => "route:GET|HEAD api/taxa/{code}",
    });
    if (route["status"] == "generated") != complete {
        bad.push(format!(
            "{what}: the route is {} ({}), expected {}",
            route["status"],
            route["gaps"],
            if complete {
                "complete"
            } else {
                "not complete: it can reach a method that answers `Cognate\\NotTranslated`"
            }
        ));
    }
    // A provider's own expression isn't followed for its rounding.
    let rounds = matches!(reaches, Reaches::Translated) && row.names != VALUES;
    let guards = route["details"]["run_time_guards"].to_string();
    if guards.contains("round() at app/Services/Flora/") != rounds {
        bad.push(format!(
            "{what}: the route's run-time guards are {guards}, expected {}",
            if rounds {
                "the call it reaches"
            } else {
                "none"
            }
        ));
    }
    bad
}
