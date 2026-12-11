<?php

namespace App\Http\Controllers;

use App\Models\Holdlet;
use App\Models\Sievelet;

/** Reads and writes of a model with a closure scope added in booted(). */
class SieveletController
{
    public function index()
    {
        return Sievelet::all();
    }

    public function appMethod()
    {
        return Sievelet::codeRows();
    }

    public function bind(Sievelet $sievelet)
    {
        return $sievelet;
    }

    public function delete(Sievelet $sievelet)
    {
        $sievelet->delete();

        return ['ok' => true];
    }

    public function save(Sievelet $sievelet)
    {
        $sievelet->code = 'b';
        $sievelet->save();

        return ['ok' => true];
    }

    public function count()
    {
        return ['n' => Sievelet::count()];
    }

    public function create()
    {
        return ['id' => Sievelet::create(['code' => 'a', 'live' => 1])->id];
    }

    public function destroy(int $id)
    {
        return ['n' => Sievelet::destroy($id)];
    }

    public function exists()
    {
        return ['e' => Sievelet::where('code', 'a')->exists()];
    }

    public function fail(int $id)
    {
        return Sievelet::findOrFail($id);
    }

    public function find(int $id)
    {
        return ['v' => Sievelet::find($id)];
    }

    public function first()
    {
        return Sievelet::query()->first();
    }

    public function firstOrCreate()
    {
        return ['id' => Sievelet::firstOrCreate(['code' => 'a'])->id];
    }

    public function relationQuery(Holdlet $holdlet)
    {
        return $holdlet->sievelets()->orderBy('id')->get();
    }

    public function relation(int $id)
    {
        return Holdlet::findOrFail($id)->sievelets;
    }

    public function relationWith()
    {
        return Holdlet::query()->with('sievelets')->orderBy('id')->get();
    }

    public function pluck()
    {
        return Sievelet::pluck('code');
    }

    public function queryDelete()
    {
        return ['n' => Sievelet::where('code', 'a')->delete()];
    }

    public function queryUpdate()
    {
        return ['n' => Sievelet::where('code', 'a')->update(['code' => 'b'])];
    }

    public function where()
    {
        return Sievelet::where('code', 'a')->get();
    }

    public function without()
    {
        return Sievelet::withoutGlobalScope('live')->get();
    }

    public function withoutAll()
    {
        return Sievelet::withoutGlobalScopes()->get();
    }
}
