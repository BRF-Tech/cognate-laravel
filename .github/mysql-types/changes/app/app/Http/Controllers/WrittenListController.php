<?php

namespace App\Http\Controllers;

use App\Services\GivenList;
use App\Services\WrittenList;
use Illuminate\Http\Request;

/** in_array() without strict in a list the code writes: PHP may look such a text up by its bytes. */
class WrittenListController extends Controller
{
    private const CODES = ['1e1'];

    public function exponent(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['1e1'])]);
    }

    public function capital(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['1E1'], false)]);
    }

    public function withWord(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['1e1', 'a'])]);
    }

    public function withDigit(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['1e1', '1'])]);
    }

    public function half(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['1.5'])]);
    }

    public function whole(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['1.0'])]);
    }

    public function point(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['.5'])]);
    }

    public function spaceBefore(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), [' 1'])]);
    }

    public function spaceAfter(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['1 '])]);
    }

    public function zero(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['01'])]);
    }

    public function past(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), ['9223372036854775808'])]);
    }

    public function held(Request $request)
    {
        $list = ['1e1'];

        return response()->json(['in' => in_array($request->query('code'), $list)]);
    }

    public function constant(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), self::CODES)]);
    }

    public function made(Request $request)
    {
        return response()->json(['in' => in_array($request->query('code'), $this->codes())]);
    }

    public function searched(Request $request)
    {
        return response()->json(['at' => array_search($request->query('code'), ['1e1'])]);
    }

    public function service(Request $request, WrittenList $list)
    {
        return response()->json(['in' => $list->has((string) $request->query('code'))]);
    }

    public function serviceSearched(Request $request, WrittenList $list)
    {
        return response()->json(['in' => $list->finds((string) $request->query('code'))]);
    }

    public function serviceGiven(Request $request, GivenList $list)
    {
        return response()->json(['in' => $list->has((string) $request->query('code'), ['1e1'])]);
    }

    public function serviceWords(Request $request, GivenList $list)
    {
        return response()->json(['in' => $list->known((string) $request->query('code'))]);
    }

    public function passed()
    {
        return response()->json(['passed' => true]);
    }

    private function codes(): array
    {
        return ['1e1'];
    }
}
