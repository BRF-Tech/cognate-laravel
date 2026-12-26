<?php

namespace App\Http\Controllers;

use App\Models\Stamp;

/** Some columns of the rows: each value is the one the whole model shows. */
class PartController extends Controller
{
    public function stampPart()
    {
        return response()->json(Stamp::get(['id', 'name', 'expires_at', 'needed_at', 'starts_on', 'exact_at', 'exact_on', 'body', 'small', 'big']));
    }

    public function stampEach()
    {
        return response()->json([
            'id' => Stamp::pluck('id'),
            'name' => Stamp::pluck('name'),
            'expires_at' => Stamp::pluck('expires_at'),
            'needed_at' => Stamp::pluck('needed_at'),
            'starts_on' => Stamp::pluck('starts_on'),
            'exact_at' => Stamp::pluck('exact_at'),
            'exact_on' => Stamp::pluck('exact_on'),
            'body' => Stamp::pluck('body'),
            'small' => Stamp::pluck('small'),
            'big' => Stamp::pluck('big'),
        ]);
    }

    public function stampBound()
    {
        return response()->json(Stamp::where('id', '>', 0)->orderBy('id')->get(['id', 'expires_at', 'starts_on', 'exact_at', 'exact_on']));
    }

    public function stampList()
    {
        return response()->json(Stamp::orderBy('id')->pluck('exact_at'));
    }

    public function stampOne()
    {
        return response()->json(['body' => Stamp::where('id', '!=', 'x')->value('body'), 'small' => Stamp::where('id', '!=', 'x')->value('small'), 'big' => Stamp::where('id', '!=', 'x')->value('big')]);
    }

    public function stampFirst()
    {
        return response()->json(Stamp::orderBy('id')->first(['body', 'small', 'big']));
    }
}
