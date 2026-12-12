<?php

namespace App\Http\Controllers;

use App\Models\Holdlet;
use App\Models\Scopelet;
use App\Models\Scopes\LiveScope;

/** Reads and writes of a model with #[ScopedBy] with a Scope class. */
class ScopeletController
{
    public function index()
    {
        return Scopelet::all();
    }

    public function bind(Scopelet $scopelet)
    {
        return $scopelet;
    }

    public function save(Scopelet $scopelet)
    {
        $scopelet->code = 'b';
        $scopelet->save();

        return ['ok' => true];
    }

    public function create()
    {
        return ['id' => Scopelet::create(['code' => 'a', 'live' => 1])->id];
    }

    public function destroy(int $id)
    {
        return ['n' => Scopelet::destroy($id)];
    }

    public function fail(int $id)
    {
        return Scopelet::findOrFail($id);
    }

    public function relationQuery(Holdlet $holdlet)
    {
        return $holdlet->scopelets()->orderBy('id')->get();
    }

    public function relation(int $id)
    {
        return Holdlet::findOrFail($id)->scopelets;
    }

    public function relationWith()
    {
        return Holdlet::query()->with('scopelets')->orderBy('id')->get();
    }

    public function queryDelete()
    {
        return ['n' => Scopelet::where('code', 'a')->delete()];
    }

    public function queryUpdate()
    {
        return ['n' => Scopelet::where('code', 'a')->update(['code' => 'b'])];
    }

    public function without()
    {
        return Scopelet::withoutGlobalScope(LiveScope::class)->get();
    }
}
