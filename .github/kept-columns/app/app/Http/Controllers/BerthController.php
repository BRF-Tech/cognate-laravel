<?php

namespace App\Http\Controllers;

use App\Models\Berth;
use App\Models\Jetty;
use App\Models\Pier;
use App\Models\Slip;
use App\Models\Wharf;

// Models whose connection a setting names, and the setting has no name.
class BerthController extends Controller
{
    public function absent()
    {
        return response()->json(['name' => Berth::where('id', 1)->first()?->name]);
    }

    public function nothing()
    {
        return response()->json(['name' => Jetty::where('id', 1)->first()?->name]);
    }

    public function empty()
    {
        return response()->json(['name' => Pier::where('id', 1)->first()?->name]);
    }

    public function missing()
    {
        return response()->json(['name' => Slip::where('id', 1)->first()?->name]);
    }

    public function blank()
    {
        return response()->json(['name' => Wharf::where('id', 1)->first()?->name]);
    }
}
