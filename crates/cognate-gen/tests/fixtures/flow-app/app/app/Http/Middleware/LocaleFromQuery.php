<?php

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\App;

/** Every request's language: `?hl=` first, then the browser's preference. */
class LocaleFromQuery
{
    public const KNOWN = ['en', 'de'];

    public function handle(Request $request, Closure $next): mixed
    {
        $hl = $request->query('hl') ?? $request->query('language');
        $remember = $request->hasSession();

        if (is_string($hl) && in_array($hl, self::KNOWN, true)) {
            if ($remember) {
                $request->session()->put('hl', $hl);
            }
        } else {
            $hl = ($remember ? $request->session()->get('hl') : null) ?? $request->getPreferredLanguage(self::KNOWN);
        }

        if (in_array($hl, self::KNOWN, true)) {
            App::setLocale($hl);
        }

        return $next($request);
    }
}
