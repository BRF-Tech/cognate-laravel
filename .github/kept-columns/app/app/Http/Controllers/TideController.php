<?php

namespace App\Http\Controllers;

use App\Models\Cove;
use App\Models\Lantern;
use App\Models\Tide;
use App\Services\Reports;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;

// Queries on the second connection, alone and after a write on the default one.
class TideController extends Controller
{
    // The default connection alone.
    public function here(Request $request)
    {
        $data = $request->validate(['name' => 'required|string']);
        $count = Lantern::query()->where('name', $data['name'])->update(['name' => 'here']);

        return response()->json(['here' => $count]);
    }

    public function index()
    {
        return response()->json(['count' => Tide::query()->count()]);
    }

    public function show(int $id)
    {
        return response()->json(['name' => Tide::find($id)?->name]);
    }

    public function bound(Tide $tide)
    {
        return response()->json(['name' => $tide->name]);
    }

    public function on()
    {
        return response()->json(['count' => Lantern::on('reporting')->where('id', '>', 1)->count()]);
    }

    // The default connection by its name in one round, another in the next.
    public function sqlite()
    {
        return response()->json(['count' => Lantern::on('sqlite')->where('id', '>', 1)->count()]);
    }

    public function pgsql()
    {
        return response()->json(['count' => Lantern::on('pgsql')->where('id', '>', 1)->count()]);
    }

    public function service(Request $request, Reports $reports)
    {
        $data = $request->validate(['name' => 'required|string']);
        $here = Lantern::query()->where('name', $data['name'])->update(['name' => 'here']);

        return response()->json(['here' => $here, 'there' => $reports->kept($data['name'])]);
    }

    public function serviceWrites(Request $request, Reports $reports)
    {
        $data = $request->validate(['name' => 'required|string']);

        return response()->json(['there' => $reports->renamed($data['name'])]);
    }

    public function change(Request $request)
    {
        $data = $request->validate(['name' => 'required|string']);
        $count = Tide::query()->where('name', $data['name'])->update(['name' => 'there']);

        return response()->json(['there' => $count]);
    }

    public function both(Request $request)
    {
        $data = $request->validate(['name' => 'required|string']);
        $here = Lantern::query()->where('name', $data['name'])->update(['name' => 'here']);
        $there = Lantern::on('reporting')->where('name', $data['name'])->update(['name' => 'there']);

        return response()->json(['here' => $here, 'there' => $there]);
    }

    public function read(Request $request)
    {
        $data = $request->validate(['name' => 'required|string']);
        $here = Lantern::query()->where('name', $data['name'])->update(['name' => 'here']);

        return response()->json(['here' => $here, 'there' => Tide::query()->where('name', $data['name'])->count()]);
    }

    public function together(Request $request)
    {
        $data = $request->validate(['name' => 'required|string']);
        DB::transaction(function () use ($data) {
            Lantern::query()->where('name', $data['name'])->update(['name' => 'here']);
            Tide::query()->where('name', $data['name'])->update(['name' => 'there']);
        });

        return response()->json(['done' => true]);
    }

    public function made(Request $request)
    {
        $data = $request->validate(['name' => 'required|string']);
        Lantern::query()->where('name', $data['name'])->update(['name' => 'here']);
        $lantern = Lantern::on('reporting')->firstOrCreate(['name' => $data['name']], ['active' => true]);

        return response()->json(['name' => $lantern->name]);
    }

    // The related rows are on the related model's connection.
    public function related(Request $request, Lantern $lantern)
    {
        $data = $request->validate(['name' => 'required|string']);
        Lantern::query()->where('name', $data['name'])->update(['name' => 'here']);

        return response()->json(['count' => $lantern->tides()->count()]);
    }

    public function loaded()
    {
        return response()->json(['names' => Lantern::with('tides')->orderBy('id')->get()->map(fn (Lantern $l) => $l->tides->count())]);
    }

    // The central connection, whose name the environment gives.
    public function central(Request $request)
    {
        $data = $request->validate(['name' => 'required|string']);
        $here = Lantern::query()->where('name', $data['name'])->update(['name' => 'here']);

        return response()->json(['here' => $here, 'there' => Cove::query()->where('name', 'here')->count()]);
    }

    public function listed(Request $request)
    {
        $data = $request->validate(['id' => 'required|integer|exists:reporting.lanterns,id']);

        return response()->json(['id' => $data['id']]);
    }

    public function free(Request $request)
    {
        $data = $request->validate(['name' => 'required|string|unique:App\Models\Tide,name']);

        return response()->json(['name' => $data['name']]);
    }
}
