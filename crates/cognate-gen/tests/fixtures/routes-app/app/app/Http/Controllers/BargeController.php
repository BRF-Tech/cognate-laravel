<?php

namespace App\Http\Controllers;

use App\Enums\Rig;
use App\Http\Requests\BargeLoadRequest;
use App\Models\Barge;
use App\Models\Chest;
use Illuminate\Http\Request;

class BargeController
{
    public function rename(Request $request, Barge $barge): string
    {
        $data = $request->validate(['name' => 'required|string']);

        return 'barge='.$barge->id.' name='.$data['name'];
    }

    public function move(Request $request, Barge $barge, Chest $chest): string
    {
        $data = $request->validate(['name' => 'required|string']);

        return 'barge='.$barge->id.' chest='.$chest->id.' name='.$data['name'];
    }

    public function weigh(Request $request, Barge $barge, int $tons): string
    {
        $data = $request->validate(['name' => 'required|string']);

        return 'barge='.$barge->id.' tons='.$tons.' name='.$data['name'];
    }

    public function seal(Request $request, Barge $barge): string
    {
        if ($barge->name === 'sealed') {
            abort(409, 'already sealed');
        }
        if (! $request->boolean('open')) {
            abort(400, 'not open');
        }
        $data = $request->validate(['name' => 'required|string']);

        return 'barge='.$barge->id.' name='.$data['name'];
    }

    public function rig(Request $request, Barge $barge, Rig $rig): string
    {
        $data = $request->validate(['name' => 'required|string']);

        return 'barge='.$barge->id.' rig='.$rig->value.' name='.$data['name'];
    }

    public function load(BargeLoadRequest $request, Barge $barge): string
    {
        return 'barge='.$barge->id.' name='.$request->validated()['name'];
    }
}
