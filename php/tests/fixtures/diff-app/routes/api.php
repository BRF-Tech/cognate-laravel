<?php

use App\Http\Controllers\NoteController;
use Illuminate\Support\Facades\Route;

Route::get('/notes', [NoteController::class, 'index']);
Route::get('/notes/{note}', [NoteController::class, 'show']);
// An outgoing HTTP client call: the test fakes it, the replay answers it from the recording.
Route::post('/notes/{note}/preview', [NoteController::class, 'preview']);
Route::middleware('auth')->group(function (): void {
    Route::post('/notes', [NoteController::class, 'store']);
    Route::patch('/notes/{note}', [NoteController::class, 'update']);
    Route::delete('/notes/{note}', [NoteController::class, 'destroy']);
    Route::post('/notes/{note}/attachments', [NoteController::class, 'attach']);
});
Route::redirect('/v1/notes/{note}', '/api/notes/{note}');

// A PUT no test sends, validated inline: `cognate-diff smoke` sends it without input, then with a
// JSON body built from the rules the validator rejected it with (`exists` reads the seeded user).
Route::put('/notes/{note}/title', function (Illuminate\Http\Request $request, App\Models\Note $note) {
    $data = $request->validate([
        'title' => 'required|string|min:3|max:60',
        'author_id' => 'required|exists:users,id',
    ]);
    $note->update(['title' => $data['title'], 'user_id' => $data['author_id']]);

    return ['title' => $note->title, 'user_id' => $note->user_id];
});
