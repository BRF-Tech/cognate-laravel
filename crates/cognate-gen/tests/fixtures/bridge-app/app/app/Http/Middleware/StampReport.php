<?php

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class StampReport
{
    public function handle(Request $request, Closure $next): Response
    {
        $response = $next($request);
        $response->headers->set('X-Report', 'stamped');
        $response->headers->set('X-Report-Trace', 'kept', false);
        $response->headers->remove('X-Powered-By');

        return $response;
    }
}
