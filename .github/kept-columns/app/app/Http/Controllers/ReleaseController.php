<?php

namespace App\Http\Controllers;

use App\Models\Lantern;
use Illuminate\Database\Eloquent\ModelNotFoundException;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

/** What Laravel answers in another way since a release of its major (13.50). */
class ReleaseController extends Controller
{
    public function bound(Lantern $lantern): JsonResponse
    {
        return response()->json(['name' => $lantern->name]);
    }

    public function found(string $id): JsonResponse
    {
        return response()->json(['name' => Lantern::findOrFail($id)->name]);
    }

    public function first(string $name): JsonResponse
    {
        return response()->json(['id' => Lantern::where('name', $name)->firstOrFail()->id]);
    }

    public function caught(string $id): JsonResponse
    {
        try {
            $lantern = Lantern::findOrFail($id);
        } catch (ModelNotFoundException $e) {
            return response()->json(['caught' => $e->getMessage()]);
        }

        return response()->json(['name' => $lantern->name]);
    }

    public function words(Request $request): JsonResponse
    {
        $data = $request->validate(['words' => 'required|array', 'words.*' => 'string|max:3']);

        return response()->json($data);
    }

    public function lists(Request $request): JsonResponse
    {
        $data = $request->validate(['words.*' => 'required']);

        return response()->json($data);
    }

    public function days(Request $request): JsonResponse
    {
        $data = $request->validate(['days.*.from' => 'required|date', 'days.*.to' => 'date_equals:days.*.from']);

        return response()->json($data);
    }
}
