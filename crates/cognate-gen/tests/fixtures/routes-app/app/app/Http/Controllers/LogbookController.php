<?php

namespace App\Http\Controllers;

use App\Models\Logbook;
use App\Models\Twin;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

/** Models of another connection than the current one: PHP's model keeps it for whatever comes next. */
class LogbookController
{
    public function open(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $twin = Twin::on('reporting')->firstOrNew(['name' => $data['name']]);
        $twin->depth = 7;
        $twin->save();

        return response()->json(['name' => $twin->name, 'depth' => $twin->depth]);
    }

    /** Saved twice. */
    public function reopen(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $twin = Twin::on('reporting')->firstOrNew(['name' => $data['name']]);
        $twin->depth = 7;
        $twin->save();
        $twin->depth = 8;
        $twin->save();

        return response()->json(['name' => $twin->name, 'depth' => $twin->depth]);
    }

    public function keep(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $twin = Twin::on('reporting')->firstOrCreate(['name' => $data['name']], ['depth' => 4]);

        return response()->json(['name' => $twin->name, 'depth' => $twin->depth]);
    }

    public function renew(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $twin = Twin::on('reporting')->updateOrCreate(['name' => $data['name']], ['depth' => 4]);

        return response()->json(['name' => $twin->name, 'depth' => $twin->depth]);
    }

    public function make(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $twin = Twin::on('reporting')->create(['name' => $data['name'], 'depth' => 4]);

        return response()->json(['name' => $twin->name, 'depth' => $twin->depth]);
    }

    public function show(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $twin = Twin::on('reporting')->where('name', $data['name'])->first();
        if (! $twin) {
            abort(404);
        }

        return response()->json(['depth' => $twin->depth]);
    }

    public function list(): JsonResponse
    {
        $twins = Twin::on('reporting')->orderBy('id')->get();

        return response()->json(['twins' => $twins->map(fn (Twin $t): array => ['name' => $t->name, 'depth' => $t->depth])]);
    }

    public function sink(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $sunk = Twin::on('reporting')->where('name', $data['name'])->update(['depth' => 1]);

        return response()->json(['sunk' => $sunk]);
    }

    public function deepen(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $twin = Twin::on('reporting')->where('name', $data['name'])->firstOrFail();
        $twin->depth = 9;
        $twin->save();

        return response()->json(['depth' => $twin->depth]);
    }

    public function change(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $twin = Twin::on('reporting')->where('name', $data['name'])->firstOrFail();
        $twin->update(['depth' => 9]);

        return response()->json(['depth' => $twin->depth]);
    }

    public function lower(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $twin = Twin::on('reporting')->where('name', $data['name'])->firstOrFail();
        $twin->increment('depth');

        return response()->json(['depth' => $twin->depth]);
    }

    public function drop(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $twin = Twin::on('reporting')->where('name', $data['name'])->firstOrFail();
        $twin->delete();

        return response()->json(['gone' => true]);
    }

    public function reread(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $twin = Twin::on('reporting')->where('name', $data['name'])->firstOrFail();
        $twin->refresh();

        return response()->json(['depth' => $twin->depth]);
    }

    public function each(): JsonResponse
    {
        foreach (Twin::on('reporting')->orderBy('id')->get() as $twin) {
            $twin->depth = 2;
            $twin->save();
        }

        return response()->json(['done' => true]);
    }

    public function read(int $id): JsonResponse
    {
        $book = Logbook::find($id);
        if (! $book) {
            abort(404);
        }

        return response()->json(['name' => $book->name, 'depth' => $book->depth]);
    }

    public function count(): JsonResponse
    {
        return response()->json(['count' => Logbook::query()->where('depth', 5)->count()]);
    }

    public function write(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $book = Logbook::query()->where('name', $data['name'])->firstOrFail();
        $book->depth = 9;
        $book->save();

        return response()->json(['depth' => $book->depth]);
    }

    public function add(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $book = Logbook::create(['name' => $data['name'], 'depth' => 4]);

        return response()->json(['depth' => $book->depth]);
    }

    public function above(int $id): JsonResponse
    {
        $book = Logbook::find($id);
        if (! $book) {
            abort(404);
        }

        return response()->json(['above' => $book->above?->name]);
    }

    public function below(int $id): JsonResponse
    {
        $book = Logbook::find($id);
        if (! $book) {
            abort(404);
        }

        return response()->json(['below' => $book->below()->count()]);
    }

    public function pairs(): JsonResponse
    {
        $books = Logbook::with('above')->orderBy('id')->get();

        return response()->json(['pairs' => $books->map(fn (Logbook $b): array => ['name' => $b->name, 'above' => $b->above?->name])]);
    }

    public function erase(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string|max:20']);
        $book = Logbook::query()->where('name', $data['name'])->firstOrFail();
        $book->delete();

        return response()->json(['gone' => true]);
    }

    public function beside(int $id): JsonResponse
    {
        $book = Logbook::find($id);
        if (! $book) {
            abort(404);
        }

        return response()->json(['beside' => $book->beside()->count()]);
    }

    /** On the current connection. */
    public function apart(int $id): JsonResponse
    {
        $book = Twin::find($id);
        if (! $book) {
            abort(404);
        }

        return response()->json(['beside' => $book->beside()->count()]);
    }

    /** Relations keyed on columns that may be null, on the current connection. */
    public function keyed(int $id): JsonResponse
    {
        $book = Twin::find($id);
        if (! $book) {
            abort(404);
        }

        return response()->json(['alike' => $book->alike()->count(), 'moored' => $book->moored?->name, 'owner' => $book->owner?->name]);
    }
}
