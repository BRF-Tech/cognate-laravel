<?php

namespace App\Http\Controllers;

use App\Models\Holdlet;
use App\Models\Trashlet;

/** Reads and writes of a model with own SoftDeletes. */
class TrashletController
{
    public function index()
    {
        return Trashlet::all();
    }

    public function appMethod()
    {
        return Trashlet::codeRows();
    }

    public function bindTrashed(Trashlet $trashlet)
    {
        return $trashlet;
    }

    public function bind(Trashlet $trashlet)
    {
        return $trashlet;
    }

    public function delete(Trashlet $trashlet)
    {
        $trashlet->delete();

        return ['ok' => true];
    }

    public function forceDelete(Trashlet $trashlet)
    {
        $trashlet->forceDelete();

        return ['ok' => true];
    }

    public function save(Trashlet $trashlet)
    {
        $trashlet->code = 'b';
        $trashlet->save();

        return ['ok' => true];
    }

    public function trashed(Trashlet $trashlet)
    {
        return ['t' => $trashlet->trashed()];
    }

    public function count()
    {
        return ['n' => Trashlet::count()];
    }

    public function create()
    {
        return ['id' => Trashlet::create(['code' => 'a'])->id];
    }

    public function destroy(int $id)
    {
        return ['n' => Trashlet::destroy($id)];
    }

    public function exists()
    {
        return ['e' => Trashlet::where('code', 'a')->exists()];
    }

    public function fail(int $id)
    {
        return Trashlet::findOrFail($id);
    }

    public function find(int $id)
    {
        return ['v' => Trashlet::find($id)];
    }

    public function first()
    {
        return Trashlet::query()->first();
    }

    public function firstOrCreate()
    {
        return ['id' => Trashlet::firstOrCreate(['code' => 'a'])->id];
    }

    public function relationPage(Holdlet $holdlet)
    {
        return view('holdlet', ['holdlet' => $holdlet]);
    }

    public function relationQuery(Holdlet $holdlet)
    {
        return $holdlet->trashlets()->orderBy('id')->get();
    }

    public function relation(int $id)
    {
        return Holdlet::findOrFail($id)->trashlets;
    }

    public function relationWith()
    {
        return Holdlet::query()->with('trashlets')->orderBy('id')->get();
    }

    public function onlyTrashed()
    {
        return Trashlet::onlyTrashed()->get();
    }

    public function pluck()
    {
        return Trashlet::pluck('code');
    }

    public function queryDelete()
    {
        return ['n' => Trashlet::where('code', 'a')->delete()];
    }

    public function queryForceDelete()
    {
        return ['n' => Trashlet::where('code', 'a')->forceDelete()];
    }

    public function queryRestore()
    {
        return ['n' => Trashlet::withTrashed()->where('code', 'a')->restore()];
    }

    public function queryUpdate()
    {
        return ['n' => Trashlet::where('code', 'a')->update(['code' => 'b'])];
    }

    public function restore(int $id)
    {
        $trashlet = Trashlet::withTrashed()->findOrFail($id);
        $trashlet->restore();

        return ['ok' => true];
    }

    public function where()
    {
        return Trashlet::where('code', 'a')->get();
    }

    public function withTrashed()
    {
        return Trashlet::withTrashed()->get();
    }
}
