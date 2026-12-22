<?php

namespace App\Http\Controllers;

use App\Models\Fenced;
use App\Models\Marked;
use App\Models\Narrow;
use App\Models\Opened;
use App\Models\Shut;
use App\Models\Stamped;
use App\Models\Walled;
use App\Models\Widened;
use App\Support\Ranks;
use Illuminate\Http\JsonResponse;

class FillsController
{
    /** A key outside `$fillable`: create(). */
    public function narrowCreate(string $code): JsonResponse
    {
        Narrow::create(['label' => $code, 'note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable`: update([..]). */
    public function narrowUpdate(string $code): JsonResponse
    {
        $row = Narrow::where('label', $code)->firstOrFail();
        $row->update(['note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key in `$guarded`: create(). */
    public function fencedCreate(string $code): JsonResponse
    {
        Fenced::create(['label' => $code, 'note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Fenced::where('label', $code)->count(),
            'noted' => Fenced::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Fenced::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key in `$guarded`: update([..]). */
    public function fencedUpdate(string $code): JsonResponse
    {
        $row = Fenced::where('label', $code)->firstOrFail();
        $row->update(['note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Fenced::where('label', $code)->count(),
            'noted' => Fenced::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Fenced::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A model that guards every key: create(). */
    public function shutCreate(string $code): JsonResponse
    {
        Shut::create(['label' => $code, 'note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Shut::where('label', $code)->count(),
            'noted' => Shut::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Shut::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A model that guards every key: update([..]). */
    public function shutUpdate(string $code): JsonResponse
    {
        $row = Shut::where('label', $code)->firstOrFail();
        $row->update(['note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Shut::where('label', $code)->count(),
            'noted' => Shut::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Shut::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `#[Fillable]`: create(). */
    public function markedCreate(string $code): JsonResponse
    {
        Marked::create(['label' => $code, 'note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Marked::where('label', $code)->count(),
            'noted' => Marked::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Marked::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `#[Fillable]`: update([..]). */
    public function markedUpdate(string $code): JsonResponse
    {
        $row = Marked::where('label', $code)->firstOrFail();
        $row->update(['note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Marked::where('label', $code)->count(),
            'noted' => Marked::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Marked::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key in `#[Guarded]`: create(). */
    public function walledCreate(string $code): JsonResponse
    {
        Walled::create(['label' => $code, 'note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Walled::where('label', $code)->count(),
            'noted' => Walled::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Walled::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key in `#[Guarded]`: update([..]). */
    public function walledUpdate(string $code): JsonResponse
    {
        $row = Walled::where('label', $code)->firstOrFail();
        $row->update(['note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Walled::where('label', $code)->count(),
            'noted' => Walled::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Walled::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** `#[Unguarded]`: create(). */
    public function openedCreate(string $code): JsonResponse
    {
        Opened::create(['label' => $code, 'note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Opened::where('label', $code)->count(),
            'noted' => Opened::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Opened::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** `#[Unguarded]`: update([..]). */
    public function openedUpdate(string $code): JsonResponse
    {
        $row = Opened::where('label', $code)->firstOrFail();
        $row->update(['note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Opened::where('label', $code)->count(),
            'noted' => Opened::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Opened::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A model whose method merges a fillable key: create(). */
    public function widenedCreate(string $code): JsonResponse
    {
        Widened::create(['label' => $code, 'note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Widened::where('label', $code)->count(),
            'noted' => Widened::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Widened::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A model whose method merges a fillable key: update([..]). */
    public function widenedUpdate(string $code): JsonResponse
    {
        $row = Widened::where('label', $code)->firstOrFail();
        $row->update(['note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Widened::where('label', $code)->count(),
            'noted' => Widened::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Widened::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** Only fillable keys: create(). */
    public function narrowKept(string $code): JsonResponse
    {
        Narrow::create(['label' => $code, 'note' => 'n']);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable`: new Model([..]) and save(). */
    public function narrowNew(string $code): JsonResponse
    {
        $row = new Narrow(['label' => $code, 'rank' => 7]);
        $row->save();

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable`: firstOrNew()'s values. */
    public function narrowFirstOrNew(string $code): JsonResponse
    {
        $row = Narrow::firstOrNew(['label' => $code], ['note' => 'n', 'rank' => 7]);
        $row->save();

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable`: firstOrCreate()'s values. */
    public function narrowFirstOrCreate(string $code): JsonResponse
    {
        Narrow::firstOrCreate(['label' => $code], ['note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable`: updateOrCreate() that creates. */
    public function narrowInserted(string $code): JsonResponse
    {
        Narrow::updateOrCreate(['label' => $code], ['note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable`: updateOrCreate() that updates. */
    public function narrowUpserted(string $code): JsonResponse
    {
        Narrow::updateOrCreate(['label' => $code], ['note' => 'n', 'rank' => 7]);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable` in firstOrCreate()'s find, which keeps it. */
    public function narrowSought(string $code): JsonResponse
    {
        Narrow::firstOrCreate(['label' => $code, 'rank' => 7], ['note' => 'n']);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable` in updateOrCreate()'s find, which keeps it. */
    public function narrowSoughtUpdate(string $code): JsonResponse
    {
        Narrow::updateOrCreate(['label' => $code, 'rank' => 7], ['note' => 'n']);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable` in firstOrNew()'s find, which keeps it. */
    public function narrowSoughtNew(string $code): JsonResponse
    {
        $row = Narrow::firstOrNew(['label' => $code, 'rank' => 7], ['note' => 'n']);
        $row->save();

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable`, from a local variable. */
    public function narrowLocal(string $code): JsonResponse
    {
        $rank = strlen($code);
        Narrow::create(['label' => $code, 'rank' => $rank]);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable`, whose value writes a row. */
    public function narrowComputed(string $code): JsonResponse
    {
        Narrow::create(['label' => $code, 'rank' => Ranks::next($code)]);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
            'side' => Stamped::where('label', $code)->count(),
        ]);
    }

    /** A key outside `$fillable`: forceFill() keeps it. */
    public function narrowForced(string $code): JsonResponse
    {
        $row = Narrow::where('label', $code)->firstOrFail();
        $row->forceFill(['rank' => 7])->saveQuietly();

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable`: forceCreate() keeps it. */
    public function narrowForceCreate(string $code): JsonResponse
    {
        Narrow::forceCreate(['label' => $code, 'rank' => 7]);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable`: a query's update([..]) keeps it. */
    public function narrowMass(string $code): JsonResponse
    {
        Narrow::where('label', $code)->update(['rank' => 7]);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key outside `$fillable`: an assignment keeps it. */
    public function narrowSet(string $code): JsonResponse
    {
        $row = Narrow::where('label', $code)->firstOrFail();
        $row->rank = 7;
        $row->save();

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** Create() with an array the code builds. */
    public function narrowArray(string $code): JsonResponse
    {
        $values = ['label' => $code, 'rank' => 7];
        Narrow::create($values);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** Update() with an array the code builds. */
    public function narrowUpdateArray(string $code): JsonResponse
    {
        $row = Narrow::where('label', $code)->firstOrFail();
        $values = ['note' => 'n', 'rank' => 7];
        $row->update($values);

        return response()->json([
            'rows' => Narrow::where('label', $code)->count(),
            'noted' => Narrow::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Narrow::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** A key the table hasn't got, on a model with `$guarded`. */
    public function fencedGhost(string $code): JsonResponse
    {
        Fenced::create(['label' => $code, 'ghost' => 7]);

        return response()->json([
            'rows' => Fenced::where('label', $code)->count(),
            'noted' => Fenced::where('label', $code)->where('note', 'n')->count(),
            'ranked' => Fenced::where('label', $code)->where('rank', 7)->count(),
        ]);
    }

    /** Nothing guarded: create() with every column. */
    public function openKeyed(string $code): JsonResponse
    {
        Stamped::create(['label' => $code, 'hits' => 7]);

        return response()->json([
            'rows' => Stamped::where('label', $code)->count(),
            'created' => Stamped::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Stamped::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }
}
