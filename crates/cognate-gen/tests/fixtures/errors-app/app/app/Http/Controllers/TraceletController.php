<?php

namespace App\Http\Controllers;

use App\Models\Holdlet;
use App\Models\Tracelet;

/** Reads and writes of a model with an app trait whose boot<Trait>() adds a scope (LiveOnly). */
class TraceletController
{
    public function index()
    {
        return Tracelet::all();
    }

    public function bind(Tracelet $tracelet)
    {
        return $tracelet;
    }

    public function save(Tracelet $tracelet)
    {
        $tracelet->code = 'b';
        $tracelet->save();

        return ['ok' => true];
    }

    public function create()
    {
        return ['id' => Tracelet::create(['code' => 'a', 'live' => 1])->id];
    }

    public function destroy(int $id)
    {
        return ['n' => Tracelet::destroy($id)];
    }

    public function fail(int $id)
    {
        return Tracelet::findOrFail($id);
    }

    public function relationQuery(Holdlet $holdlet)
    {
        return $holdlet->tracelets()->orderBy('id')->get();
    }

    public function relation(int $id)
    {
        return Holdlet::findOrFail($id)->tracelets;
    }

    public function relationWith()
    {
        return Holdlet::query()->with('tracelets')->orderBy('id')->get();
    }

    public function queryDelete()
    {
        return ['n' => Tracelet::where('code', 'a')->delete()];
    }

    public function queryUpdate()
    {
        return ['n' => Tracelet::where('code', 'a')->update(['code' => 'b'])];
    }

    public function without()
    {
        return Tracelet::withoutGlobalScope('live')->get();
    }
}
