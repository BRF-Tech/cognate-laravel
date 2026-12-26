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

    // `==` of the code and one value of each type.
    public function listedMixed(Request $request)
    {
        $code = $request->query('code');

        return response()->json([
            'zero' => in_array($code, [0]),
            'ten' => in_array($code, ['1e1', '1']),
            'half' => in_array($code, [2.5]),
            'past' => in_array($code, ['9223372036854775808', '1']),
            'none' => in_array($code, [null]),
            'no' => in_array($code, [false]),
            'yes' => in_array($code, [true]),
            'word' => in_array($code, ['abc', '']),
            'list' => in_array($code, [[]]),
        ]);
    }

    public function listedOnce()
    {
        return response()->json([
            'texts' => collect(['1', '01', '1.0', 'a', 'A'])->unique()->values()->all(),
            'past' => collect(['9223372036854775808', '9223372036854775809', '9007199254740992', '9007199254740993'])->unique()->values()->all(),
        ]);
    }
}
