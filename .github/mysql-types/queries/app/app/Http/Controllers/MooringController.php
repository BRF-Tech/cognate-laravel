<?php

namespace App\Http\Controllers;

use App\Models\Mooring;
use App\Services\Claims;
use Illuminate\Http\Request;

// A key of text, found by a value that may be a number: PHP casts it, unless a plain `where` binds it.
class MooringController extends Controller
{
    public function __construct(private readonly Claims $claims) {}

    public function find(Request $request)
    {
        return response()->json(Mooring::find($request->input('key')));
    }

    public function claimed(Request $request)
    {
        $claims = $this->claims->read((string) $request->input('token'));
        $mooring = Mooring::on('mysql')->find($claims['t'] ?? null);
        if (! $mooring) {
            abort(401, 'No mooring.');
        }

        return response()->json($mooring);
    }

    public function claimedHere(Request $request)
    {
        $claims = $this->claims->read((string) $request->input('token'));

        return response()->json(Mooring::find($claims['t'] ?? null));
    }

    public function claimedOrFail(Request $request)
    {
        $claims = $this->claims->read((string) $request->input('token'));

        return response()->json(Mooring::findOrFail($claims['t'] ?? null));
    }

    public function claimedName(Request $request)
    {
        $claims = $this->claims->read((string) $request->input('token'));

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

    // The same value given to a method: a `string` parameter makes text of it, an array keeps it.
    public function carried(Request $request)
    {
        $claims = $this->claims->read((string) $request->input('token'));

        return response()->json($this->named($claims['t'] ?? null));
    }

    public function listed(Request $request)
    {
        $claims = $this->claims->read((string) $request->input('token'));

        return response()->json($this->among(['name' => $claims['t'] ?? null]));
    }

    private function named(?string $name): int
    {
        return Mooring::where('name', $name)->count();
    }

    private function among(array $params): int
    {
        return Mooring::where('name', $params['name'] ?? null)->count();
    }
}
