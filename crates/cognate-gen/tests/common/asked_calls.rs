//! Calls no fixture app has in a translated body, each in an action of its own, for the test that
//! asks every translated call whether it reads all of its arguments. A call that needs a guest, an
//! upload, a token, a queued job or a console command is in an application of its own.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::framework_routes::route;
use crate::route_middleware::copy;

const CLASS: &str = "App\\Http\\Controllers\\AskedController";

/// The applications [`write`] makes, each with the fixture it is a copy of.
pub const APPS: &[(&str, &str)] = &[
    ("asked-calls", "diff-app"),
    ("asked-doors", "diff-app"),
    ("asked-tokens", "diff-app"),
    ("asked-queue", "tx-app"),
    ("asked-command", "worker-app"),
    ("asked-cache", "cache-app"),
];

/// Methods only those applications call.
pub const NAMES: &[&str] = &[
    "attempt",
    "beforeCommit",
    "callSilent",
    "createToken",
    "dispatchSync",
    "extension",
    "file",
    "files",
    "getBasename",
    "getFilename",
    "getRelativePath",
    "hasFile",
    "isFile",
    "login",
    "logout",
    "migrate",
    "missing",
    "onConnection",
    "pull",
    "question",
    "sear",
    "start",
    "store",
];

const ENTER: &str =
    "$given = $request->validate(['email' => ['required', 'email'], 'password' => ['required']]);";
const STORE: &str = "$request->validate(['cover' => 'nullable|image|max:64']);\nif ($request->hasFile('cover')) {\n$path = $request->file('cover')->store('covers', 'local');\nreturn redirect('/covers');\n}\nreturn redirect('/');";

/// Who is let in, and the action.
fn doors() -> Vec<(&'static [&'static str], String)> {
    let attempt = |given: &str| {
        format!(
            "{ENTER}\nif (Auth::attempt({given})) {{\n$request->session()->regenerate();\nreturn redirect('/home');\n}}\nreturn redirect('/');"
        )
    };
    let guest: &[&str] = &["web", "guest"];
    vec![
        (guest, attempt("$given")),
        (guest, attempt("$given, $request->boolean('remember')")),
        (
            guest,
            "$user = User::findOrFail(1);\nAuth::login($user);\n$request->session()->regenerate();\nreturn redirect('/');".to_owned(),
        ),
        (
            &["web", "auth"],
            "Auth::logout();\n$request->session()->invalidate();\n$request->session()->regenerateToken();\nreturn redirect('/');".to_owned(),
        ),
        (&["web"], STORE.to_owned()),
    ]
}

const JOBS: &[&str] = &[
    "IssueInvoice::dispatch(1)->beforeCommit();\nreturn response()->noContent();",
    "IssueInvoice::dispatch(1)->onConnection('database');\nreturn response()->noContent();",
    "IssueInvoice::dispatchSync(1);\nreturn response()->noContent();",
];

const COMMAND: &str = r"<?php

namespace App\Console\Commands;

use Illuminate\Console\Command;
use Illuminate\Support\Facades\File;

class AskFiles extends Command
{
    protected $signature = 'asked:files';

    protected $description = 'Print the files of a directory.';

    public function handle(): int
    {
        $from = storage_path('asked');
        if (File::missing($from)) {
            $this->question('No files.');

            return self::FAILURE;
        }
        foreach (File::files($from) as $part) {
            if (! File::isFile($part->getPathname())) {
                continue;
            }
            if (File::extension($part->getPathname()) === 'tmp') {
                continue;
            }
            $this->line($part->getFilename());
            $this->line($part->getBasename());
            $this->line($part->getRelativePath());
        }
        $bar = $this->output->createProgressBar(3);
        $bar->start(2);
        $bar->finish();
        $this->callSilent('orders:summarize', ['--limit' => 3]);

        return self::SUCCESS;
    }
}
";

