<?php

namespace App\Http\Controllers;

use App\Jobs\GradeHands;
use App\Models\Boat;
use App\Models\Fare;
use App\Models\Hand;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;
use Illuminate\Validation\Rule;

class WriteController extends Controller
{
    public function store(Request $request)
    {
        $data = $request->validate(['name' => 'required|string|max:40', 'berth' => 'required|integer']);
        $boat = Boat::create($data);

        return response()->json($boat, 201);
    }

    public function update(Request $request, Boat $boat)
    {
        $data = $request->validate(['name' => 'required|string|max:40', 'berth' => 'required|integer']);
        $boat->update($data);

        return response()->json($boat);
    }

    public function destroy(Boat $boat)
    {
        $boat->delete();

        return response()->noContent();
    }

    public function firstHand(Request $request, Boat $boat)
    {
        $data = $request->validate(['name' => 'required|string|max:40', 'grade' => 'required|integer']);
        $hand = Hand::firstOrCreate(['boat_id' => $boat->id, 'name' => $data['name']], ['grade' => $data['grade']]);

        return response()->json(['id' => $hand->id]);
    }

    public function setHand(Request $request, Boat $boat)
    {
        $data = $request->validate(['name' => 'required|string|max:40', 'grade' => 'required|integer']);
        $hand = Hand::updateOrCreate(['boat_id' => $boat->id, 'name' => $data['name']], ['grade' => $data['grade']]);

        return response()->json(['id' => $hand->id]);
    }

    public function firstWhole(Request $request, Boat $boat)
    {
        $data = $request->validate(['name' => 'required|string|max:40', 'grade' => 'required|integer']);
        $hand = Hand::firstOrCreate(['boat_id' => $boat->id, 'name' => $data['name']], ['grade' => $data['grade']]);

        return response()->json($hand);
    }

    public function setWhole(Request $request, Boat $boat)
    {
        $data = $request->validate(['name' => 'required|string|max:40', 'grade' => 'required|integer']);
        $hand = Hand::updateOrCreate(['boat_id' => $boat->id, 'name' => $data['name']], ['grade' => $data['grade']]);

        return response()->json($hand);
    }

    public function grade(Request $request, Boat $boat)
    {
        $data = $request->validate(['grade' => 'required|integer']);
        $changed = Hand::where('boat_id', $boat->id)->update(['grade' => $data['grade']]);

        return response()->json(['changed' => $changed]);
    }

    public function dismiss(Request $request)
    {
        $data = $request->validate(['name' => 'required|string']);
        $gone = Hand::where('name', $data['name'])->delete();

        return response()->json(['gone' => $gone]);
    }

    public function dismissFrom(Request $request, Boat $boat)
    {
        return response()->json($boat->hands()->where('name', $request->input('name'))->delete());
    }

    public function raise(Boat $boat)
    {
        $boat->increment('berth');

        return response()->json(['berth' => $boat->berth]);
    }

    public function swap(Boat $boat)
    {
        DB::transaction(function () use ($boat) {
            $held = Boat::where('id', $boat->id)->lockForUpdate()->firstOrFail();
            Hand::where('boat_id', $held->id)->delete();
            if ($held->berth > 5) {
                abort(409, 'taken');
            }
            $held->update(['berth' => 9]);
        });

        return response()->json(['ok' => true]);
    }

    public function visit(Request $request, Boat $boat)
    {
        $data = $request->validate(['quay' => 'required|integer']);
        $boat->routes()->syncWithoutDetaching([$data['quay']]);

        return response()->json(['ok' => true]);
    }

    public function skip(Request $request, Boat $boat)
    {
        $data = $request->validate(['quay' => 'required|integer']);
        $boat->routes()->detach($data['quay']);

        return response()->json(['ok' => true]);
    }

    public function gradeLater(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'grade' => 'required|integer']);
        GradeHands::dispatch($data['name'], $data['grade']);

        return response()->json(['ok' => true]);
    }

    public function newName(Request $request)
    {
        $data = $request->validate(['name' => 'required|unique:boats', 'quay' => 'nullable|exists:quays,id']);

        return response()->json($data);
    }

    public function newBerth(Request $request)
    {
        $data = $request->validate(['berth' => 'required|unique:boats,berth', 'label' => 'nullable|exists:quays,name']);

        return response()->json($data);
    }

    public function rename(Request $request, Boat $boat)
    {
        $data = $request->validate(['name' => ['required', Rule::unique('boats', 'name')->ignore($boat->id)]]);

        return response()->json($data);
    }

    public function allNamed(Request $request)
    {
        $data = $request->validate(['names' => 'array|exists:boats,name', 'quays' => 'array', 'quays.*' => 'exists:quays,id']);

        return response()->json($data);
    }

    // A number the generated code holds as a text stops the request before the write.
    public function late(Boat $boat)
    {
        $boat->delete();

        return response()->json(['left' => Boat::where('name', 5)->count()]);
    }

    public function fare(Request $request)
    {
        $data = $request->validate(['rate' => 'required|numeric']);
        $fare = new Fare;
        $fare->rate = $data['rate'];
        $fare->save();

        return response()->json(['id' => $fare->id]);
    }

    public function lateSent(Request $request, Boat $boat)
    {
        $boat->delete();
        $name = $request->input('name');

        return response()->json(['left' => Boat::where('name', $name)->count()]);
    }
}
