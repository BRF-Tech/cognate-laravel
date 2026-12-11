<?php

namespace App\Http\Controllers;

use App\Models\Droplet;
use App\Models\Holdlet;

/** Reads and writes of a model with SoftDeletes from an app trait (Discards). */
class DropletController
{
    public function index()
    {
        return Droplet::all();
    }

    public function bind(Droplet $droplet)
    {
        return $droplet;
    }

    public function delete(Droplet $droplet)
    {
        $droplet->delete();

        return ['ok' => true];
    }

    public function forceDelete(Droplet $droplet)
    {
        $droplet->forceDelete();

        return ['ok' => true];
    }

    public function save(Droplet $droplet)
    {
        $droplet->code = 'b';
        $droplet->save();

        return ['ok' => true];
    }

    public function create()
    {
        return ['id' => Droplet::create(['code' => 'a'])->id];
    }

    public function destroy(int $id)
    {
        return ['n' => Droplet::destroy($id)];
    }

    public function fail(int $id)
    {
        return Droplet::findOrFail($id);
    }

    public function relationQuery(Holdlet $holdlet)
    {
        return $holdlet->droplets()->orderBy('id')->get();
    }

    public function relation(int $id)
    {
        return Holdlet::findOrFail($id)->droplets;
    }

    public function relationWith()
    {
        return Holdlet::query()->with('droplets')->orderBy('id')->get();
    }

    public function queryDelete()
    {
        return ['n' => Droplet::where('code', 'a')->delete()];
    }

    public function restore(int $id)
    {
        $droplet = Droplet::withTrashed()->findOrFail($id);
        $droplet->restore();

        return ['ok' => true];
    }

    public function withTrashed()
    {
        return Droplet::withTrashed()->get();
    }
}
