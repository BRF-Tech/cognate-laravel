<?php

namespace App\Http\Controllers;

use App\Models\Boat;
use App\Models\Hand;
use Illuminate\Http\Request;

class ReadController extends Controller
{
    public function byKey()
    {
        return Boat::orderBy('id')->get();
    }

    public function byName()
    {
        return Boat::orderBy('name')->orderBy('id')->get();
    }

    public function last()
    {
        return Boat::orderByDesc('berth')->orderByDesc('id')->limit(2)->get();
    }

    public function number()
    {
        return Boat::where('berth', 3)->orderBy('id')->get();
    }

    public function above()
    {
        return Boat::where('berth', '>', 2)->orderBy('id')->get();
    }

    public function active()
    {
        return Boat::where('active', true)->orderBy('id')->get();
    }

    public function text()
    {
        return response()->json(Boat::where('name', 'CAFE')->first());
    }

    public function group()
    {
        return Boat::where('active', true)->where(function ($query) {
            $query->where('name', 'alpha')->orWhere('berth', 7);
        })->orderBy('id')->get();
    }

    public function either()
    {
        return Boat::where('name', 'alpha')->orWhere('berth', 7)->orderBy('id')->get();
    }

    public function among()
    {
        return Boat::whereIn('berth', [1, 3])->orderBy('id')->get();
    }

    public function amongNames()
    {
        return Boat::whereIn('name', ['ALPHA', 'café'])->orderBy('id')->get();
    }

    public function outside()
    {
        return Boat::whereNotIn('berth', [1, 3])->orderBy('id')->get();
    }

    public function empty()
    {
        return Boat::whereNull('quay_id')->orderBy('id')->get();
    }

    public function held()
    {
        return Boat::whereNotNull('quay_id')->orderBy('id')->get();
    }

    public function pattern()
    {
        return Boat::where('name', 'like', '%A%')->orderBy('id')->get();
    }

    public function sailed()
    {
        return Boat::where('sailed_at', '<', now())->orderBy('id')->get();
    }

    public function names()
    {
        return response()->json(Boat::orderBy('id')->pluck('name'));
    }

    public function totals()
    {
        return response()->json([
            'active' => Boat::where('active', true)->count(),
            'alpha' => Boat::where('name', 'ALPHA')->exists(),
            'all' => Boat::withTrashed()->count(),
            'gone' => Boat::onlyTrashed()->count(),
        ]);
    }

    public function paged()
    {
        return Boat::orderBy('id')->paginate(2);
    }

    public function crewed()
    {
        return Boat::with(['hands', 'quay'])->orderBy('id')->get();
    }

    public function counted()
    {
        return Boat::withCount('hands')->orderBy('id')->get();
    }

    public function part()
    {
        return Boat::orderBy('id')->get(['id', 'name']);
    }

    public function show(Boat $boat)
    {
        return response()->json($boat);
    }

    public function find(string $id)
    {
        return response()->json(Boat::find($id));
    }

    public function hands(Boat $boat)
    {
        return $boat->hands()->where('grade', '>', 0)->orderBy('id')->get();
    }

    public function called(Request $request)
    {
        $name = $request->input('name');

        return response()->json(Boat::where('name', $name)->orderBy('id')->first());
    }

    public function sent(Request $request)
    {
        return response()->json(Boat::where('name', $request->input('name'))->orderBy('id')->first());
    }

    public function berthed(Request $request)
    {
        return Boat::where('berth', $request->input('berth'))->orderBy('id')->get();
    }

    public function checked(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'berth' => 'required|integer']);

        return Boat::where('name', $data['name'])->where('berth', '>=', $data['berth'])->orderBy('id')->get();
    }

    private function graded(string $name, int $grade)
    {
        return Hand::where('name', $name)->where('grade', $grade)->orderBy('id')->get();
    }

    public function helped(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'grade' => 'required|integer']);

        return $this->graded($data['name'], $data['grade']);
    }

    // PHP's rows may come in the order of the index on the name.
    public function loosePart()
    {
        return Boat::where('active', true)->get(['name']);
    }

    // A number compares the names as numbers.
    public function numbered()
    {
        return Boat::where('name', 5)->orderBy('id')->get();
    }
}
