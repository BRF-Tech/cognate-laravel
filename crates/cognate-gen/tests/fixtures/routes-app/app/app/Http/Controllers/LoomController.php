<?php

namespace App\Http\Controllers;

use App\Models\Skein;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

/** Language lines whose key the request gives: it may name a line, or a whole group of them. */
class LoomController
{
    public function text(Request $request): JsonResponse
    {
        $kind = $request->integer('kind');
        $word = (string) $request->input('word', '');
        if ($kind === 1) {
            return response()->json(['text' => 'l:'.__('looms.'.$word)]);
        }
        if ($kind === 2) {
            return response()->json(['text' => (string) trans('looms.'.$word, ['who' => 'Ada'])]);
        }
        if ($kind === 3) {
            return response()->json(['line' => __('looms.'.$word, ['who' => 'Ada']), 'word' => $word]);
        }
        if ($kind === 4) {
            return response()->json(['text' => trans_choice('looms.'.$word, 2)]);
        }
        if ($kind === 5) {
            return response()->json(['text' => 'l:'.__('looms.pair')]);
        }
        if ($kind === 6) {
            return response()->json(['text' => trans_choice('looms.pair', 2)]);
        }
        $text = '';
        try {
            $text = 'l:'.__('looms.'.$word);
        } catch (\Throwable $e) {
            return response()->json(['message' => $e->getMessage()], 409);
        }

        return response()->json(['text' => $text]);
    }

    /** The value a write takes is read before it. */
    public function store(Request $request): JsonResponse
    {
        $skein = Skein::create(['code' => 'l:'.__('looms.'.$request->input('word', '')), 'bobbin' => 9]);

        return response()->json(['id' => $skein->id]);
    }

    /** PHP writes the row and then throws. */
    public function late(Request $request): JsonResponse
    {
        $word = (string) $request->input('word', '');
        $skein = Skein::create(['code' => 'late', 'bobbin' => 9]);

        return response()->json(['id' => $skein->id, 'text' => 'l:'.__('looms.'.$word)]);
    }

    /** A function's own TypeError for the array. */
    public function loud(Request $request): JsonResponse
    {
        $skein = Skein::create(['code' => 'loud', 'bobbin' => 9]);

        return response()->json(['id' => $skein->id, 'text' => strtoupper(__('looms.'.$request->input('word', '')))]);
    }

    /** What a route returns: a line as text, a group as JSON. */
    public function line(Request $request)
    {
        $word = (string) $request->input('word', '');

        return __('looms.'.$word);
    }

    public function page(Request $request)
    {
        $kind = $request->integer('kind');
        $word = (string) $request->input('word', '');
        $skein = Skein::create(['code' => 'page', 'bobbin' => 9]);

        return view('looms.page', ['kind' => $kind, 'word' => $word, 'skein' => $skein]);
    }
}
