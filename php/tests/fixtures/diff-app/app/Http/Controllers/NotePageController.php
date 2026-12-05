<?php

namespace App\Http\Controllers;

use App\Models\Note;
use Illuminate\Contracts\View\View;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Str;

class NotePageController extends Controller
{
    public function create(): View
    {
        return view('notes.create');
    }

    public function store(Request $request): RedirectResponse
    {
        $data = $request->validate(['title' => 'required|string|max:100', 'body' => 'nullable|string']);
        $note = NoteController::create($request->user(), $data);

        return redirect('/notes/'.$note->id);
    }

    public function show(Note $note): View
    {
        return view('notes.show', ['note' => $note, 'nonce' => Str::random(16)]);
    }
}
