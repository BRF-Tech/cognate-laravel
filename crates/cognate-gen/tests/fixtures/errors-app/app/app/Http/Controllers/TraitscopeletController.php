<?php

namespace App\Http\Controllers;

use App\Models\Holdlet;
use App\Models\Scopes\LiveScope;
use App\Models\Traitscopelet;

/** Reads and writes of a model with #[ScopedBy] on an app trait (ScopedLive). */
class TraitscopeletController
{
    public function index()
    {
        return Traitscopelet::all();
    }

    public function bind(Traitscopelet $traitscopelet)
    {
        return $traitscopelet;
    }

    public function save(Traitscopelet $traitscopelet)
    {
        $traitscopelet->code = 'b';
        $traitscopelet->save();

        return ['ok' => true];
    }

    public function create()
    {
        return ['id' => Traitscopelet::create(['code' => 'a', 'live' => 1])->id];
    }

    public function destroy(int $id)
    {
        return ['n' => Traitscopelet::destroy($id)];
    }

    public function fail(int $id)
    {
        return Traitscopelet::findOrFail($id);
    }

    public function relationQuery(Holdlet $holdlet)
    {
        return $holdlet->traitscopelets()->orderBy('id')->get();
    }

    public function relation(int $id)
    {
        return Holdlet::findOrFail($id)->traitscopelets;
    }

    public function relationWith()
    {
        return Holdlet::query()->with('traitscopelets')->orderBy('id')->get();
    }

    public function queryDelete()
    {
        return ['n' => Traitscopelet::where('code', 'a')->delete()];
    }

    public function queryUpdate()
    {
        return ['n' => Traitscopelet::where('code', 'a')->update(['code' => 'b'])];
    }

    public function without()
    {
        return Traitscopelet::withoutGlobalScope(LiveScope::class)->get();
    }
}
