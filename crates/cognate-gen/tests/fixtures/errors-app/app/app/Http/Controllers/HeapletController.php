<?php

namespace App\Http\Controllers;

use App\Models\Heaplet;
use App\Models\Holdlet;

/** Reads and writes of a model with SoftDeletes from an app parent class (TrashBase). */
class HeapletController
{
    public function index()
    {
        return Heaplet::all();
    }

    public function bind(Heaplet $heaplet)
    {
        return $heaplet;
    }

    public function delete(Heaplet $heaplet)
    {
        $heaplet->delete();

        return ['ok' => true];
    }

    public function forceDelete(Heaplet $heaplet)
    {
        $heaplet->forceDelete();

        return ['ok' => true];
    }

    public function save(Heaplet $heaplet)
    {
        $heaplet->code = 'b';
        $heaplet->save();

        return ['ok' => true];
    }

    public function create()
    {
        return ['id' => Heaplet::create(['code' => 'a'])->id];
    }

    public function destroy(int $id)
    {
        return ['n' => Heaplet::destroy($id)];
    }

    public function fail(int $id)
    {
        return Heaplet::findOrFail($id);
    }

    public function relationQuery(Holdlet $holdlet)
    {
        return $holdlet->heaplets()->orderBy('id')->get();
    }

    public function relation(int $id)
    {
        return Holdlet::findOrFail($id)->heaplets;
    }

    public function relationWith()
    {
        return Holdlet::query()->with('heaplets')->orderBy('id')->get();
    }

    public function queryDelete()
    {
        return ['n' => Heaplet::where('code', 'a')->delete()];
    }

    public function restore(int $id)
    {
        $heaplet = Heaplet::withTrashed()->findOrFail($id);
        $heaplet->restore();

        return ['ok' => true];
    }

    public function withTrashed()
    {
        return Heaplet::withTrashed()->get();
    }
}
