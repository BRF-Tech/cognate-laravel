<?php

namespace App\Http\Controllers;

use App\Models\Note;
use App\Models\User;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Http\Response;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;

class NoteController extends Controller
{
    public function index(): JsonResponse
    {
        return response()->json([
            'data' => Note::query()->orderBy('id')->get(['id', 'title', 'created_at']),
            // Differs on every call: the noise baseline must filter it.
            'request_id' => (string) Str::uuid(),
        ]);
    }

    public function show(Note $note): JsonResponse
    {
        return response()->json([
            'data' => $note->load('attachments'),
            'request_id' => (string) Str::uuid(),
        ]);
    }

    /**
     * Sends the note to a renderer with Laravel's HTTP client. The test fakes it; a replay
     * answers it from the recording, and refuses any other call (StrayRequestException).
     */
    public function preview(Note $note): JsonResponse
    {
        $response = Http::withHeaders(['X-Note' => (string) $note->id])
            ->post('https://preview.test/notes', ['title' => $note->title]);

        return response()->json(['status' => $response->status(), 'body' => $response->body()]);
    }

    public function store(Request $request): JsonResponse
    {
        $data = $request->validate(['title' => 'required|string|max:100', 'body' => 'nullable|string']);
        $note = self::create($request->user(), $data);

        return response()
            ->json(['data' => $note, 'activity' => $note->activities()->first()], 201)
            ->header('Location', url('/api/notes/'.$note->id));
    }

    public function update(Request $request, Note $note): JsonResponse
    {
        $data = $request->validate(['title' => 'required|string|max:100']);
        $note->update(['title' => trim($data['title'])]);
        $note->activities()->create(['description' => 'updated']);

        return response()->json(['data' => $note]);
    }

    public function destroy(Note $note): Response
    {
        $note->activities()->delete();
        $note->delete();

        return response()->noContent();
    }

    public function attach(Request $request, Note $note): JsonResponse
    {
        $request->validate(['file' => 'required|file|max:1024']);
        $file = $request->file('file');
        $attachment = $note->attachments()->create([
            'name' => $file->getClientOriginalName(),
            'size' => $file->getSize(),
            'sha256' => hash_file('sha256', $file->getRealPath()),
            // A random file name: the noise baseline must filter the column.
            'path' => $file->store('attachments'),
        ]);

        return response()->json(['data' => $attachment], 201);
    }

    /**
     * @param array{title: string, body?: string|null} $data
     */
    public static function create(User $user, array $data): Note
    {
        $note = $user->notes()->create([
            'title' => trim($data['title']), // cognate-diff CI changes this line on purpose
            'body' => $data['body'] ?? null,
        ]);
        $note->activities()->create(['description' => 'created']);

        return $note;
    }
}
