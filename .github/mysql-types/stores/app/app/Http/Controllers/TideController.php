<?php

namespace App\Http\Controllers;

use App\Jobs\AddTide;
use App\Jobs\SetLevel;
use App\Models\Tide;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;

class TideController extends Controller
{
    public function show(Tide $tide)
    {
        return response()->json($tide);
    }

    public function peers(Tide $tide)
    {
        return response()->json(['peers' => $tide->peers()]);
    }

    public function card(Tide $tide)
    {
        return response()->json($tide->card());
    }

    public function twice(Tide $tide)
    {
        $first = $tide->peers();
        $tide->update(['level' => 0]);

        return response()->json(['first' => $first, 'again' => $tide->peers()]);
    }

    public function forget(Tide $tide)
    {
        $tide->forgetCard();

        return response()->json($tide->card());
    }

    public function level(Request $request)
    {
        $data = $request->validate(['spot' => 'required|string', 'level' => 'required|integer']);
        SetLevel::dispatch($data['spot'], $data['level']);

        return response()->json(['sent' => true]);
    }

    public function add(Request $request)
    {
        $data = $request->validate(['spot' => 'required|string']);
        AddTide::dispatch($data['spot'])->onQueue('slow');
        AddTide::dispatch($data['spot']);

        return response()->json(['sent' => true]);
    }

    public function commit(Tide $tide)
    {
        DB::transaction(function () use ($tide) {
            $tide->update(['level' => 8]);
            SetLevel::dispatch($tide->spot, 9);
        });

        return response()->json(['level' => $tide->level]);
    }

    // The job's row goes with the transaction.
    public function undo(Tide $tide)
    {
        DB::transaction(function () use ($tide) {
            $tide->update(['level' => 8]);
            SetLevel::dispatch($tide->spot, 9);
            abort(409, 'undone');
        });

        return response()->json(['level' => $tide->level]);
    }
}
