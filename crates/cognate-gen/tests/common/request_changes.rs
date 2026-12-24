//! Exercise the same handler bodies on both targets without changing the recorded routes.

use std::path::Path;

use cognate_gen::Generated;
use cognate_gen::report::Status;
use serde_json::{Value, json};

use crate::framework_routes::route;
use crate::route_middleware::copy;

const CLASS: &str = "App\\Http\\Controllers\\ParcelController";

const SOURCE: &str = r#"<?php
namespace App\Http\Controllers;

use App\Http\Requests\ParcelRequest;
use App\Models\Trashlet;
use Illuminate\Http\Request;

class ParcelController
{
    public function mergeValues(Request $request)
    {
        $before = $request->input('code');
        $request->merge(['code' => 'new', 'copy' => $request->input('code'), 'empty' => '', 'flag' => false]);
        $request->merge(['code' => ' final ', 'n' => 7, 'nullable' => null]);
        $valid = $request->validate(['code' => 'required|string', 'n' => 'required|integer', 'flag' => 'boolean']);

        return response()->json([
            $before, $request->input('code'), $request->query('code'), $request->all(), $valid,
            $request->code, $request->copy, $request->query('copy'), $request->filled('empty'),
            $request->filled('flag'), $request->boolean('flag'), $request->integer('n'), $request->integer('nullable', 9),
        ]);
    }

    public function afterMerge(ParcelRequest $form)
    {
        $form->merge(['name' => 'x']);

        return response()->json(['name' => $form->name, 'validated' => $form->validated('name')]);
    }

    public function nested(Request $request)
    {
        $request->merge(['address.city' => 'Paris']);

        return $request->all();
    }

    public function insertOnce()
    {
        $row = Trashlet::firstOrCreate(['code' => 'x'], ['holdlet_id' => 2]);

        return ['id' => $row->id, 'created' => $row->wasRecentlyCreated];
    }

    public function updateOnce()
    {
        $row = Trashlet::updateOrCreate(['code' => 'x'], ['holdlet_id' => 3]);

        return ['id' => $row->id, 'created' => $row->wasRecentlyCreated];
    }

    public function filtered()
    {
        return ['id' => Trashlet::where('code', 'z')->firstOrCreate(['code' => 'x'])->id];
    }

    public function checkUnique(Request $request)
    {
        $valid = $request->validate(['code' => 'required|unique:trashlets,code']);

        return response()->json($valid);
    }
}
"#;

const FORM: &str = r#"<?php
namespace App\Http\Requests;

use Illuminate\Foundation\Http\FormRequest;

class ParcelRequest extends FormRequest
{
    public function authorize(): bool
    {
        return true;
    }

    protected function prepareForValidation(): void
    {
        $this->merge(['name' => 'prepared']);
    }

    public function rules(): array
    {
        return ['name' => ['required', 'string', 'max:9']];
    }
}
"#;

pub fn check(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path) -> Generated {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("app");
    copy(app, &to);
    std::fs::create_dir_all(to.join("app/Http/Requests")).unwrap();
    std::fs::write(to.join("app/Http/Requests/ParcelRequest.php"), FORM).unwrap();
    std::fs::write(to.join("app/Http/Controllers/ParcelController.php"), SOURCE).unwrap();
    let mut facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    let cases = [
        ("mergeValues", true),
        ("afterMerge", true),
        ("nested", false),
        ("insertOnce", true),
        ("updateOnce", true),
        ("filtered", false),
        ("checkUnique", true),
    ];
    let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
    for (action, _) in cases {
        let mut probe = route(
            &format!("parcels/{action}"),
            &format!("{CLASS}@{action}"),
            &["api"],
            json!([]),
        );
        probe["method"] = json!(if matches!(action, "mergeValues" | "afterMerge") {
            "GET|HEAD|POST"
        } else {
            "GET|HEAD"
        });
        probe["order"] = json!(routes.len() + 1);
        routes.push(probe);
    }
    let file = dir.path().join("php-facts.json");
    std::fs::write(&file, facts.to_string()).unwrap();
    let got = generate(&to, &file);
    for (action, translated) in cases {
        let id = format!("handler:{CLASS}@{action}");
        let unit = got
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .unwrap_or_else(|| panic!("no {id}"));
        assert_eq!(
            unit.status == Status::Generated,
            translated,
            "{id}: {:?}",
            unit.gaps
        );
        if !translated {
            assert!(!unit.gaps.is_empty(), "{id}");
        }
    }
    got
}
