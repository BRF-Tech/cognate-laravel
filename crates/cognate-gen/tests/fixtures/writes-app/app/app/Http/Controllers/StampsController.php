<?php

namespace App\Http\Controllers;

use App\Models\Asked;
use App\Models\Child;
use App\Models\Plain;
use App\Models\Renamed;
use App\Models\Stamped;
use App\Models\Switched;
use App\Models\Traited;
use App\Models\Uncreated;
use App\Models\Undated;
use Illuminate\Http\JsonResponse;

class StampsController
{
    /** Timestamps on: create(). */
    public function stampedCreate(string $code): JsonResponse
    {
        Stamped::create(['label' => $code, 'hits' => 1]);

        return response()->json([
            'rows' => Stamped::where('label', $code)->count(),
            'created' => Stamped::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Stamped::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** Timestamps on: update([..]) of a found model. */
    public function stampedUpdate(string $code): JsonResponse
    {
        $row = Stamped::where('label', $code)->firstOrFail();
        $row->update(['hits' => 2]);

        return response()->json([
            'rows' => Stamped::where('label', $code)->count(),
            'created' => Stamped::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Stamped::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** Timestamps on: save() of a found model. */
    public function stampedSave(string $code): JsonResponse
    {
        $row = Stamped::where('label', $code)->firstOrFail();
        $row->hits = 2;
        $row->save();

        return response()->json([
            'rows' => Stamped::where('label', $code)->count(),
            'created' => Stamped::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Stamped::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** Timestamps on: new Model([..]) and save(). */
    public function stampedNew(string $code): JsonResponse
    {
        $row = new Stamped(['label' => $code, 'hits' => 1]);
        $row->save();

        return response()->json([
            'rows' => Stamped::where('label', $code)->count(),
            'created' => Stamped::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Stamped::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** Timestamps on: firstOrNew() and save(). */
    public function stampedFirstOrNew(string $code): JsonResponse
    {
        $row = Stamped::firstOrNew(['label' => $code], ['hits' => 1]);
        $row->save();

        return response()->json([
            'rows' => Stamped::where('label', $code)->count(),
            'created' => Stamped::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Stamped::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** Timestamps on: firstOrCreate() that creates. */
    public function stampedFirstOrCreate(string $code): JsonResponse
    {
        Stamped::firstOrCreate(['label' => $code], ['hits' => 1]);

        return response()->json([
            'rows' => Stamped::where('label', $code)->count(),
            'created' => Stamped::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Stamped::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** Timestamps on: updateOrCreate() that creates. */
    public function stampedInserted(string $code): JsonResponse
    {
        Stamped::updateOrCreate(['label' => $code], ['hits' => 1]);

        return response()->json([
            'rows' => Stamped::where('label', $code)->count(),
            'created' => Stamped::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Stamped::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** Timestamps on: updateOrCreate() that updates. */
    public function stampedUpserted(string $code): JsonResponse
    {
        Stamped::updateOrCreate(['label' => $code], ['hits' => 2]);

        return response()->json([
            'rows' => Stamped::where('label', $code)->count(),
            'created' => Stamped::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Stamped::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** Timestamps on: increment() of a found model. */
    public function stampedIncrement(string $code): JsonResponse
    {
        $row = Stamped::where('label', $code)->firstOrFail();
        $row->increment('hits');

        return response()->json([
            'rows' => Stamped::where('label', $code)->count(),
            'created' => Stamped::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Stamped::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** Timestamps on: forceFill([..])->saveQuietly(). */
    public function stampedForced(string $code): JsonResponse
    {
        $row = Stamped::where('label', $code)->firstOrFail();
        $row->forceFill(['hits' => 2])->saveQuietly();

        return response()->json([
            'rows' => Stamped::where('label', $code)->count(),
            'created' => Stamped::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Stamped::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** Timestamps on: a query's update([..]). */
    public function stampedMass(string $code): JsonResponse
    {
        Stamped::where('label', $code)->update(['hits' => 2]);

        return response()->json([
            'rows' => Stamped::where('label', $code)->count(),
            'created' => Stamped::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Stamped::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false`: create(). */
    public function plainCreate(string $code): JsonResponse
    {
        Plain::create(['label' => $code, 'hits' => 1]);

        return response()->json([
            'rows' => Plain::where('label', $code)->count(),
            'created' => Plain::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Plain::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false`: update([..]) of a found model. */
    public function plainUpdate(string $code): JsonResponse
    {
        $row = Plain::where('label', $code)->firstOrFail();
        $row->update(['hits' => 2]);

        return response()->json([
            'rows' => Plain::where('label', $code)->count(),
            'created' => Plain::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Plain::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false`: save() of a found model. */
    public function plainSave(string $code): JsonResponse
    {
        $row = Plain::where('label', $code)->firstOrFail();
        $row->hits = 2;
        $row->save();

        return response()->json([
            'rows' => Plain::where('label', $code)->count(),
            'created' => Plain::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Plain::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false`: new Model([..]) and save(). */
    public function plainNew(string $code): JsonResponse
    {
        $row = new Plain(['label' => $code, 'hits' => 1]);
        $row->save();

        return response()->json([
            'rows' => Plain::where('label', $code)->count(),
            'created' => Plain::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Plain::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false`: firstOrNew() and save(). */
    public function plainFirstOrNew(string $code): JsonResponse
    {
        $row = Plain::firstOrNew(['label' => $code], ['hits' => 1]);
        $row->save();

        return response()->json([
            'rows' => Plain::where('label', $code)->count(),
            'created' => Plain::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Plain::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false`: firstOrCreate() that creates. */
    public function plainFirstOrCreate(string $code): JsonResponse
    {
        Plain::firstOrCreate(['label' => $code], ['hits' => 1]);

        return response()->json([
            'rows' => Plain::where('label', $code)->count(),
            'created' => Plain::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Plain::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false`: updateOrCreate() that creates. */
    public function plainInserted(string $code): JsonResponse
    {
        Plain::updateOrCreate(['label' => $code], ['hits' => 1]);

        return response()->json([
            'rows' => Plain::where('label', $code)->count(),
            'created' => Plain::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Plain::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false`: updateOrCreate() that updates. */
    public function plainUpserted(string $code): JsonResponse
    {
        Plain::updateOrCreate(['label' => $code], ['hits' => 2]);

        return response()->json([
            'rows' => Plain::where('label', $code)->count(),
            'created' => Plain::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Plain::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false`: increment() of a found model. */
    public function plainIncrement(string $code): JsonResponse
    {
        $row = Plain::where('label', $code)->firstOrFail();
        $row->increment('hits');

        return response()->json([
            'rows' => Plain::where('label', $code)->count(),
            'created' => Plain::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Plain::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false`: forceFill([..])->saveQuietly(). */
    public function plainForced(string $code): JsonResponse
    {
        $row = Plain::where('label', $code)->firstOrFail();
        $row->forceFill(['hits' => 2])->saveQuietly();

        return response()->json([
            'rows' => Plain::where('label', $code)->count(),
            'created' => Plain::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Plain::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false`: a query's update([..]). */
    public function plainMass(string $code): JsonResponse
    {
        Plain::where('label', $code)->update(['hits' => 2]);

        return response()->json([
            'rows' => Plain::where('label', $code)->count(),
            'created' => Plain::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Plain::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT = null`: create(). */
    public function undatedCreate(string $code): JsonResponse
    {
        Undated::create(['label' => $code, 'hits' => 1]);

        return response()->json([
            'rows' => Undated::where('label', $code)->count(),
            'created' => Undated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Undated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT = null`: update([..]) of a found model. */
    public function undatedUpdate(string $code): JsonResponse
    {
        $row = Undated::where('label', $code)->firstOrFail();
        $row->update(['hits' => 2]);

        return response()->json([
            'rows' => Undated::where('label', $code)->count(),
            'created' => Undated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Undated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT = null`: save() of a found model. */
    public function undatedSave(string $code): JsonResponse
    {
        $row = Undated::where('label', $code)->firstOrFail();
        $row->hits = 2;
        $row->save();

        return response()->json([
            'rows' => Undated::where('label', $code)->count(),
            'created' => Undated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Undated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT = null`: new Model([..]) and save(). */
    public function undatedNew(string $code): JsonResponse
    {
        $row = new Undated(['label' => $code, 'hits' => 1]);
        $row->save();

        return response()->json([
            'rows' => Undated::where('label', $code)->count(),
            'created' => Undated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Undated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT = null`: firstOrNew() and save(). */
    public function undatedFirstOrNew(string $code): JsonResponse
    {
        $row = Undated::firstOrNew(['label' => $code], ['hits' => 1]);
        $row->save();

        return response()->json([
            'rows' => Undated::where('label', $code)->count(),
            'created' => Undated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Undated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT = null`: firstOrCreate() that creates. */
    public function undatedFirstOrCreate(string $code): JsonResponse
    {
        Undated::firstOrCreate(['label' => $code], ['hits' => 1]);

        return response()->json([
            'rows' => Undated::where('label', $code)->count(),
            'created' => Undated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Undated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT = null`: updateOrCreate() that creates. */
    public function undatedInserted(string $code): JsonResponse
    {
        Undated::updateOrCreate(['label' => $code], ['hits' => 1]);

        return response()->json([
            'rows' => Undated::where('label', $code)->count(),
            'created' => Undated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Undated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT = null`: updateOrCreate() that updates. */
    public function undatedUpserted(string $code): JsonResponse
    {
        Undated::updateOrCreate(['label' => $code], ['hits' => 2]);

        return response()->json([
            'rows' => Undated::where('label', $code)->count(),
            'created' => Undated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Undated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT = null`: increment() of a found model. */
    public function undatedIncrement(string $code): JsonResponse
    {
        $row = Undated::where('label', $code)->firstOrFail();
        $row->increment('hits');

        return response()->json([
            'rows' => Undated::where('label', $code)->count(),
            'created' => Undated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Undated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT = null`: forceFill([..])->saveQuietly(). */
    public function undatedForced(string $code): JsonResponse
    {
        $row = Undated::where('label', $code)->firstOrFail();
        $row->forceFill(['hits' => 2])->saveQuietly();

        return response()->json([
            'rows' => Undated::where('label', $code)->count(),
            'created' => Undated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Undated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT = null`: a query's update([..]). */
    public function undatedMass(string $code): JsonResponse
    {
        Undated::where('label', $code)->update(['hits' => 2]);

        return response()->json([
            'rows' => Undated::where('label', $code)->count(),
            'created' => Undated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Undated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `CREATED_AT = null`: create(). */
    public function uncreatedCreate(string $code): JsonResponse
    {
        Uncreated::create(['label' => $code, 'hits' => 1]);

        return response()->json([
            'rows' => Uncreated::where('label', $code)->count(),
            'created' => Uncreated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Uncreated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `CREATED_AT = null`: update([..]) of a found model. */
    public function uncreatedUpdate(string $code): JsonResponse
    {
        $row = Uncreated::where('label', $code)->firstOrFail();
        $row->update(['hits' => 2]);

        return response()->json([
            'rows' => Uncreated::where('label', $code)->count(),
            'created' => Uncreated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Uncreated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `CREATED_AT = null`: new Model([..]) and save(). */
    public function uncreatedNew(string $code): JsonResponse
    {
        $row = new Uncreated(['label' => $code, 'hits' => 1]);
        $row->save();

        return response()->json([
            'rows' => Uncreated::where('label', $code)->count(),
            'created' => Uncreated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Uncreated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `CREATED_AT = null`: updateOrCreate() that creates. */
    public function uncreatedInserted(string $code): JsonResponse
    {
        Uncreated::updateOrCreate(['label' => $code], ['hits' => 1]);

        return response()->json([
            'rows' => Uncreated::where('label', $code)->count(),
            'created' => Uncreated::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Uncreated::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** The app's trait turns the timestamps off: create(). */
    public function traitedCreate(string $code): JsonResponse
    {
        Traited::create(['label' => $code, 'hits' => 1]);

        return response()->json([
            'rows' => Traited::where('label', $code)->count(),
            'created' => Traited::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Traited::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** The app's trait turns the timestamps off: update([..]) of a found model. */
    public function traitedUpdate(string $code): JsonResponse
    {
        $row = Traited::where('label', $code)->firstOrFail();
        $row->update(['hits' => 2]);

        return response()->json([
            'rows' => Traited::where('label', $code)->count(),
            'created' => Traited::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Traited::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** The app's trait turns the timestamps off: save() of a found model. */
    public function traitedSave(string $code): JsonResponse
    {
        $row = Traited::where('label', $code)->firstOrFail();
        $row->hits = 2;
        $row->save();

        return response()->json([
            'rows' => Traited::where('label', $code)->count(),
            'created' => Traited::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Traited::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false` in the app's parent class: create(). */
    public function childCreate(string $code): JsonResponse
    {
        Child::create(['label' => $code, 'hits' => 1]);

        return response()->json([
            'rows' => Child::where('label', $code)->count(),
            'created' => Child::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Child::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false` in the app's parent class: update([..]) of a found model. */
    public function childUpdate(string $code): JsonResponse
    {
        $row = Child::where('label', $code)->firstOrFail();
        $row->update(['hits' => 2]);

        return response()->json([
            'rows' => Child::where('label', $code)->count(),
            'created' => Child::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Child::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `$timestamps = false` in the app's parent class: save() of a found model. */
    public function childSave(string $code): JsonResponse
    {
        $row = Child::where('label', $code)->firstOrFail();
        $row->hits = 2;
        $row->save();

        return response()->json([
            'rows' => Child::where('label', $code)->count(),
            'created' => Child::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Child::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT` names another column: create(). */
    public function renamedCreate(string $code): JsonResponse
    {
        Renamed::create(['label' => $code, 'hits' => 1]);

        return response()->json([
            'rows' => Renamed::where('label', $code)->count(),
            'created' => Renamed::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Renamed::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT` names another column: update([..]) of a found model. */
    public function renamedUpdate(string $code): JsonResponse
    {
        $row = Renamed::where('label', $code)->firstOrFail();
        $row->update(['hits' => 2]);

        return response()->json([
            'rows' => Renamed::where('label', $code)->count(),
            'created' => Renamed::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Renamed::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT` names another column: increment() of a found model. */
    public function renamedIncrement(string $code): JsonResponse
    {
        $row = Renamed::where('label', $code)->firstOrFail();
        $row->increment('hits');

        return response()->json([
            'rows' => Renamed::where('label', $code)->count(),
            'created' => Renamed::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Renamed::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `UPDATED_AT` names another column: a query's update([..]). */
    public function renamedMass(string $code): JsonResponse
    {
        Renamed::where('label', $code)->update(['hits' => 2]);

        return response()->json([
            'rows' => Renamed::where('label', $code)->count(),
            'created' => Renamed::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Renamed::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `usesTimestamps()` of the app's: create(). */
    public function askedCreate(string $code): JsonResponse
    {
        Asked::create(['label' => $code, 'hits' => 1]);

        return response()->json([
            'rows' => Asked::where('label', $code)->count(),
            'created' => Asked::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Asked::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `usesTimestamps()` of the app's: update([..]) of a found model. */
    public function askedUpdate(string $code): JsonResponse
    {
        $row = Asked::where('label', $code)->firstOrFail();
        $row->update(['hits' => 2]);

        return response()->json([
            'rows' => Asked::where('label', $code)->count(),
            'created' => Asked::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Asked::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `usesTimestamps()` of the app's: increment() of a found model. */
    public function askedIncrement(string $code): JsonResponse
    {
        $row = Asked::where('label', $code)->firstOrFail();
        $row->increment('hits');

        return response()->json([
            'rows' => Asked::where('label', $code)->count(),
            'created' => Asked::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Asked::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** `usesTimestamps()` of the app's: a query's update([..]). */
    public function askedMass(string $code): JsonResponse
    {
        Asked::where('label', $code)->update(['hits' => 2]);

        return response()->json([
            'rows' => Asked::where('label', $code)->count(),
            'created' => Asked::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Asked::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** A method turns the timestamps off: create(). */
    public function switchedCreate(string $code): JsonResponse
    {
        Switched::create(['label' => $code, 'hits' => 1]);

        return response()->json([
            'rows' => Switched::where('label', $code)->count(),
            'created' => Switched::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Switched::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }

    /** A method turns the timestamps off: update([..]) of a found model. */
    public function switchedUpdate(string $code): JsonResponse
    {
        $row = Switched::where('label', $code)->firstOrFail();
        $row->update(['hits' => 2]);

        return response()->json([
            'rows' => Switched::where('label', $code)->count(),
            'created' => Switched::where('label', $code)->whereNotNull('created_at')->count(),
            'updated' => Switched::where('label', $code)->whereNotNull('updated_at')->count(),
        ]);
    }
}
