<?php

use App\Http\Controllers\NotePageController;
use Illuminate\Support\Facades\Route;

Route::get('/', fn () => ['app' => 'diff-fixture']);
Route::get('/notes/create', [NotePageController::class, 'create'])->middleware('auth');
Route::post('/notes', [NotePageController::class, 'store'])->middleware('auth');
Route::get('/notes/{note}', [NotePageController::class, 'show']);

// Redirect routes: PHP's RedirectController answers them (a relative Location, Symfony's page).
Route::redirect('/home', '/');
Route::redirect('/drafts', '/notes/create', 307);
Route::permanentRedirect('/old-notes/{note}', '/notes/{note}');
Route::redirect('/help', 'https://docs.example.com/notes?from=app');
Route::redirect('/start', 'notes/create');

// Answers only in a demo or local environment; the test changes the config first.
Route::get('/demo', function () {
    abort_unless(in_array((string) config('app.env'), ['demo', 'local'], true), 404);

    return ['demo' => true];
});

// No test reaches it: `cognate-diff smoke` fills {note} with the seeded note's key.
Route::get('/notes/{note}/raw', fn (App\Models\Note $note) => ['title' => $note->title]);

// No test reaches it either. The page binds {record} itself, through its resource (the shape of
// Filament's resource pages), so `cognate-diff smoke` fills it with the seeded note's title, the
// resource's record route key. The classes live under tests/Support: they only shape the fixture.
Route::get('/notes/{record}/card', Tests\Support\NoteCardPage::class);

// No test reaches these either. Their parameters aren't bound to a model: `cognate-diff smoke`
// fills {id} through the `Note::findOrFail($id)` the action runs, and {title} through the
// `where('title', ...)` of the method the action hands it to (tests/Support/NoteLookupController).
Route::get('/note-lookup/{id}', [Tests\Support\NoteLookupController::class, 'show']);
Route::get('/note-titles/{title}/length', [Tests\Support\NoteLookupController::class, 'length']);

// A POST no test sends, behind a form request: the validator rejects the smoke request without
// input, and the second one carries input built from its rules. Its write is rolled back before
// the next smoke request.
Route::post('/note-tags', [Tests\Support\NoteTagController::class, 'store']);

// Resolves a deferred provider's service: its config is merged then, not at boot.
Route::get('/note-exports/settings', fn () => app('note.exports'));

// 200 only when the local disk's root lies in this copy's own storage directory: a test that
// points it at storage_path('...') replays it with each target's storage path, not the recording
// copy's.
Route::get('/note-drafts/disk', function () {
    $root = rtrim((string) config('filesystems.disks.local.root'), '/');

    return response()->json(['drafts' => basename($root)], str_starts_with($root, storage_path().'/') ? 200 : 409);
});
