<?php

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\App;

class SetTurkish
{
    public function handle(Request $request, Closure $next)
    {
        App::setLocale('tr');

        return $next($request);
    }
}
