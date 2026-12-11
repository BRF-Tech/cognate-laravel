<?php

namespace App\Http\Controllers;

use App\Models\Bootlet;
use App\Models\Holdlet;

/** Reads and writes of a model with a scope added by a #[Boot] static method. */
class BootletController
{
    public function index()
    {
        return Bootlet::all();
    }

    public function bind(Bootlet $bootlet)
    {
        return $bootlet;
    }

    public function save(Bootlet $bootlet)
    {
        $bootlet->code = 'b';
        $bootlet->save();

        return ['ok' => true];
    }

    public function create()
    {
        return ['id' => Bootlet::create(['code' => 'a', 'live' => 1])->id];
    }

    public function destroy(int $id)
    {
        return ['n' => Bootlet::destroy($id)];
    }

    public function fail(int $id)
    {
        return Bootlet::findOrFail($id);
    }

    public function relationQuery(Holdlet $holdlet)
    {
        return $holdlet->bootlets()->orderBy('id')->get();
    }

    public function relation(int $id)
    {
        return Holdlet::findOrFail($id)->bootlets;
    }

    public function relationWith()
    {
        return Holdlet::query()->with('bootlets')->orderBy('id')->get();
    }

    public function queryDelete()
    {
        return ['n' => Bootlet::where('code', 'a')->delete()];
    }

    public function queryUpdate()
    {
        return ['n' => Bootlet::where('code', 'a')->update(['code' => 'b'])];
    }

    public function without()
    {
        return Bootlet::withoutGlobalScope('live')->get();
    }
}
