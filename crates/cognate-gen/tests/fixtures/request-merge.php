<?php

declare(strict_types=1);

// Run from a bootstrapped Laravel project. All rows live in a fresh in-memory database.
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\SoftDeletes;
use Illuminate\Foundation\Http\FormRequest;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Validator;

require getcwd().'/vendor/autoload.php';
$app = require getcwd().'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

final class Parcel extends Model
{
    use SoftDeletes;

    public $timestamps = false;
    protected $fillable = ['code', 'label'];
}

$out = [];
foreach (['GET', 'POST', 'JSON'] as $kind) {
    $json = $kind === 'JSON';
    $request = Request::create('/?code=query&other=keep', $json ? 'POST' : $kind,
        $kind === 'POST' ? ['code' => 'body'] : [], [], [],
        $json ? ['CONTENT_TYPE' => 'application/json'] : [], $json ? '{"code":"body"}' : null);
    $before = $request->input('code');
    $request->merge(['code' => 'new', 'copy' => $request->input('code'), 'empty' => '', 'flag' => false]);
    $request->merge(['code' => ' final ', 'n' => 7, 'nullable' => null]);
    $out[$kind] = [$before, $request->input('code'), $request->query('code'), $request->all(),
        $request->validate(['code' => 'required|string', 'n' => 'required|integer', 'flag' => 'boolean']),
        $request->code, $request->copy, $request->query('copy'), $request->filled('empty'),
        $request->filled('flag'), $request->boolean('flag'), $request->integer('n'), $request->integer('nullable', 9),
    ];
}

// Changing a field after validation does not change the validator's snapshot.
final class ParcelRequest extends FormRequest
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

$form = ParcelRequest::create('/', 'POST', ['name' => 'original']);
$form->setContainer($app);
$form->setRedirector($app->make(Illuminate\Routing\Redirector::class));
$form->validateResolved();
$form->merge(['name' => 'x']);
$out['afterMerge'] = ['name' => $form->name, 'validated' => $form->validated('name')];

config(['database.default' => 'probe', 'database.connections.probe' => ['driver' => 'sqlite', 'database' => ':memory:']]);
foreach (['firstOrCreate', 'updateOrCreate'] as $method) {
    DB::purge('probe');
    DB::statement('create table parcels (id integer primary key, code text, label text, deleted_at datetime)');
    DB::table('parcels')->insert(['id' => 1, 'code' => 'x', 'label' => 'gone', 'deleted_at' => '2020-02-01 10:00:00']);
    $unique = Validator::make(['code' => 'x'], ['code' => 'unique:parcels,code'])->passes();
    $calls = [];
    foreach (['insert', 'update'] as $label) {
        $p = Parcel::$method(['code' => 'x'], ['label' => $label]);
        $calls[] = [$p->id, $p->wasRecentlyCreated, $p->label];
    }
    $out[$method] = [$unique, $calls, Parcel::withTrashed()->orderBy('id')->pluck('label')->all()];
}
echo json_encode($out, JSON_PRETTY_PRINT | JSON_THROW_ON_ERROR)."\n";
