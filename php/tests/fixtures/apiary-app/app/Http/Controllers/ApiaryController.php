<?php

namespace App\Http\Controllers;

use App\Models\Apiary;
use App\Models\Hive;
use App\Models\Inspection;
use App\Models\Note;
use Illuminate\Http\JsonResponse;
use Illuminate\Support\Facades\DB;
use RuntimeException;

/**
 * stancl's tenancy() is one per request: a tenant that openApiary() initializes stays
 * initialized after it returns, for its caller and for the rest of the request.
 */
class ApiaryController
{
    /** The method's own response, returned as it is. */
    public function hives(string $apiary)
    {
        return $this->openApiary($apiary);
    }

    /**
     * A write after the call: it goes to the apiary's `inspections`, not to the central table of
     * the same name.
     */
    public function inspect(string $apiary)
    {
        $response = $this->openApiary($apiary);
        Inspection::create(['hive' => 1, 'note' => 'calm']);

        return $response;
    }

    /** The call as a statement of its own, then a table only the apiary's schema has. */
    public function note(string $apiary)
    {
        $this->openApiary($apiary);
        Note::create(['text' => 'visited']);

        return response()->json(['notes' => Note::query()->count()]);
    }

    /** Through two methods: the tenant goes back to each caller. */
    public function round(string $apiary)
    {
        $response = $this->startRound($apiary);
        Note::create(['text' => 'round']);

        return $response;
    }

    /** In a transaction's callback: the generated code doesn't carry the tenant out of it. */
    public function batch(string $apiary)
    {
        return DB::transaction(fn () => $this->openApiary($apiary));
    }

    /** In a `try` block: the generated code doesn't carry the tenant out of it. */
    public function guarded(string $apiary)
    {
        try {
            $response = $this->openApiary($apiary);
        } catch (RuntimeException $e) {
            abort(500);
        }

        return $response;
    }

    /** In an `if` whose block goes on to the code after it. */
    public function maybe(string $apiary)
    {
        if ($apiary !== 'none') {
            $this->openApiary($apiary);
        }
        Note::create(['text' => 'maybe']);

        return response()->noContent();
    }

    /** In tenancy()->central()'s callback: stancl keeps the tenant only when none was there. */
    public function central(string $apiary)
    {
        return tenancy()->central(fn () => $this->openApiary($apiary));
    }

    /**
     * A method that initializes the tenant inside DB::transaction()'s callback: stancl keeps it
     * after the transaction, for the caller's write.
     */
    public function ledger(string $apiary)
    {
        $response = $this->openInTransaction($apiary);
        Note::create(['text' => 'ledger']);

        return $response;
    }

    /**
     * A method that initializes the tenant inside tenancy()->central()'s callback: with no tenant
     * before it, stancl keeps that one after central(), for the caller's write.
     */
    public function visit(string $apiary)
    {
        $response = $this->openFromCentral($apiary);
        Note::create(['text' => 'visit']);

        return $response;
    }

    /** A call that may start a tenant inside the argument of another one, below its top. */
    public function twice(string $apiary)
    {
        return $this->openApiary($apiary === 'north' ? $this->pick($apiary) : $apiary);
    }

    private function openInTransaction(string $apiary): JsonResponse
    {
        return DB::transaction(function () use ($apiary) {
            $found = Apiary::find($apiary);
            abort_if($found === null, 404);

            tenancy()->initialize($found);

            return response()->json([
                'apiary' => $found->getTenantKey(),
                'hives' => Hive::query()->count(),
            ]);
        });
    }

    private function openFromCentral(string $apiary): JsonResponse
    {
        return tenancy()->central(function () use ($apiary) {
            $found = Apiary::find($apiary);
            abort_if($found === null, 404);

            tenancy()->initialize($found);

            return response()->json([
                'apiary' => $found->getTenantKey(),
                'hives' => Hive::query()->count(),
            ]);
        });
    }

    /** Starts the tenant, then gives back the key it was given. */
    private function pick(string $apiary): string
    {
        $this->openApiary($apiary);

        return $apiary;
    }

    private function startRound(string $apiary): JsonResponse
    {
        $response = $this->openApiary($apiary);
        Inspection::create(['hive' => 2, 'note' => 'round']);

        return $response;
    }

    private function openApiary(string $apiary): JsonResponse
    {
        $found = Apiary::find($apiary);
        abort_if($found === null, 404);

        tenancy()->initialize($found);

        return response()->json([
            'apiary' => $found->getTenantKey(),
            'hives' => Hive::query()->count(),
        ]);
    }
}
