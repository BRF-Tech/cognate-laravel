<?php

namespace App\Http\Controllers;

use App\Models\Band;
use App\Models\Barge;
use App\Models\Hamper;
use App\Models\Parcel;
use App\Models\Port;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Hash;

class HamperController
{
    public function store(Request $request): JsonResponse
    {
        $data = $request->validate(['name' => 'required|string', 'tons' => 'required|integer']);
        $barge = Barge::create(['name' => $data['name']]);
        $hamper = Hamper::create(['barge_id' => $barge->id, 'tons' => $data['tons']]);

        return response()->json(['barge' => $barge->id, 'hamper' => $hamper->id]);
    }

    public function weigh(Request $request): string
    {
        $data = $request->validate(['name' => 'required|string', 'tons' => 'required|integer']);
        $barge = Barge::create(['name' => $data['name']]);
        if ($request->boolean('heavy')) {
            Hamper::create(['barge_id' => $barge->id, 'tons' => $data['tons']]);
        }

        return 'barge='.$barge->id;
    }

    public function ship(Request $request): string
    {
        $data = $request->validate(['name' => 'required|string', 'depot' => 'required|string', 'state' => 'required|string']);
        $barge = Barge::create(['name' => $data['name']]);
        Parcel::create(['depot_id' => $data['depot'], 'state' => $data['state'], 'grams' => 1]);

        return 'barge='.$barge->id;
    }

    public function crew(Request $request): string
    {
        $data = $request->validate(['name' => 'required|string', 'skills' => 'required|array']);
        $band = Band::create(['name' => $data['name']]);
        $band->skills()->sync($data['skills']);

        return 'band='.$band->id;
    }

    public function book(Request $request): string
    {
        $data = $request->validate(['name' => 'required|string', 'at' => 'required|string']);
        $barge = Barge::create(['name' => $data['name']]);
        Hamper::create(['barge_id' => $barge->id, 'tons' => 1, 'created_at' => $data['at']]);

        return 'barge='.$barge->id;
    }

    public function seal(Request $request): string
    {
        $data = $request->validate(['name' => 'required|string', 'word' => 'required|string']);
        $barge = Barge::create(['name' => $data['name']]);
        Port::create(['name' => Hash::make($data['word'])]);

        return 'barge='.$barge->id;
    }

    public function pack(Request $request): string
    {
        $data = $request->validate(['name' => 'required|string', 'tons' => 'required|string']);
        $barge = Barge::create(['name' => $data['name']]);
        Hamper::create(['barge_id' => $barge->id, 'tons' => trim($data['tons'])]);

        return 'barge='.$barge->id;
    }

    public function recheck(Request $request): string
    {
        $data = $request->validate(['name' => 'required|string']);
        $barge = Barge::create(['name' => $data['name']]);
        $more = $request->validate(['tons' => 'required|integer']);
        Hamper::create(['barge_id' => $barge->id, 'tons' => $more['tons']]);

        return 'barge='.$barge->id;
    }
}
