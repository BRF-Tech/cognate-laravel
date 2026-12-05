<?php

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

class EnsureRole
{
    public function handle(Request $request, Closure $next, string $role, string $mode = 'strict'): Response
    {
        if ($request->header('X-Role') !== $role) {
            abort(403, "Only for {$role} ({$mode}).");
        }

        return $next($request);
    }
}
