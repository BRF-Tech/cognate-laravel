<?php

namespace App\Http\Controllers;

use App\Models\Lantern;
use Illuminate\Http\Request;

// A right side that PHP comes to only sometimes: one that finds no row, and one that writes a row.
class RightSideController extends Controller
{
    private function made(): string
    {
        return Lantern::create(['name' => 'made', 'active' => true])->name;
    }

    public function inputFinds(Request $request)
    {
        return response()->json(['v' => $request->input('v') ?? Lantern::findOrFail(999)->id]);
    }

    public function inputWrites(Request $request)
    {
        return response()->json(['v' => $request->input('v') ?? Lantern::create(['name' => 'made', 'active' => true])->name]);
    }

    public function inputCalls(Request $request)
    {
        return response()->json(['v' => $request->input('v') ?? $this->made()]);
    }

    public function queryFinds(Request $request)
    {
        return response()->json(['v' => $request->query('v') ?? Lantern::findOrFail(999)->name]);
    }

    public function queryCalls(Request $request)
    {
        return response()->json(['v' => $request->query('v') ?? $this->made()]);
    }

    public function chained(Request $request)
    {
        return response()->json(['v' => $request->input('v') ?? $request->input('w') ?? $this->made()]);
    }

    public function assigned(Request $request)
    {
        $v = $request->input('v');
        $v ??= $this->made();

        return response()->json(['v' => $v]);
    }

    public function keyFinds(Request $request)
    {
        $data = $request->validate(['v' => 'nullable|string']);

        return response()->json(['v' => $data['v'] ?? Lantern::findOrFail(999)->name]);
    }

    public function keyCalls(Request $request)
    {
        $data = $request->validate(['v' => 'nullable|string']);

        return response()->json(['v' => $data['v'] ?? $this->made()]);
    }

    public function payload(Lantern $lantern)
    {
        return response()->json(['v' => $lantern->payload['a'] ?? $this->made()]);
    }

    public function shortFinds(Request $request)
    {
        $data = $request->validate(['v' => 'nullable|string']);

        return response()->json(['v' => ($data['v'] ?? null) ?: Lantern::findOrFail(999)->name]);
    }

    public function shortCalls(Request $request)
    {
        $data = $request->validate(['v' => 'nullable|string']);

        return response()->json(['v' => ($data['v'] ?? null) ?: $this->made()]);
    }

    public function shortHeader(Request $request)
    {
        return response()->json(['v' => $request->header('Accept') ?: $this->made(), 'w' => $request->header('X-Lantern') ?: $this->made()]);
    }

    public function branch(Request $request)
    {
        return response()->json(['v' => $request->query('v') === 'x' ? 'kept' : $this->made()]);
    }

    public function either(Request $request)
    {
        return response()->json(['v' => $request->query('v') === 'x' || Lantern::findOrFail(999)->active]);
    }

    public function both(Request $request)
    {
        return response()->json(['v' => $request->query('v') === 'x' && Lantern::findOrFail(999)->active]);
    }

    public function matched(Request $request)
    {
        $v = $request->query('v');
        $name = match (true) {
            $v === 'x' => 'kept',
            default => Lantern::findOrFail(999)->name,
        };

        return response()->json(['v' => $name]);
    }

    // The default of input() is an argument, and the message of abort_if() too: PHP makes them first.
    public function given(Request $request)
    {
        return response()->json(['v' => $request->input('v', $this->made())]);
    }

    public function stopped(Request $request)
    {
        abort_if($request->query('v') === 'x', 409, $this->made());

        return response()->json(['v' => 'passed']);
    }

    public function plain(Request $request)
    {
        $other = 'other';

        return response()->json(['v' => $request->input('v') ?? $other, 'w' => $request->input('w') ?? 7]);
    }
}
