//! A handler that takes a form request: translated as the `authorize()` and `validate()` it is, and
//! named in the report where the class does more than that.

use std::path::Path;

use cognate_gen::Generated;
use cognate_gen::report::Status;
use serde_json::{Value, json};

use crate::framework_routes::route;
use crate::route_middleware::copy;

const CLASS: &str = "App\\Http\\Controllers\\MooringController";
const RULES: &str = "public function rules(): array\n{\nreturn ['name' => ['required', 'string', 'max:9'], 'length' => ['nullable', 'integer']];\n}";
const ALL: &str = "return response()->json($form->validated());";

/// What it is, the class's body, the handler's body, and what the report says of one that isn't
/// translated.
type Case = (&'static str, String, &'static str, Option<&'static str>);

fn cases() -> Vec<Case> {
    let with = |more: &str| format!("{RULES}\n{more}");
    let authorize = |value: &str| {
        with(&format!(
            "public function authorize(): bool\n{{\nreturn {value};\n}}"
        ))
    };
    vec![
        ("the rules alone", with(""), ALL, None),
        ("everybody may", authorize("true"), ALL, None),
        ("nobody may", authorize("false"), ALL, None),
        (
            "whoever sends the key",
            authorize("$this->input('key') === 'harbour'"),
            ALL,
            None,
        ),
        (
            "its own messages and names",
            with(
                "public function messages(): array\n{\nreturn ['name.required' => 'Name it.'];\n}\npublic function attributes(): array\n{\nreturn ['length' => 'the length'];\n}",
            ),
            ALL,
            None,
        ),
        (
            "some of the fields",
            with(""),
            "return response()->json(['a' => $form->safe()->only(['name']), 'b' => $form->safe()->except('name'), 'c' => $form->validated('name'), 'd' => $form->input('extra')]);",
            None,
        ),
        (
            "nothing of it",
            with(""),
            "return response()->json(['ok' => true]);",
            None,
        ),
        (
            "a change before the validation",
            with("protected function prepareForValidation(): void\n{\n$this->merge(['name' => 'x']);\n}"),
            ALL,
            None,
        ),
        (
            "a change before validation other than a merge",
            with("protected function prepareForValidation(): void\n{\n$this->replace(['name' => 'x']);\n}"),
            ALL,
            Some("prepareForValidation() does more than merge input"),
        ),
        (
            "a check after the rules",
            with("public function after(): array\n{\nreturn [];\n}"),
            ALL,
            Some("has the method `after()`"),
        ),
        (
            "its own answer to a refusal",
            with("protected $redirect = '/dock';"),
            ALL,
            Some("sets the property `$redirect`"),
        ),
        (
            "rules put together",
            "public function rules(): array\n{\n$rules = ['name' => ['required']];\nreturn $rules;\n}"
                .to_owned(),
            ALL,
            Some("isn't one `return` of an array"),
        ),
        (
            "a decision in steps",
            with("public function authorize(): bool\n{\nif ($this->input('key')) {\nreturn true;\n}\nreturn false;\n}"),
            ALL,
            Some("isn't one `return` of a condition"),
        ),
        (
            "a field no rule names",
            with(""),
            "return response()->json(['kind' => $form->validated('kind')]);",
            Some("which no rule names"),
        ),
        (
            "fields as properties",
            with(""),
            "return response()->json(['a' => $form->name, 'b' => $form['length']]);",
            None,
        ),
        (
            "a property no rule names",
            with(""),
            "return response()->json(['kind' => $form->kind, 'of' => $form['of']]);",
            None,
        ),
        (
            "a file as a property",
            "public function rules(): array\n{\nreturn ['kind' => ['nullable', 'image']];\n}".to_owned(),
            "return response()->json(['kind' => $form->kind]);",
            None,
        ),
        (
            "defaults of another type than text",
            with(""),
            "return response()->json(['a' => $form->input('a') ?? 5, 'b' => $form->input('b') ?? false, 'c' => $form->input('c') ?: ['z'], 'd' => $form->input('d') ?: null, 'e' => $form->input('e') ?? $form->input('f')]);",
            None,
        ),
        (
            "a property after the input changed",
            with(""),
            "$form->merge(['name' => 'x']);\nreturn response()->json(['a' => $form->name]);",
            None,
        ),
        (
            "a property after a nested merge",
            with(""),
            "$form->merge(['name.first' => 'x']);\nreturn response()->json(['a' => $form->name]);",
            Some("merge() with a repeated, nested or numeric key"),
        ),
    ]
}

/// `generate` takes the app and its php-facts.
pub fn check(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path) {
    let facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    for (what, class, body, why) in cases() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("app");
        copy(app, &to);
        std::fs::create_dir_all(to.join("app/Http/Requests")).unwrap();
        std::fs::write(
            to.join("app/Http/Requests/MooringRequest.php"),
            format!(
                "<?php\n\nnamespace App\\Http\\Requests;\n\nuse Illuminate\\Foundation\\Http\\FormRequest;\n\nclass MooringRequest extends FormRequest\n{{\n{class}\n}}\n"
            ),
        )
        .unwrap();
        std::fs::write(
            to.join("app/Http/Controllers/MooringController.php"),
            format!(
                "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Http\\Requests\\MooringRequest;\n\nclass MooringController extends Controller\n{{\n    public function store(MooringRequest $form)\n    {{\n{body}\n    }}\n}}\n"
            ),
        )
        .unwrap();
        let mut facts = facts.clone();
        let mut store = route("moorings", &format!("{CLASS}@store"), &["api"], json!([]));
        store["method"] = json!("POST");
        facts["laravel"]["routes"]
            .as_array_mut()
            .unwrap()
            .push(store);
        let facts_file = dir.path().join("php-facts.json");
        std::fs::write(&facts_file, facts.to_string()).unwrap();
        let got = generate(&to, &facts_file);

        let id = format!("handler:{CLASS}@store");
        let unit = got
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .unwrap_or_else(|| panic!("{what}: no {id}"));
        match why {
            None => assert_eq!(unit.status, Status::Generated, "{what}: {:?}", unit.gaps),
            Some(why) => {
                assert_ne!(unit.status, Status::Generated, "{what}");
                assert!(
                    unit.gaps
                        .iter()
                        .any(|g| g.construct.contains(why) || g.evidence.contains(why)),
                    "{what}: {:?}",
                    unit.gaps
                );
            }
        }
    }
}
