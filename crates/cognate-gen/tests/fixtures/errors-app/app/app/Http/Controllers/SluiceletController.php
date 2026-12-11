<?php

namespace App\Http\Controllers;

use App\Models\Holdlet;
use App\Models\Scopes\LiveScope;
use App\Models\Sluicelet;

/** Reads and writes of a model with a Scope class added in boot(). */
class SluiceletController
{
    public function index()
    {
        return Sluicelet::all();
    }

    public function bind(Sluicelet $sluicelet)
    {
        return $sluicelet;
    }

    public function save(Sluicelet $sluicelet)
    {
        $sluicelet->code = 'b';
        $sluicelet->save();

        return ['ok' => true];
    }

    public function create()
    {
        return ['id' => Sluicelet::create(['code' => 'a', 'live' => 1])->id];
    }

    public function destroy(int $id)
    {
        return ['n' => Sluicelet::destroy($id)];
    }

    public function fail(int $id)
    {
        return Sluicelet::findOrFail($id);
    }

    public function relationQuery(Holdlet $holdlet)
    {
        return $holdlet->sluicelets()->orderBy('id')->get();
    }

    public function relation(int $id)
    {
        return Holdlet::findOrFail($id)->sluicelets;
    }

    public function relationWith()
    {
        return Holdlet::query()->with('sluicelets')->orderBy('id')->get();
    }

    public function queryDelete()
    {
        return ['n' => Sluicelet::where('code', 'a')->delete()];
    }

    public function queryUpdate()
    {
        return ['n' => Sluicelet::where('code', 'a')->update(['code' => 'b'])];
    }

    public function without()
    {
        return Sluicelet::withoutGlobalScope(LiveScope::class)->get();
    }
}
