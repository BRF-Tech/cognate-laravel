<?php

namespace App\Http\Controllers;

use Illuminate\Http\Request;

/** in_array() without strict in a list PHP always compares with `==`, or whose texts are words. */
class PlainListController extends Controller
{
    private const CODES = ['1', 'a'];

    public function held(Request $request)
    {
        $list = ['1', 'a'];

        return response()->json(['in' => in_array($request->query('code'), $list)]);
    }

    public function constant(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), self::CODES)]);
    }

    public function words(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['a', 'b', ''])]);
    }

    public function sent(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), $request->input('codes', []))]);
    }
}
