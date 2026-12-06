<?php

namespace App\Http\Controllers;

use App\Models\Herbarium;
use App\Models\Lookup;
use App\Models\Specimen;
use Illuminate\Http\JsonResponse;

/**
 * stancl's tenancy() is one per request: a tenant that openShelf() initializes stays
 * initialized after it returns, for its caller, for the middleware around the route and for the
 * rest of the request.
 */
class HerbariumController
{
    /** A herbarium's shelf, read in its schema by a private method that starts the tenant. */
    public function shelf(string $herbarium)
    {
        return $this->openShelf($herbarium);
    }

    /**
     * The same shelf, then a lookup written after the method returned: stancl keeps the tenant
     * initialized for the rest of the request, so the row goes to the herbarium's schema.
     */
    public function shelfLogged(string $herbarium)
    {
        $response = $this->openShelf($herbarium);
        Lookup::create(['page' => 'shelf']);

        return $response;
    }

    private function openShelf(string $herbarium): JsonResponse
    {
        $found = Herbarium::find($herbarium);
        abort_if($found === null, 404);

        tenancy()->initialize($found);

        return response()->json([
            'herbarium' => $found->getTenantKey(),
            'specimens' => Specimen::query()->count(),
        ]);
    }
}
