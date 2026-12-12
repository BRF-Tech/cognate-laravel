<?php

namespace App\Http\Controllers;

use App\Models\Binlet;
use App\Models\Holdlet;

/** Reads and writes of a model with own SoftDeletes, DELETED_AT = binned_at. */
class BinletController
{
    public function index()
    {
        return Binlet::all();
    }

    public function bind(Binlet $binlet)
    {
        return $binlet;
    }

    public function delete(Binlet $binlet)
    {
        $binlet->delete();

        return ['ok' => true];
    }

    public function forceDelete(Binlet $binlet)
    {
        $binlet->forceDelete();

        return ['ok' => true];
    }

    public function save(Binlet $binlet)
    {
        $binlet->code = 'b';
        $binlet->save();

        return ['ok' => true];
    }

    public function create()
    {
        return ['id' => Binlet::create(['code' => 'a'])->id];
    }

    public function destroy(int $id)
    {
        return ['n' => Binlet::destroy($id)];
    }

    public function fail(int $id)
    {
        return Binlet::findOrFail($id);
    }

    public function relationQuery(Holdlet $holdlet)
    {
        return $holdlet->binlets()->orderBy('id')->get();
    }

    public function relation(int $id)
    {
        return Holdlet::findOrFail($id)->binlets;
    }

    public function relationWith()
    {
        return Holdlet::query()->with('binlets')->orderBy('id')->get();
    }

    public function queryDelete()
    {
        return ['n' => Binlet::where('code', 'a')->delete()];
    }

    public function restore(int $id)
    {
        $binlet = Binlet::withTrashed()->findOrFail($id);
        $binlet->restore();

        return ['ok' => true];
    }

    public function withTrashed()
    {
        return Binlet::withTrashed()->get();
    }
}
