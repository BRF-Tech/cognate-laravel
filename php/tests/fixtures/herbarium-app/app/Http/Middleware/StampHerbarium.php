<?php

declare(strict_types=1);

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

/**
 * After the request, says in a header whether it ended in a tenant: one the controller's own
 * method started stays initialized for the rest of the request.
 */
class StampHerbarium
{
    public function handle(Request $request, Closure $next): Response
    {
        $response = $next($request);

        $response->headers->set('X-Herbarium', tenancy()->initialized ? 'tenant' : 'central');

        return $response;
    }
}
