<?php

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;

class WrittenCode
{
    public function handle(Request $request, Closure $next)
    {
        if (! in_array($request->query('code'), ['1e1'])) {
            abort(403);
        }

        return $next($request);
    }
}
