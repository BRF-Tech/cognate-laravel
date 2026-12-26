<?php

namespace App\Http\Controllers;

use App\Models\Mooring;
use Illuminate\Http\Request;

// A key of text, found by a value that may be a number: PHP casts it, unless a plain `where` binds it.
class MooringController extends Controller
{
    public function find(Request $request)
    {
        return response()->json(Mooring::find($request->input('key')));
    }

    public function claimed(Request $request)
    {
        $claims = json_decode((string) $request->input('token'), true);
        $mooring = Mooring::on('mysql')->find($claims['t'] ?? null);
        if (! $mooring) {
            abort(401, 'No mooring.');
        }

        return response()->json($mooring);
    }

    public function claimedHere(Request $request)
    {
        $claims = json_decode((string) $request->input('token'), true);

        return response()->json(Mooring::find($claims['t'] ?? null));
    }

    public function claimedOrFail(Request $request)
    {
        $claims = json_decode((string) $request->input('token'), true);

        return response()->json(Mooring::findOrFail($claims['t'] ?? null));
    }

    public function claimedName(Request $request)
    {
        $claims = json_decode((string) $request->input('token'), true);

        return response()->json(Mooring::where('name', $claims['t'] ?? null)->orderBy('id')->get());
    }

    public function numbered(int $id)
    {
        return response()->json(Mooring::find($id));
    }

    public function asked(Request $request)
    {
        return response()->json(Mooring::find($request->query('key')));
    }

    public function counted(Request $request)
    {
        return response()->json(Mooring::whereKey($request->input('key'))->count());
    }

    public function drop(Request $request)
    {
        return response()->json(Mooring::whereKey($request->input('key'))->delete());
    }
}