/// Actions behind `web` and `auth`.
const ACTIONS: &[&str] = &[
    // The user and what they may do.
    "return ['in' => Auth::check(), 'out' => Auth::guest(), 'id' => Auth::id()];",
    "return ['in' => auth()->guard('web')->check(), 'had' => Auth::hasUser()];",
    "return ['kept' => Auth::viaRemember()];",
    "return ['name' => $request->user()->name];",
    "return ['name' => $request->user('web')->name];",
    "$note = Note::findOrFail(1);\nreturn ['may' => Gate::allows('update', $note)];",
    "$note = Note::findOrFail(1);\nreturn ['not' => Gate::denies('update', $note)];",
    "$note = Note::findOrFail(1);\nGate::authorize('update', $note);\nreturn ['ok' => true];",
    "$note = Note::findOrFail(1);\nreturn ['may' => $request->user()->can('update', $note)];",
    "$note = Note::findOrFail(1);\nreturn ['not' => $request->user()->cannot('update', $note)];",
    "$note = Note::findOrFail(1);\nreturn ['not' => $request->user()->cant('update', $note)];",
    "$given = $request->validate(['email' => ['required', 'email'], 'password' => ['required']]);\nif (Auth::attempt($given)) {\n$request->session()->regenerate();\nreturn redirect('/home');\n}\nreturn redirect('/');",
    "$given = $request->validate(['email' => ['required', 'email'], 'password' => ['required']]);\nif (Auth::attempt($given, true)) {\n$request->session()->regenerate();\nreturn redirect('/home');\n}\nreturn redirect('/');",
    "$user = User::findOrFail(1);\nAuth::login($user);\n$request->session()->regenerate();\nreturn redirect('/');",
    "Auth::logout();\n$request->session()->invalidate();\n$request->session()->regenerateToken();\nreturn redirect('/');",
    "return ['same' => Hash::check('a', Hash::make('a'))];",
    // The request.
    "return ['v' => $request->input('a')];",
    "return ['v' => $request->input('a', 'b')];",
    "return ['v' => $request->query('a')];",
    "return ['v' => $request->query('a', 'b')];",
    "return ['v' => $request->post('a')];",
    "return ['v' => $request->get('a')];",
    "return ['v' => $request->has('a')];",
    "return ['v' => $request->filled('a')];",
    "return ['v' => $request->missing('a')];",
    "return ['v' => $request->boolean('a')];",
    "return ['v' => $request->boolean('a', true)];",
    "return ['v' => $request->integer('a')];",
    "return ['v' => $request->integer('a', 3)];",
    "return ['v' => $request->float('a')];",
    "return ['v' => $request->string('a')];",
    "return ['v' => (string) $request->string('a')];",
    "return ['v' => $request->date('a')];",
    "return ['v' => $request->only('a')];",
    "return ['v' => $request->only(['a', 'b'])];",
    "return ['v' => $request->except('a')];",
    "return ['v' => $request->all()];",
    "return ['v' => $request->ip()];",
    "return ['v' => $request->method()];",
    "return ['v' => $request->isMethod('GET')];",
    "return ['v' => $request->path()];",
    "return ['v' => $request->url()];",
    "return ['v' => $request->fullUrl()];",
    "return ['v' => $request->header('X-A')];",
    "return ['v' => $request->header('X-A', 'b')];",
    "return ['v' => $request->bearerToken()];",
    "return ['v' => $request->cookie('a')];",
    "return ['v' => $request->hasSession()];",
    "return ['v' => $request->attributes->has('a')];",
    "return ['v' => $request->expectsJson()];",
    "return ['v' => $request->wantsJson()];",
    "return ['v' => $request->userAgent()];",
    "return ['v' => $request->getPreferredLanguage(['en', 'tr'])];",
    "return ['v' => request('a')];",
    "return ['v' => request()->input('a')];",
    "$v = $request->safe()->only(['a']);\nreturn ['v' => $v];",
    // The session.
    "return ['v' => $request->session()->get('a')];",
    "return ['v' => $request->session()->get('a', 'b')];",
    "return ['v' => $request->session()->has('a')];",
    "return ['v' => $request->session()->pull('a')];",
    "$request->session()->pull('a');\nreturn redirect('/');",
    "$request->session()->migrate();\nreturn redirect('/');",
    "$request->session()->migrate(true);\nreturn redirect('/');",
    "return ['v' => $request->session()->pull('a', 'b')];",
    "$request->session()->put('a', 'b');\nreturn redirect('/');",
    "$request->session()->put(['a' => 'b']);\nreturn redirect('/');",
    "$request->session()->flash('a', 'b');\nreturn redirect('/');",
    "$request->session()->forget('a');\nreturn redirect('/');",
    "$request->session()->remove('a');\nreturn redirect('/');",
    "$request->session()->push('a', 'b');\nreturn redirect('/');",
    "$request->session()->flush();\nreturn redirect('/');",
    "Session::put('a', 'b');\nreturn redirect('/');",
    "return ['v' => Session::get('a')];",
    "return ['v' => Session::has('a')];",
    // The locale.
    "return ['v' => App::getLocale(), 'w' => app()->getLocale()];",
    "return ['v' => App::currentLocale()];",
    "return ['v' => App::isLocale('en')];",
    "App::setLocale('tr');\nreturn ['v' => app()->getLocale()];",
    // Queries.
    "return Note::query()->oldest()->get();",
    "return Note::query()->oldest('id')->get();",
    "return Note::query()->latest()->get();",
    "return Note::query()->latest('id')->get();",
    "return Note::query()->orderBy('id', 'desc')->get();",
    "return Note::query()->orderByDesc('id')->first();",
    "return Note::query()->limit(2)->get();",
    "return Note::query()->take(2)->get();",
    "return Note::query()->skip(1)->take(2)->get();",
    "return Note::query()->get(['id', 'title']);",
    "return Note::query()->first(['id', 'title']);",
    "return Note::query()->where('title', 'a')->firstOrFail();",
    "return Note::query()->where('id', '>', 1)->get();",
    "return Note::query()->where('title', 'a')->orWhere('title', 'b')->get();",
    "return Note::query()->whereIn('id', [1, 2])->get();",
    "return Note::query()->whereNotIn('id', [1, 2])->get();",
    "return Note::query()->whereNull('body')->get();",
    "return Note::query()->whereNotNull('body')->get();",
    "return Note::query()->whereKey(1)->get();",
    "return Note::query()->whereBetween('id', [1, 2])->get();",
    "return Note::query()->with('attachments')->get();",
    "return Note::query()->with(['attachments'])->get();",
    "return Note::query()->with('attachments', 'user')->get();",
    "return Note::query()->withCount('attachments')->get();",
    "return ['n' => Note::query()->count()];",
    "return ['n' => Note::query()->exists()];",
    "return ['n' => Note::query()->doesntExist()];",
    "return ['n' => Note::query()->value('title')];",
    "return ['n' => Note::query()->max('id')];",
    "return ['n' => Note::query()->sum('id')];",
    "return Note::query()->pluck('title');",
    "return Note::query()->pluck('title', 'id');",
    "return Note::query()->paginate(2);",
    "return Note::query()->simplePaginate(2);",
    "return Note::query()->find(1);",
    "return Note::query()->findOrFail(1);",
    "return Note::find(1);",
    "return Note::findOrFail(1);",
    "return Note::all();",
    "return Note::where('title', 'a')->first();",
    "return Note::with('attachments')->first();",
    "return ['n' => Note::count()];",
    "$names = [];\nforeach (Note::query()->cursor() as $note) {\n$names[] = $note->title;\n}\nreturn $names;",
    "$names = [];\nforeach (Note::query()->lazy() as $note) {\n$names[] = $note->title;\n}\nreturn $names;",
    "return DB::transaction(function () {\n$note = Note::query()->lock()->findOrFail(1);\nreturn ['v' => $note->title];\n});",
    "return DB::transaction(function () {\n$note = Note::query()->lockForUpdate()->findOrFail(1);\nreturn ['v' => $note->title];\n});",
    "return DB::transaction(function () {\n$note = Note::query()->sharedLock()->findOrFail(1);\nreturn ['v' => $note->title];\n});",
    // A model.
    "$note = Note::findOrFail(1);\nreturn ['v' => $note->getKey()];",
    "$note = Note::findOrFail(1);\nreturn ['v' => $note->getAttribute('title')];",
    "$note = Note::findOrFail(1);\nreturn $note->only(['id', 'title']);",
    "$note = Note::findOrFail(1);\nreturn $note->only('id', 'title');",
    "$note = Note::findOrFail(1);\nreturn $note->toArray();",
    "$note = Note::findOrFail(1);\nreturn $note->makeHidden('title');",
    "$note = Note::findOrFail(1);\nreturn $note->makeVisible('title');",
    "$note = Note::findOrFail(1);\nreturn $note->fresh();",
    "$note = Note::findOrFail(1);\n$note->refresh();\nreturn $note;",
    "$note = Note::findOrFail(1);\n$note->load('attachments');\nreturn $note;",
    "$note = Note::findOrFail(1);\n$note->load('attachments', 'user');\nreturn $note;",
    "$note = Note::findOrFail(1);\n$note->load(['attachments']);\nreturn $note;",
    "$note = Note::findOrFail(1);\n$note->loadMissing('attachments');\nreturn $note;",
    "$note = Note::findOrFail(1);\nreturn $note->load('attachments');",
    "$note = Note::findOrFail(1);\nreturn $note->attachments()->get();",
    "$note = Note::findOrFail(1);\nreturn $note->attachments()->first();",
    "$note = Note::findOrFail(1);\nreturn $note->attachments()->orderBy('id')->get(['id', 'name']);",
    "$note = Note::findOrFail(1);\n$note->update(['title' => 'b']);\nreturn ['ok' => true];",
    "$note = Note::findOrFail(1);\n$note->fill(['title' => 'b']);\n$note->save();\nreturn ['ok' => true];",
    "$note = Note::findOrFail(1);\n$note->forceFill(['title' => 'b'])->save();\nreturn ['ok' => true];",
    "$note = Note::findOrFail(1);\n$note->increment('user_id');\nreturn ['ok' => true];",
    "$note = Note::findOrFail(1);\n$note->increment('user_id', 2);\nreturn ['ok' => true];",
    "$note = Note::findOrFail(1);\n$note->decrement('user_id', 2);\nreturn ['ok' => true];",
    "$note = Note::findOrFail(1);\n$note->touch();\nreturn ['ok' => true];",
    "$note = Note::findOrFail(1);\n$note->delete();\nreturn response()->noContent();",
    "$note = Note::create(['title' => 'a']);\nreturn response()->json($note, 201);",
    "$note = Note::firstOrCreate(['title' => 'a'], ['body' => 'b']);\nreturn ['v' => $note->title];",
    "$note = Note::updateOrCreate(['title' => 'a'], ['body' => 'b']);\nreturn ['v' => $note->title];",
    "$n = Note::query()->where('title', 'a')->update(['title' => 'b']);\nreturn ['n' => $n];",
    "$n = Note::query()->where('title', 'a')->delete();\nreturn ['n' => $n];",
    // Collections.
    "return ['v' => Note::query()->get()->map(fn (Note $n) => $n->title)->values()];",
    "return ['v' => Note::query()->get()->filter(fn (Note $n) => $n->id > 1)->values()];",
    "return ['v' => Note::query()->get()->pluck('title')];",
    "return ['v' => Note::query()->get()->pluck('title', 'id')];",
    "return ['v' => Note::query()->get()->first()];",
    "return ['v' => Note::query()->get()->take(1)];",
    "return ['v' => Note::query()->get()->count()];",
    "return ['v' => Note::query()->get()->isEmpty()];",
    "return ['v' => Note::query()->get()->isNotEmpty()];",
    "return ['v' => Note::query()->get()->groupBy('user_id')];",
    "return ['v' => Note::query()->get()->sortBy('title')->values()];",
    "return ['v' => Note::query()->get()->sum('id')];",
    "return ['v' => Note::query()->get()->contains('title', 'a')];",
    // Times.
    "$note = Note::findOrFail(1);\nreturn ['v' => $note->created_at->toDateString()];",
    "$note = Note::findOrFail(1);\nreturn ['v' => $note->created_at->toDateTimeString()];",
    "$note = Note::findOrFail(1);\nreturn ['v' => $note->created_at->toIso8601String()];",
    "$note = Note::findOrFail(1);\nreturn ['v' => $note->created_at->toAtomString()];",
    "$note = Note::findOrFail(1);\nreturn ['v' => $note->created_at->format('Y-m-d')];",
    "$note = Note::findOrFail(1);\nreturn ['v' => $note->created_at->isPast()];",
    "$note = Note::findOrFail(1);\nreturn ['v' => $note->created_at->isFuture()];",
    "return ['v' => now()->toDateString()];",
    "return ['v' => now()->addDays(2)->toDateString()];",
    "return ['v' => now()->subDays(2)->toDateString()];",
    "return ['v' => now()->addMinutes(2)->toIso8601String()];",
    "return ['v' => now()->subMinutes(2)->toIso8601String()];",
    "return ['v' => now()->subSeconds(2)->toIso8601String()];",
    "return ['v' => now()->startOfDay()->toIso8601String()];",
    "return ['v' => now()->diffInDays(now()->addDays(2))];",
    // The cache.
    "return ['v' => Cache::get('a')];",
    "return ['v' => Cache::get('a', 'b')];",
    "return ['v' => Cache::has('a')];",
    "return ['v' => Cache::pull('a')];",
    "Cache::put('a', 'b');\nreturn ['ok' => true];",
    "Cache::put('a', 'b', 60);\nreturn ['ok' => true];",
    "Cache::add('a', 'b', 60);\nreturn ['ok' => true];",
    "Cache::forever('a', 'b');\nreturn ['ok' => true];",
    "Cache::forget('a');\nreturn ['ok' => true];",
    "Cache::increment('a');\nreturn ['ok' => true];",
    "Cache::increment('a', 2);\nreturn ['ok' => true];",
    "Cache::decrement('a', 2);\nreturn ['ok' => true];",
    "return ['v' => Cache::remember('a', 60, fn () => 'b')];",
    "return ['v' => Cache::rememberForever('a', fn () => 'b')];",
    "return ['v' => Cache::sear('a', fn () => 'b')];",
    "return ['v' => Cache::store('array')->get('a')];",
    // Text and arrays.
    "return ['v' => Str::random()];",
    "return ['v' => Str::random(8)];",
    "return ['v' => (string) Str::uuid()];",
    "return ['v' => (string) Str::ulid()];",
    "return ['v' => Str::slug('A b')];",
    "return ['v' => Str::lower('A')];",
    "return ['v' => Str::upper('a')];",
    "return ['v' => Str::limit('abc', 2)];",
    "return ['v' => Str::startsWith('abc', 'a')];",
    "return ['v' => Str::contains('abc', 'a')];",
    "return ['v' => Str::title('abc')];",
    "return ['v' => Str::snake('aB')];",
    "return ['v' => Str::camel('a_b')];",
    "return ['v' => Str::studly('a_b')];",
    "$a = ['a' => 1, 'b' => 2];\nreturn ['v' => Arr::get($a, 'a')];",
    "$a = ['a' => 1, 'b' => 2];\nreturn ['v' => Arr::only($a, ['a'])];",
    "$a = ['a' => 1, 'b' => 2];\nreturn ['v' => Arr::except($a, ['a'])];",
    "$a = ['a' => 1, 'b' => 2];\nreturn ['v' => Arr::has($a, 'a')];",
    // Answers.
    "return response()->json(['a' => 1]);",
    "return response()->json(['a' => 1], 202);",
    "return response()->json(['a' => 1], 202, ['X-A' => 'b']);",
    "return response()->json(['a' => 1])->header('X-A', 'b');",
    "return response()->json(['a' => 1])->setStatusCode(202);",
    "return response()->json(['a' => 1])->withHeaders(['X-A' => 'b']);",
    "return response()->noContent();",
    "return response()->noContent(202);",
    "return response()->make('a', 202);",
    "return response()->view('asked', ['a' => 1]);",
    "return response()->view('asked', ['a' => 1], 202);",
    "return response()->download(storage_path('a.txt'));",
    "return response()->file(storage_path('a.txt'));",
    "return response('a', 202)->header('X-A', 'b');",
    "return view('asked', ['a' => 1]);",
    "return view('asked')->with('a', 1);",
    "return redirect()->to('/a');",
    "return redirect()->to('/a', 303);",
    "return redirect()->away('https://a.test');",
    "return redirect()->route('asked.0');",
    "return redirect()->back();",
    "return redirect()->intended('/a');",
    "return redirect('/a')->with('a', 'b');",
    "return redirect('/a')->with(['a' => 'b']);",
    "return redirect('/a')->withErrors(['a' => 'b']);",
    "return redirect('/a')->withInput();",
    "return back()->onlyInput('a');",
    // Another server.
    "$got = Http::get('https://a.test/a');\nreturn ['v' => $got->json()];",
    "$got = Http::get('https://a.test/a', ['b' => 'c']);\nreturn ['v' => $got->json('b')];",
    "$got = Http::asJson()->acceptJson()->post('https://a.test/a', ['b' => 'c']);\nreturn ['v' => $got->status()];",
    "$got = Http::asForm()->post('https://a.test/a', ['b' => 'c']);\nreturn ['v' => $got->successful()];",
    "$got = Http::withToken('a')->timeout(3)->put('https://a.test/a', ['b' => 'c']);\nreturn ['v' => $got->ok()];",
    "$got = Http::withHeaders(['X-A' => 'b'])->patch('https://a.test/a', ['b' => 'c']);\nreturn ['v' => $got->failed()];",
    "$got = Http::withBody('a', 'text/plain')->post('https://a.test/a');\nreturn ['v' => $got->serverError()];",
    "$got = Http::retry(2, 100)->delete('https://a.test/a');\nreturn ['v' => $got->clientError()];",
    "$got = Http::head('https://a.test/a');\nreturn ['v' => $got->header('X-A')];",
    "$got = Http::get('https://a.test/a');\nreturn ['v' => $got->body()];",
    // Jobs and the log.
    "AskedJob::dispatch(1);\nreturn ['ok' => true];",
    "AskedJob::dispatch(1)->onQueue('a')->onConnection('database');\nreturn ['ok' => true];",
    "AskedJob::dispatch(1)->delay(5);\nreturn ['ok' => true];",
    "AskedJob::dispatch(1)->beforeCommit();\nreturn ['ok' => true];",
    "AskedJob::dispatch(1)->afterCommit();\nreturn ['ok' => true];",
    "AskedJob::dispatchSync(1);\nreturn ['ok' => true];",
    "AskedJob::dispatchIf(true, 1);\nreturn ['ok' => true];",
    "Bus::dispatch(new AskedJob(1));\nreturn ['ok' => true];",
    "Log::info('a');\nreturn ['ok' => true];",
    "Log::info('a', ['b' => 'c']);\nreturn ['ok' => true];",
    "Log::warning('a');\nreturn ['ok' => true];",
    "Log::error('a');\nreturn ['ok' => true];",
];

