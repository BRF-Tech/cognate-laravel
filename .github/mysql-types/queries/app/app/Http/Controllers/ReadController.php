<?php

namespace App\Http\Controllers;

use App\Models\Boat;
use App\Models\Fare;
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

    // PHP asks for the three conditions as one group beside the soft delete's.
    public function eitherOf()
    {
        return response()->json([
            'names' => Boat::where('name', 'gone')->orWhere('berth', '>', 5)->orWhereNull('quay_id')->orderBy('id')->pluck('name'),
            'count' => Boat::where('berth', 3)->orWhereNotNull('quay_id')->count(),
            'all' => Boat::withTrashed()->where('berth', 3)->orWhere('berth', 1)->orderByDesc('id')->limit(2)->get(['id']),
        ]);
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

    private function graded(string $name, int $grade): int
    {
        return Hand::where('name', $name)->where('grade', $grade)->count();
    }

    private function gradedRows(string $name, int $grade)
    {
        return Hand::where('name', $name)->where('grade', $grade)->orderBy('id')->get();
    }

    public function helpedRows(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'grade' => 'required|integer']);

        return $this->gradedRows($data['name'], $data['grade']);
    }

    public function nextMonth()
    {
        return response()->json([
            'month' => Fare::where('day', '>', now()->addMonth())->orderBy('id')->pluck('id'),
            'before' => Fare::where('day', '>', now()->subDay())->orderBy('id')->pluck('id'),
        ]);
    }

    public function helped(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'grade' => 'required|integer']);

        return response()->json($this->graded($data['name'], $data['grade']));
    }

    // PHP's rows may come in the order of the index on the name.
    public function loosePart()
    {
        return Boat::where('active', true)->get(['name']);
    }

    public function listed(Request $request)
    {
        return Boat::whereIn('name', $request->input('names', []))->orderBy('id')->get();
    }

    public function since(Request $request)
    {
        return Boat::where('sailed_at', '>=', $request->input('from'))->orderBy('id')->get();
    }

    public function priced(Request $request)
    {
        return Fare::where('price', $request->input('price'))->orWhere('rate', $request->input('rate'))->orWhere('day', $request->input('day'))->orderBy('id')->get();
    }

    public function days()
    {
        return response()->json([
            'past' => Fare::where('day', '<', now())->orderBy('id')->pluck('id'),
            'today' => Fare::where('day', now())->orderBy('id')->pluck('id'),
            'month' => Fare::where('day', '>', now()->addMonths(1))->orderBy('id')->pluck('id'),
        ]);
    }

    public function fares()
    {
        return response()->json([
            'price' => Fare::where('price', '>', 9.99)->orderBy('id')->pluck('id'),
            'whole' => Fare::where('price', 10)->orderBy('id')->pluck('id'),
            'text' => Fare::where('price', '9.990')->orderBy('id')->pluck('id'),
            'rate' => Fare::where('rate', 0.1)->orderBy('id')->pluck('id'),
            'above' => Fare::where('rate', '>=', 0.1)->orderBy('id')->pluck('id'),
            'day' => Fare::where('day', '2024-02-29')->orderBy('id')->pluck('id'),
            'later' => Fare::where('day', '>', '2024-02-28 12:00:00')->orderBy('id')->pluck('id'),
        ]);
    }

    // A number compares the names as numbers.
    public function numbered()
    {
        return Boat::where('name', 5)->orderBy('id')->get();
    }

    // A list and a loop give the variable another value, which the answer reads.
    public function unpacked(Request $request)
    {
        $q = $request->input('name');
        [$q] = [5];

        return response()->json(['q' => $q]);
    }

    public function lastOf(Request $request)
    {
        $q = $request->input('name');
        foreach (['a', 'b'] as $q) {
            $seen = $q;
        }

        return response()->json(['q' => $q]);
    }

    // One that nothing reads after the loop.
    public function again(Request $request)
    {
        $q = $request->input('name');
        $first = $q;
        foreach (['a', 'b'] as $q) {
            $seen = $q;
        }

        return response()->json(['first' => $first]);
    }
}
