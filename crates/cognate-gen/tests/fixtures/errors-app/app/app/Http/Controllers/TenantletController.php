<?php

namespace App\Http\Controllers;

use App\Models\Holdlet;
use App\Models\Tenantlet;
use Stancl\Tenancy\Database\TenantScope;

/** Reads and writes of a model with a package trait that adds a scope (stancl BelongsToTenant). */
class TenantletController
{
    public function index()
    {
        return Tenantlet::all();
    }

    public function bind(Tenantlet $tenantlet)
    {
        return $tenantlet;
    }

    public function save(Tenantlet $tenantlet)
    {
        $tenantlet->code = 'b';
        $tenantlet->save();

        return ['ok' => true];
    }

    public function create()
    {
        return ['id' => Tenantlet::create(['code' => 'a', 'live' => 1])->id];
    }

    public function destroy(int $id)
    {
        return ['n' => Tenantlet::destroy($id)];
    }

    public function fail(int $id)
    {
        return Tenantlet::findOrFail($id);
    }

    public function relationQuery(Holdlet $holdlet)
    {
        return $holdlet->tenantlets()->orderBy('id')->get();
    }

    public function relation(int $id)
    {
        return Holdlet::findOrFail($id)->tenantlets;
    }

    public function relationWith()
    {
        return Holdlet::query()->with('tenantlets')->orderBy('id')->get();
    }

    public function queryDelete()
    {
        return ['n' => Tenantlet::where('code', 'a')->delete()];
    }

    public function queryUpdate()
    {
        return ['n' => Tenantlet::where('code', 'a')->update(['code' => 'b'])];
    }

    public function without()
    {
        return Tenantlet::withoutGlobalScope(TenantScope::class)->get();
    }
}
