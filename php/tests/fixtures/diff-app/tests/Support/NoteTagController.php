<?php

namespace Tests\Support;

use App\Models\Note;
use Illuminate\Http\JsonResponse;

class NoteTagController
{
    /**
     * Retitles the note: a write `cognate-diff smoke` rolls back before its next request.
     */
    public function store(NoteTagRequest $request): JsonResponse
    {
        $data = $request->validated();
        Note::query()->whereKey($data['note_id'])->update(['title' => '['.$data['tone'].'] '.$data['label']]);

        return response()->json(['tagged' => (int) $data['note_id'], 'pinned' => (bool) ($data['pinned'] ?? false)], 201);
    }
}
