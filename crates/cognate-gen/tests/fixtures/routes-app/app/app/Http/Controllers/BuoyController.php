<?php

namespace App\Http\Controllers;

use App\Models\Buoy;
use App\Models\Logline;
use App\Models\Marker;
use App\Models\Slip;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;

/** Find-or-creates of models with observers, and lists built by callbacks with statements. */
class BuoyController
{
    public function store(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $buoy = Buoy::firstOrCreate(['name' => $data['name']], ['depth' => $request->integer('depth'), 'lit' => true, 'marks' => ['side' => 'port', 'path' => 'a/b']]);

        return response()->json(['id' => $buoy->id, 'depth' => $buoy->depth, 'lit' => $buoy->lit, 'marks' => $buoy->marks, 'new' => $buoy->wasRecentlyCreated]);
    }

    /** The same in a transaction. */
    public function inside(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $id = DB::transaction(function () use ($data): int {
            Logline::create(['code' => 'before']);
            $buoy = Buoy::firstOrCreate(['name' => $data['name']], ['depth' => 4]);

            return $buoy->id;
        });

        return response()->json(['id' => $id]);
    }

    /** What an observer throws, caught in the transaction. */
    public function caught(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        DB::transaction(function () use ($data): void {
            try {
                Buoy::firstOrCreate(['name' => $data['name']], ['depth' => 4]);
            } catch (\LogicException $e) {
                Logline::create(['code' => 'caught '.$e->getMessage()]);

                return;
            }
        });

        return response()->json(['done' => true]);
    }

    /** Slot `A` is taken: no row to find after the insert fails. */
    public function moor(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $buoy = Buoy::firstOrCreate(['name' => $data['name']], ['slot' => 'A']);

        return response()->json(['id' => $buoy->id]);
    }

    public function sound(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $buoy = Buoy::updateOrCreate(['name' => $data['name']], ['depth' => $request->integer('depth')]);

        return response()->json(['id' => $buoy->id, 'depth' => $buoy->depth]);
    }

    public function mark(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $marker = Marker::firstOrCreate(['name' => $data['name']], ['note' => 'seen']);

        return response()->json(['id' => $marker->id]);
    }

    /** An observer that can stop the insert. */
    public function slip(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $slip = Slip::firstOrCreate(['name' => $data['name']], ['note' => 'seen']);

        return response()->json(['id' => $slip->id]);
    }

    public function chart(): JsonResponse
    {
        $buoys = Buoy::query()->with('barge.anchors')->orderBy('id')->get();
        $deep = $buoys
            ->map(function (Buoy $buoy): ?array {
                $depth = $buoy->depth;
                if ($depth === null) {
                    return null;
                }

                return ['name' => $buoy->name, 'depth' => $depth * 2];
            })
            ->filter()
            ->values()
            ->all();

        return response()->json([
            'deep' => $deep,
            'held' => $buoys->map(fn (Buoy $buoy): array => [
                'name' => $buoy->name,
                'anchors' => $buoy->barge?->anchors
                    ->map(fn ($anchor) => $anchor->name)
                    ->filter()->take(2)->values()->all() ?? [],
            ])->values()->all(),
        ]);
    }
}
