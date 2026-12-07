<?php

namespace Tests\Support;

use App\Models\Note;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

/**
 * Routes whose parameters no model binding names: the actions look them up themselves, and
 * `cognate-diff smoke` reads where from their source.
 */
class NoteLookupController
{
    public function show(string $id): JsonResponse
    {
        return response()->json(['title' => Note::findOrFail($id)->title]);
    }

    public function length(Request $request, string $title): JsonResponse
    {
        return $this->measure($request, $title);
    }

    private function measure(Request $request, string $wanted): JsonResponse
    {
        $note = Note::query()->where('title', $wanted)->firstOrFail();

        return response()->json(['length' => mb_strlen($note->title), 'accept' => $request->header('accept')]);
    }
}
