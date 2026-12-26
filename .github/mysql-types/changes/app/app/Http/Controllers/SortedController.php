<?php

namespace App\Http\Controllers;

use App\Models\Lantern;
use Illuminate\Http\Request;

/** Arguments that choose what a call does: written in the code, sent with the request, or wrong. */
class SortedController extends Controller
{
    public function asked(Request $request)
    {
        return response()->json(Lantern::query()->orderBy('id', $request->query('dir'))->get());
    }

    public function falling()
    {
        return response()->json(Lantern::query()->orderBy('id', 'desc')->get());
    }

    public function capitals()
    {
        return response()->json(Lantern::query()->orderBy('id', 'DESC')->get());
    }

    public function rising()
    {
        return response()->json(Lantern::query()->orderBy('id', 'ASC')->get());
    }

    public function down()
    {
        return response()->json(Lantern::query()->orderBy('id', 'down')->get());
    }

    public function missing()
    {
        return response()->json(Lantern::query()->orderBy('id', null)->get());
    }

    public function passed()
    {
        return response()->json(['passed' => true]);
    }

    public function listed(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['1', 'a'], $request->boolean('strict'))]);
    }

    public function listedOne(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['1', 'a'], 1)]);
    }

    public function listedStrict(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['1', 'a'], true)]);
    }

    public function listedLoose(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['1', 'a'], false)]);
    }
}
