<?php

namespace App\Http\Controllers;

use App\Models\Holdlet;
use App\Models\Pondlet;

/** Reads and writes of a model with a scope added from a service provider's boot(). */
class PondletController
{
    public function index()
    {
        return Pondlet::all();
    }

    public function bind(Pondlet $pondlet)
    {
        return $pondlet;
    }

    public function save(Pondlet $pondlet)
    {
        $pondlet->code = 'b';
        $pondlet->save();

        return ['ok' => true];
    }

    public function create()
    {
        return ['id' => Pondlet::create(['code' => 'a', 'live' => 1])->id];
    }

    public function destroy(int $id)
    {
        return ['n' => Pondlet::destroy($id)];
    }

    public function fail(int $id)
    {
        return Pondlet::findOrFail($id);
    }

    public function relationQuery(Holdlet $holdlet)
    {
        return $holdlet->pondlets()->orderBy('id')->get();
    }

    public function relation(int $id)
    {
        return Holdlet::findOrFail($id)->pondlets;
    }

    public function relationWith()
    {
        return Holdlet::query()->with('pondlets')->orderBy('id')->get();
    }

    public function queryDelete()
    {
        return ['n' => Pondlet::where('code', 'a')->delete()];
    }

    public function queryUpdate()
    {
        return ['n' => Pondlet::where('code', 'a')->update(['code' => 'b'])];
    }

    public function without()
    {
        return Pondlet::withoutGlobalScope('live')->get();
    }
}
