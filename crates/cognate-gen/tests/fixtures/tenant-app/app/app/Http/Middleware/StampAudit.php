<?php

declare(strict_types=1);

namespace App\Http\Middleware;

use App\Attributes\Audited;
use Closure;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

/** Names the response as audited; it carries an attribute of the app's own, which the generator doesn't read. */
#[Audited]
class StampAudit
{
    public function handle(Request $request, Closure $next): Response
    {
        $response = $next($request);
        $response->headers->set('X-Audit', 'seen');

        return $response;
    }
}
