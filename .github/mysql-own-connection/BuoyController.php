<?php

namespace App\Http\Controllers;

use App\Models\Buoy;
use App\Models\Raft;
use Illuminate\Support\Facades\DB;

class BuoyController
{
    public function all()
    {
        return response()->json(Buoy::orderBy('id')->get());
    }

    public function second()
    {
        return response()->json(Buoy::find(2));
    }

    public function both()
    {
        return response()->json(['buoys' => Buoy::count(), 'rafts' => Raft::count()]);
    }

    public function loaded()
    {
        return response()->json(Buoy::with('below')->orderBy('id')->get());
    }

    public function above()
    {
        $buoy = Buoy::where('id', 2)->firstOrFail();

        return response()->json(['name' => $buoy->above?->name]);
    }

    public function below()
    {
        $buoy = Buoy::where('id', 1)->firstOrFail();

        return response()->json(['below' => $buoy->below()->count()]);
    }

    public function renamed()
    {
        return response()->json(Buoy::where('id', 2)->update(['name' => 'renamed']));
    }

    public function dropped()
    {
        return response()->json(Buoy::where('id', 2)->delete());
    }

    public function gone()
    {
        $buoy = Buoy::where('id', 2)->firstOrFail();
        $buoy->delete();

        return response()->noContent();
    }

    public function first()
    {
        $buoy = Buoy::firstOrCreate(['name' => 'first'], ['buoy_id' => 1]);

        return response()->json(['id' => $buoy->id]);
    }

    public function set()
    {
        $buoy = Buoy::updateOrCreate(['name' => 'south'], ['buoy_id' => 3]);

        return response()->json(['id' => $buoy->id]);
    }

    public function undone()
    {
        DB::transaction(function () {
            Raft::where('id', 1)->update(['name' => 'lost']);
            Buoy::where('id', 2)->update(['name' => 'kept']);
            Buoy::firstOrCreate(['name' => 'too']);
            throw new \RuntimeException('undone');
        });

        return response()->noContent();
    }

    public function centrally()
    {
        tenancy()->central(function () {
            DB::transaction(function () {
                Buoy::where('id', 2)->update(['name' => 'lost']);
                throw new \RuntimeException('undone');
            });
        });

        return response()->noContent();
    }

    public function made()
    {
        Buoy::create(['name' => 'made']);

        return response()->noContent();
    }

    public function saved()
    {
        $buoy = Buoy::where('id', 2)->firstOrFail();
        $buoy->name = 'saved';
        $buoy->save();

        return response()->noContent();
    }

    public function changed()
    {
        $buoy = Buoy::where('id', 2)->firstOrFail();
        $buoy->update(['name' => 'changed']);

        return response()->noContent();
    }

    public function crossed()
    {
        return response()->json(Raft::with('above')->orderBy('id')->get());
    }
}
