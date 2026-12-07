<?php

namespace App\Http\Controllers;

use App\Models\Client;
use Illuminate\Http\Request;

abstract class DeskController
{
    /** The client must hold the scope; a wildcard scope holds them all. */
    protected function requireScope(Request $request, string $scope): void
    {
        /** @var Client|null $client */
        $client = $request->attributes->get('client');
        $scopes = $client?->scopes ?? [];

        if (! in_array('all', $scopes, true) && ! in_array($scope, $scopes, true)) {
            abort(403, "The '{$scope}' scope is required.");
        }
    }
}
