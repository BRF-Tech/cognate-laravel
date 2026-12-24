<?php

namespace App\Http\Controllers;

use App\Models\Band;
use App\Models\Skill;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;

class BandController
{
    public function index()
    {
        return response()->json(Band::with('skills')->orderBy('id')->get());
    }

    public function sync(Request $request, Band $band)
    {
        $data = $request->validate(['skills' => 'present|array', 'skills.*' => 'integer']);

        return response()->json($band->skills()->sync($data['skills']));
    }

    public function given(Request $request, Band $band)
    {
        $band->skills()->sync($request->input('skills', []));

        return response()->json($band->load('skills'));
    }

    public function clear(Band $band)
    {
        return response()->json($band->skills()->sync([]));
    }

    public function keep(Request $request, Band $band)
    {
        return response()->json($band->skills()->syncWithoutDetaching($request->input('skills')));
    }

    public function toggle(Request $request, Band $band)
    {
        return response()->json($band->skills()->toggle($request->input('skills')));
    }

    public function attach(Band $band, Skill $skill)
    {
        $band->skills()->attach($skill->id);

        return response()->json($band->load('skills.bands'));
    }

    public function add(Request $request, Band $band)
    {
        $band->skills()->attach($request->input('skills'));

        return response()->json(['id' => $band->id]);
    }

    public function detach(Band $band, Skill $skill)
    {
        return response()->json(['gone' => $band->skills()->detach($skill)]);
    }

    public function leave(Request $request, Band $band)
    {
        return response()->json(['gone' => $band->skills()->detach($request->input('skills'))]);
    }

    public function none(Band $band)
    {
        return response()->json(['gone' => $band->skills()->detach()]);
    }

    public function together(Request $request, Band $band)
    {
        DB::transaction(function () use ($request, $band) {
            $band->update(['name' => 'moved']);
            $band->skills()->sync($request->input('skills'));
        });

        return response()->json(['name' => $band->name]);
    }

    public function train(Request $request, Band $band)
    {
        return response()->json($band->trainings()->sync($request->input('skills')));
    }

    public function day(Band $band)
    {
        return response()->json(['day' => $band->formed_on, 'days' => [$band->formed_on, $band->created_at]]);
    }
}
