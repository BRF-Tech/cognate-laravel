<?php

namespace App\Http\Controllers;

use App\Models\Glaze;
use Illuminate\Http\JsonResponse;

/**
 * php-bound-values: PHP binds each value after Connection::prepareBindings(): a null as SQL's NULL (so
 * `not in (.., NULL)` is never true), a bool as the integer 1 or 0, a float as its string; in
 * whereIn() and whereNotIn() lists (a list in the list is an error), in where() and in writes.
 * The values are array values (as a decoded request or a JSON column gives them), picked by the
 * route's {case}.
 */
class GlazeController
{
    /** Literal lists: an integer, and a null, among the values. */
    public function mixed(): JsonResponse
    {
        return response()->json([
            'in' => Glaze::query()->whereIn('code', ['CELADON', 7])->count(),
            'not_in_with_null' => Glaze::query()->whereNotIn('code', ['CELADON', null])->count(),
        ]);
    }

    /** Lists of codes, on a NOT NULL text column. */
    public function codes(string $case): JsonResponse
    {
        $lists = ['with-null' => ['CELADON', null], 'only-null' => [null]];
        $codes = $lists[$case];

        return response()->json([
            'in' => Glaze::query()->whereIn('code', $codes)->count(),
            'not_in' => Glaze::query()->whereNotIn('code', $codes)->count(),
        ]);
    }

    /** Lists of batches, on a nullable text column. */
    public function batches(string $case): JsonResponse
    {
        $lists = ['true' => [true], 'false-and-float' => [false, 2.0], 'nested' => [['1', '2']]];
        $batches = $lists[$case];

        return response()->json([
            'in' => Glaze::query()->whereIn('batch', $batches)->count(),
            'not_in' => Glaze::query()->whereNotIn('batch', $batches)->count(),
        ]);
    }

    /** Lists of cones, on an integer column. */
    public function cones(string $case): JsonResponse
    {
        $lists = ['with-null' => [6, null], 'bools-and-float' => [true, false, 10.0]];
        $cones = $lists[$case];

        return response()->json([
            'in' => Glaze::query()->whereIn('cone', $cones)->count(),
            'not_in' => Glaze::query()->whereNotIn('cone', $cones)->count(),
        ]);
    }

    /** where() with a value, on a nullable text column. */
    public function byBatch(string $case): JsonResponse
    {
        $values = ['true' => true, 'float' => 2.0];

        return response()->json([
            'codes' => Glaze::query()->where('batch', $values[$case])->orderBy('code')->pluck('code')->all(),
        ]);
    }

    /** where() with a value, on an integer column. */
    public function byCone(string $case): JsonResponse
    {
        $values = ['true' => true, 'text' => 'x'];

        return response()->json([
            'codes' => Glaze::query()->where('cone', $values[$case])->orderBy('code')->pluck('code')->all(),
        ]);
    }

    /** A model's write of false into an integer column; the glazes at cone 0 after it. */
    public function refire(string $code): JsonResponse
    {
        $settings = ['cone' => false];
        $glaze = Glaze::query()->where('code', $code)->firstOrFail();
        $glaze->update(['cone' => $settings['cone']]);

        return response()->json(['zero' => Glaze::query()->where('cone', 0)->count()]);
    }

    /** A model's write of false into a text column; the glazes of batch '0' after it. */
    public function rebatch(string $code): JsonResponse
    {
        $settings = ['batch' => false];
        $glaze = Glaze::query()->where('code', $code)->firstOrFail();
        $glaze->update(['batch' => $settings['batch']]);

        return response()->json(['zero' => Glaze::query()->where('batch', '0')->count()]);
    }

    /** A write: every glaze the list doesn't keep is retired. */
    public function retire(string $case): JsonResponse
    {
        $lists = ['with-null' => ['CELADON', null], 'one' => ['CELADON']];
        $retired = Glaze::query()->whereNotIn('code', $lists[$case])->update(['retired' => true]);

        return response()->json(['retired' => $retired]);
    }
}
