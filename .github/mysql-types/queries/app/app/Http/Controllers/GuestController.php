<?php

namespace App\Http\Controllers;

use App\Models\Barge;
use App\Models\Flag;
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

    // The same comparison in each statement: a strict session refuses in a write what a read only
    // warns about.
    public function tagged(Request $request)
    {
        return response()->json(Guest::where('tag', $request->input('tag'))->orderBy('id')->pluck('id'));
    }

    public function untag(Request $request)
    {
        return response()->json(Guest::where('tag', $request->input('tag'))->delete());
    }

    // MySQL reads the one row a unique key names before it checks the rest, and then a number
    // compared with text is no error.
    public function unflag(Request $request, Guest $guest)
    {
        return response()->json($guest->flags()->where('note', $request->input('note'))->delete());
    }

    public function strike(Request $request)
    {
        $barge = Barge::where('name', 'Beta')->firstOrFail();

        return response()->json($barge->entries()->where('name', $request->input('name'))->delete());
    }

    public function unflagOne(Request $request, int $id)
    {
        return response()->json(Flag::where('id', $id)->where('note', $request->input('note'))->delete());
    }

    public function retag(Request $request)
    {
        return response()->json(Guest::where('tag', $request->input('tag'))->update(['score' => 8]));
    }

    // The value in a variable of its own, and from a method.
    public function leaveKept(Request $request)
    {
        $tag = $request->input('tag');

        return response()->json($this->drop($tag));
    }

    private function tagOf(Request $request): mixed
    {
        $tag = $request->input('tag');

        return $tag;
    }

    private function sentTag(Request $request): mixed
    {
        return $request->input('tag');
    }

    public function leaveGiven(Request $request)
    {
        return response()->json(Guest::where('tag', $this->tagOf($request))->delete());
    }

    public function leaveSent(Request $request)
    {
        return response()->json(Guest::where('tag', $this->sentTag($request))->delete());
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
