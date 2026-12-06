<?php

namespace App\Http\Controllers;

use App\Services\Flora\Taxon;
use Illuminate\Http\JsonResponse;

class TaxonController
{
    /** A taxon, 404 with a message for an unknown code. */
    public function show(string $code): JsonResponse
    {
        $taxon = $this->resolveTaxon($code);
        if ($taxon === null) {
            abort(404, 'No such taxon.');
        }

        return response()->json([
            'code' => $taxon->code,
            'name' => $taxon->binomial(),
            'fern' => $taxon->isFern(),
        ]);
    }

    /** Whether a code is known, without an error for an unknown one. */
    public function peek(string $code): JsonResponse
    {
        $taxon = $this->resolveTaxon($code);

        return response()->json([
            'known' => $taxon !== null,
            'name' => $taxon?->binomial(),
        ]);
    }

    /** The object passed on to another of the controller's methods. */
    public function loan(string $code, int $sheets): JsonResponse
    {
        $taxon = $this->resolveTaxon($code);
        abort_if($taxon === null, 404);

        return response()->json([
            'code' => $taxon->code,
            'sheets' => $this->allowed($taxon, $sheets),
        ]);
    }

    /** The object as a condition: PHP's objects are true, null is false. */
    public function badge(string $code): JsonResponse
    {
        $taxon = $this->resolveTaxon($code);
        if ($taxon) {
            return response()->json(['badge' => 'listed']);
        }

        return response()->json(['badge' => 'unlisted']);
    }

    private function resolveTaxon(string $code): ?Taxon
    {
        return Taxon::find($code);
    }

    private function allowed(Taxon $taxon, int $sheets): int
    {
        return $taxon->loanLimit($sheets);
    }
}
