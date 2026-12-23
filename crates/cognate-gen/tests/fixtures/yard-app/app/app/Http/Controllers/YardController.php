<?php

namespace App\Http\Controllers;

use App\Models\Basin;
use App\Models\Shelf;
use App\Models\Rack;
use App\Models\Tray;
use App\Models\Chest;
use App\Models\Sill;
use App\Models\Deck;
use App\Models\Locker;
use App\Models\Port;
use App\Models\Berth;
use App\Models\Tile;
use App\Models\Slab;
use Illuminate\Http\JsonResponse;

class YardController extends Controller
{
    public function basinShow(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);

        return response()->json($row);
    }

    public function basinRead(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);

        return response()->json(['tags' => $row->tags]);
    }

    public function basinMake(): JsonResponse
    {
        $row = Basin::create(['tags' => ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']], 'hits' => 1]);

        return response()->json(['id' => $row->id, 'tags' => $row->tags]);
    }

    public function basinSave(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->tags = ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']];
        $row->save();

        return response()->json(['tags' => $row->tags]);
    }

    public function basinUpdate(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->update(['tags' => ['z' => 'q/r', 'y' => 2.0, 'x' => 'ığ']]);

        return response()->json(['tags' => $row->tags]);
    }

    public function shelfShow(int $id): JsonResponse
    {
        $row = Shelf::findOrFail($id);

        return response()->json($row);
    }

    public function shelfRead(int $id): JsonResponse
    {
        $row = Shelf::findOrFail($id);

        return response()->json(['tags' => $row->tags]);
    }

    public function shelfMake(): JsonResponse
    {
        $row = Shelf::create(['tags' => ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']], 'hits' => 1]);

        return response()->json(['id' => $row->id, 'tags' => $row->tags]);
    }

    public function shelfSave(int $id): JsonResponse
    {
        $row = Shelf::findOrFail($id);
        $row->tags = ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']];
        $row->save();

        return response()->json(['tags' => $row->tags]);
    }

    public function shelfUpdate(int $id): JsonResponse
    {
        $row = Shelf::findOrFail($id);
        $row->update(['tags' => ['z' => 'q/r', 'y' => 2.0, 'x' => 'ığ']]);

        return response()->json(['tags' => $row->tags]);
    }

    public function rackShow(int $id): JsonResponse
    {
        $row = Rack::findOrFail($id);

        return response()->json($row);
    }

    public function rackRead(int $id): JsonResponse
    {
        $row = Rack::findOrFail($id);

        return response()->json(['tags' => $row->tags]);
    }

    public function rackMake(): JsonResponse
    {
        $row = Rack::create(['tags' => ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']], 'hits' => 1]);

        return response()->json(['id' => $row->id, 'tags' => $row->tags]);
    }

    public function rackSave(int $id): JsonResponse
    {
        $row = Rack::findOrFail($id);
        $row->tags = ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']];
        $row->save();

        return response()->json(['tags' => $row->tags]);
    }

    public function rackUpdate(int $id): JsonResponse
    {
        $row = Rack::findOrFail($id);
        $row->update(['tags' => ['z' => 'q/r', 'y' => 2.0, 'x' => 'ığ']]);

        return response()->json(['tags' => $row->tags]);
    }

    public function trayShow(int $id): JsonResponse
    {
        $row = Tray::findOrFail($id);

        return response()->json($row);
    }

    public function trayRead(int $id): JsonResponse
    {
        $row = Tray::findOrFail($id);

        return response()->json(['tags' => $row->tags]);
    }

    public function trayMake(): JsonResponse
    {
        $row = Tray::create(['tags' => ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']], 'hits' => 1]);

        return response()->json(['id' => $row->id, 'tags' => $row->tags]);
    }

    public function traySave(int $id): JsonResponse
    {
        $row = Tray::findOrFail($id);
        $row->tags = ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']];
        $row->save();

        return response()->json(['tags' => $row->tags]);
    }

    public function trayUpdate(int $id): JsonResponse
    {
        $row = Tray::findOrFail($id);
        $row->update(['tags' => ['z' => 'q/r', 'y' => 2.0, 'x' => 'ığ']]);

        return response()->json(['tags' => $row->tags]);
    }

    public function chestShow(int $id): JsonResponse
    {
        $row = Chest::findOrFail($id);

        return response()->json($row);
    }

    public function chestRead(int $id): JsonResponse
    {
        $row = Chest::findOrFail($id);

        return response()->json(['tags' => $row->tags]);
    }

    public function chestMake(): JsonResponse
    {
        $row = Chest::create(['tags' => ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']], 'hits' => 1]);

        return response()->json(['id' => $row->id, 'tags' => $row->tags]);
    }

    public function chestSave(int $id): JsonResponse
    {
        $row = Chest::findOrFail($id);
        $row->tags = ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']];
        $row->save();

        return response()->json(['tags' => $row->tags]);
    }

    public function chestUpdate(int $id): JsonResponse
    {
        $row = Chest::findOrFail($id);
        $row->update(['tags' => ['z' => 'q/r', 'y' => 2.0, 'x' => 'ığ']]);

        return response()->json(['tags' => $row->tags]);
    }

    public function sillShow(int $id): JsonResponse
    {
        $row = Sill::findOrFail($id);

        return response()->json($row);
    }

    public function sillRead(int $id): JsonResponse
    {
        $row = Sill::findOrFail($id);

        return response()->json(['tags' => $row->tags]);
    }

    public function sillMake(): JsonResponse
    {
        $row = Sill::create(['tags' => ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']], 'hits' => 1]);

        return response()->json(['id' => $row->id, 'tags' => $row->tags]);
    }

    public function sillSave(int $id): JsonResponse
    {
        $row = Sill::findOrFail($id);
        $row->tags = ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']];
        $row->save();

        return response()->json(['tags' => $row->tags]);
    }

    public function sillUpdate(int $id): JsonResponse
    {
        $row = Sill::findOrFail($id);
        $row->update(['tags' => ['z' => 'q/r', 'y' => 2.0, 'x' => 'ığ']]);

        return response()->json(['tags' => $row->tags]);
    }

    public function deckShow(int $id): JsonResponse
    {
        $row = Deck::findOrFail($id);

        return response()->json($row);
    }

    public function deckRead(int $id): JsonResponse
    {
        $row = Deck::findOrFail($id);

        return response()->json(['tags' => $row->tags]);
    }

    public function deckMake(): JsonResponse
    {
        $row = Deck::create(['tags' => ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']], 'hits' => 1]);

        return response()->json(['id' => $row->id, 'tags' => $row->tags]);
    }

    public function deckSave(int $id): JsonResponse
    {
        $row = Deck::findOrFail($id);
        $row->tags = ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']];
        $row->save();

        return response()->json(['tags' => $row->tags]);
    }

    public function deckUpdate(int $id): JsonResponse
    {
        $row = Deck::findOrFail($id);
        $row->update(['tags' => ['z' => 'q/r', 'y' => 2.0, 'x' => 'ığ']]);

        return response()->json(['tags' => $row->tags]);
    }

    public function lockerShow(int $id): JsonResponse
    {
        $row = Locker::findOrFail($id);

        return response()->json($row);
    }

    public function lockerRead(int $id): JsonResponse
    {
        $row = Locker::findOrFail($id);

        return response()->json(['tags' => $row->tags]);
    }

    public function lockerMake(): JsonResponse
    {
        $row = Locker::create(['tags' => ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']], 'hits' => 1]);

        return response()->json(['id' => $row->id, 'tags' => $row->tags]);
    }

    public function lockerSave(int $id): JsonResponse
    {
        $row = Locker::findOrFail($id);
        $row->tags = ['path' => 'a/b', 'word' => 'şey', 'one' => 1.0, 'big' => 1e25, 'half' => 0.5, 'none' => [], 'list' => [1, 2], 'b' => 1, 'a' => null, 'sub' => ['0' => 'x', '1' => 'y']];
        $row->save();

        return response()->json(['tags' => $row->tags]);
    }

    public function lockerUpdate(int $id): JsonResponse
    {
        $row = Locker::findOrFail($id);
        $row->update(['tags' => ['z' => 'q/r', 'y' => 2.0, 'x' => 'ığ']]);

        return response()->json(['tags' => $row->tags]);
    }

    public function up(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->increment('hits');

        return response()->json($row);
    }

    public function down(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->decrement('hits', 2);

        return response()->json($row);
    }

    public function empty(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->increment('freight', 3);

        return response()->json($row);
    }

    public function extra(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->increment('hits', 1, ['freight' => 9]);

        return response()->json($row);
    }

    public function each(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->incrementEach(['hits' => 1, 'freight' => 2]);

        return response()->json($row);
    }

    public function twice(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->increment('hits'); $row->increment('hits');

        return response()->json($row);
    }

    public function again(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->increment('hits'); $row->refresh();

        return response()->json($row);
    }

    public function stamp(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->increment('hits');

        return response()->json(['at' => $row->updated_at, 'hits' => $row->hits]);
    }

    public function incrementQuietly(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->incrementQuietly('hits');

        return response()->json($row);
    }

    public function decrementQuietly(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->decrementQuietly('hits');

        return response()->json($row);
    }

    public function decrementEach(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->decrementEach(['hits' => 1]);

        return response()->json($row);
    }

    public function less(int $id): JsonResponse
    {
        $row = Basin::findOrFail($id);
        $row->decrement('hits', 1, ['freight' => 5]);

        return response()->json($row);
    }

    public function berths(int $id): JsonResponse
    {
        $port = Port::findOrFail($id);
        $port->load('berths');

        return response()->json($port);
    }

    public function missing(int $id): JsonResponse
    {
        $port = Port::findOrFail($id);
        $port->loadMissing('berths');

        return response()->json(['port' => $port]);
    }

    public function valued(int $id): JsonResponse
    {
        $port = Port::findOrFail($id);

        return response()->json($port->load('berths'));
    }

    public function touched(int $id): JsonResponse
    {
        $port = Port::findOrFail($id);
        $count = $port->berths->count();

        return response()->json(['count' => $count, 'port' => $port]);
    }

    public function eager(int $id): JsonResponse
    {
        $port = Port::with('berths')->findOrFail($id);
        $count = $port->berths->count();

        return response()->json(['count' => $count, 'port' => $port]);
    }

    public function helped(int $id): JsonResponse
    {
        $port = Port::findOrFail($id);
        $this->fill($port);

        return response()->json($port);
    }

    public function looped(): JsonResponse
    {
        $ports = Port::orderBy('id')->get();
        foreach ($ports as $port) {
            $port->load('berths');
        }

        return response()->json($ports);
    }

    private function fill(Port $port): void
    {
        $port->load('berths');
    }

    public function inlined(int $id): JsonResponse
    {
        $port = Port::findOrFail($id);

        return response()->json(['data' => $port->load('berths')]);
    }

    public function used(int $id): JsonResponse
    {
        $port = Port::findOrFail($id);
        $port->load('berths');

        return response()->json(['name' => $port->name, 'berths' => $port->berths]);
    }

    public function plain(int $id): JsonResponse
    {
        $port = Port::findOrFail($id);
        $port->load('berths');

        return response()->json(['name' => $port->name]);
    }

    public function tileShow(int $id): JsonResponse
    {
        $row = Tile::findOrFail($id);

        return response()->json($row);
    }

    public function tileList(): JsonResponse
    {
        return response()->json(Tile::where('key', 'k2')->where('load', 2)->orderBy('key', 'desc')->get());
    }

    public function tileSort(): JsonResponse
    {
        return response()->json(Tile::orderBy('first')->orderByDesc('load')->get(['id', 'key', 'load']));
    }

    public function tilePluck(): JsonResponse
    {
        return response()->json(Tile::orderBy('key')->pluck('key'));
    }

    public function tileRead(int $id): JsonResponse
    {
        $row = Tile::findOrFail($id);

        return response()->json(['key' => $row->key, 'load' => $row->load, 'first' => $row->first, 'get' => $row->get]);
    }

    public function tileArray(int $id): JsonResponse
    {
        $row = Tile::findOrFail($id);

        return response()->json($row->toArray());
    }

    public function tileOnly(int $id): JsonResponse
    {
        $row = Tile::findOrFail($id);

        return response()->json($row->only(['key', 'load']));
    }

    public function tileMake(): JsonResponse
    {
        $row = Tile::create(['key' => 'k9', 'load' => 3, 'first' => 'f', 'get' => 4, 'label' => 'l']);

        return response()->json(['id' => $row->id, 'key' => $row->key]);
    }

    public function tileSet(int $id): JsonResponse
    {
        $row = Tile::findOrFail($id);
        $row->key = 'k7';
        $row->load = 8;
        $row->save();

        return response()->json($row);
    }

    public function tileFill(int $id): JsonResponse
    {
        $row = Tile::findOrFail($id);
        $row->update(['key' => 'k6', 'get' => 5]);

        return response()->json($row);
    }

    public function tileUp(int $id): JsonResponse
    {
        $row = Tile::findOrFail($id);
        $row->increment('load');

        return response()->json(['load' => $row->load]);
    }

    public function slabMake(): JsonResponse
    {
        $row = Slab::create(['key' => 'k5', 'load' => 9, 'label' => 'm']);

        return response()->json(['id' => $row->id, 'load' => $row->load]);
    }

    public function slabFill(int $id): JsonResponse
    {
        $row = Slab::findOrFail($id);
        $row->fill(['key' => 'k4', 'load' => 9]);
        $row->save();

        return response()->json(['key' => $row->key, 'load' => $row->load]);
    }

    public function flags(): JsonResponse
    {
        return response()->json(Port::with('flags')->orderBy('id')->get());
    }

    public function ranked(): JsonResponse
    {
        return response()->json(Port::with('ranked')->orderBy('id')->get());
    }

    public function named(): JsonResponse
    {
        return response()->json(Port::with('named')->orderBy('id')->get());
    }

    public function loaded(int $id): JsonResponse
    {
        $port = Port::findOrFail($id);
        $port->load('flags');

        return response()->json($port);
    }

    public function lazy(int $id): JsonResponse
    {
        $port = Port::findOrFail($id);

        return response()->json($port->flags);
    }

    public function names(): JsonResponse
    {
        $ports = Port::with('flags')->orderBy('id')->get();
        $out = [];
        foreach ($ports as $port) {
            foreach ($port->flags as $flag) {
                $out[] = $flag->name;
            }
        }

        return response()->json($out);
    }
}
