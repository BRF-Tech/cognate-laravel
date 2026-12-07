<?php

namespace App\Http\Controllers;

use App\Models\Board;
use App\Models\Label;
use App\Models\Workspace;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

class BoardController
{
    /** The workspace's boards, read in its tenant. */
    public function index(string $workspace): array
    {
        $ws = Workspace::find($workspace);
        abort_if($ws === null, 404);

        $boards = $ws->run(function (): array {
            return Board::query()
                ->orderBy('id')
                ->get()
                ->map(fn (Board $b): array => ['id' => $b->id, 'title' => $b->title])
                ->values()
                ->all();
        });

        return ['workspace' => $ws->id, 'boards' => $boards];
    }

    /** A label: its observers (registered in a loop) run after the insert. */
    public function store(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:40']);
        $label = Label::query()->create(['name' => $data['name']]);

        return response()->json(['id' => $label->id], 201);
    }

    /** `$request->boolean()`: PHP's FILTER_VALIDATE_BOOLEAN on the input. */
    public function flags(Request $request): array
    {
        return ['preview' => $request->boolean('preview')];
    }
}
