<?php

namespace App\Http\Middleware;

use App\Models\Lantern;
use Closure;
use Illuminate\Http\Request;

class LastLanternLast
{
    public function handle(Request $request, Closure $next)
    {
        $first = Lantern::query()->orderBy('id', $request->query('dir'))->first();
        if (! $first) {
            abort(404);
        }
        if ($first->id === 4) {
            abort(409);
        }

        return $next($request);
    }
}
