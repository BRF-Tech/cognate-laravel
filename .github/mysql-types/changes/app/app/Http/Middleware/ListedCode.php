<?php

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;

class ListedCode
{
    public function handle(Request $request, Closure $next)
    {
        if (! in_array($request->query('code'), ['1', 'a'], $request->query('strict') === 'yes')) {
            abort(403);
        }

        return $next($request);
    }
}