const FILES: &[(&str, &str)] = &[
    (
        "app/Policies/NotePolicy.php",
        "<?php\n\nnamespace App\\Policies;\n\nuse App\\Models\\Note;\nuse App\\Models\\User;\n\nclass NotePolicy\n{\n    public function update(User $user, Note $note): bool\n    {\n        return $user->id === $note->user_id;\n    }\n}\n",
    ),
    (
        "app/Jobs/AskedJob.php",
        "<?php\n\nnamespace App\\Jobs;\n\nuse App\\Models\\Note;\nuse Illuminate\\Contracts\\Queue\\ShouldQueue;\nuse Illuminate\\Foundation\\Queue\\Queueable;\n\nclass AskedJob implements ShouldQueue\n{\n    use Queueable;\n\n    public function __construct(public int $id)\n    {\n    }\n\n    public function handle(): void\n    {\n        Note::query()->whereKey($this->id)->update(['title' => 'asked']);\n    }\n}\n",
    ),
    ("resources/views/asked.blade.php", "a page\n"),
];

/// Writes application `name` of [`APPS`], a copy of `app`, to `dir`: the app, its facts and its
/// schema.
pub fn write(
    name: &str,
    app: &Path,
    facts: &Path,
    schema: &Path,
    dir: &Path,
) -> (PathBuf, PathBuf, PathBuf) {
    if name == "asked-tokens" {
        return crate::api_tokens::write(app, facts, schema, dir);
    }
    let to = dir.join("app");
    copy(app, &to);
    let write = |path: &str, text: &str| {
        let path = to.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let behind: &[&str] = &["web", "auth"];
    let actions: Vec<(&[&str], String)> = match name {
        "asked-calls" => {
            for (path, text) in FILES {
                write(path, text);
            }
            let all = ACTIONS.iter().map(|body| (behind, (*body).to_owned()));
            all.collect()
        }
        "asked-doors" => doors(),
        "asked-queue" => {
            let all = JOBS.iter().map(|body| (&["api"][..], (*body).to_owned()));
            all.collect()
        }
        "asked-command" => {
            write("app/Console/Commands/AskFiles.php", COMMAND);
            Vec::new()
        }
        "asked-cache" => {
            let model = std::fs::read_to_string(to.join("app/Models/Galley.php")).unwrap();
            assert!(model.contains("Cache::rememberForever("));
            let model = model.replace("Cache::rememberForever(", "Cache::sear(");
            write("app/Models/Galley.php", &model);
            Vec::new()
        }
        other => panic!("{other}"),
    };
    let mut facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
    let mut code = "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Jobs\\AskedJob;\nuse App\\Jobs\\IssueInvoice;\nuse App\\Models\\Note;\nuse App\\Models\\User;\nuse Illuminate\\Http\\Request;\nuse Illuminate\\Support\\Arr;\nuse Illuminate\\Support\\Facades\\App;\nuse Illuminate\\Support\\Facades\\Auth;\nuse Illuminate\\Support\\Facades\\Bus;\nuse Illuminate\\Support\\Facades\\Cache;\nuse Illuminate\\Support\\Facades\\DB;\nuse Illuminate\\Support\\Facades\\Gate;\nuse Illuminate\\Support\\Facades\\Hash;\nuse Illuminate\\Support\\Facades\\Http;\nuse Illuminate\\Support\\Facades\\Log;\nuse Illuminate\\Support\\Facades\\Session;\nuse Illuminate\\Support\\Str;\n\nclass AskedController extends Controller\n{\n".to_owned();
    for (n, (middleware, body)) in actions.iter().enumerate() {
        code.push_str(&format!(
            "    public function a{n}(Request $request)\n    {{\n{body}\n    }}\n\n"
        ));
        let mut one = route(
            &format!("asked/{n}"),
            &format!("{CLASS}@a{n}"),
            middleware,
            json!([]),
        );
        one["method"] = json!("POST");
        one["name"] = json!(format!("asked.{n}"));
        routes.push(one);
    }
    code.push_str("}\n");
    if name == "asked-queue" {
        code = code.replace(" extends Controller", "");
    }
    if !actions.is_empty() {
        write("app/Http/Controllers/AskedController.php", &code);
    }
    let file = dir.join("php-facts.json");
    std::fs::write(&file, facts.to_string()).unwrap();
    (to, file, schema.to_owned())
}
