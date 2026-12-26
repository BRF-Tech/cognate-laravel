<?php

namespace App\Http\Controllers;

use App\Models\Guest;
use Illuminate\Http\Request;

class GuestController extends Controller
{
    public function ask(string $way, string $tag)
    {
        if ($way === 'first') {
            return response()->json(Guest::where('tag', $tag)->first());
        }
        if ($way === 'one') {
            return response()->json(Guest::where('kind', 'sail')->where('tag', $tag)->firstOrFail());
        }
        if ($way === 'all') {
            return response()->json(Guest::where('tag', $tag)->get());
        }
        if ($way === 'some') {
            return response()->json(Guest::where('tag', $tag)->limit(2)->get(['id', 'score']));
        }
        if ($way === 'names') {
            return response()->json(Guest::where('tag', $tag)->pluck('kind'));
        }

        return response()->json(Guest::where('tag', $tag)->get(['kind']));
    }

    public function list()
    {
        return response()->json(['all' => Guest::get(), 'plucked' => Guest::pluck('score'), 'tags' => Guest::get(['tag', 'score'])]);
    }

    private function drop(mixed $tag): int
    {
        return Guest::where('tag', $tag)->delete();
    }

    public function leave(Request $request)
    {
        return response()->json($this->drop($request->input('tag')));
    }

    public function seat(Request $request)
    {
        $data = $request->validate(['tag' => 'required|string', 'kind' => 'required|string']);

        return response()->json(Guest::firstOrCreate(['tag' => $data['tag'], 'kind' => $data['kind']], ['score' => 5]));
    }

    public function move(Request $request)
    {
        $data = $request->validate(['tag' => 'required|string', 'kind' => 'required|string']);

        return response()->json(Guest::updateOrCreate(['tag' => $data['tag'], 'kind' => $data['kind']], ['score' => 7]));
    }
}
