<?php

use Illuminate\Foundation\Application;
use Illuminate\Foundation\Configuration\Exceptions;
use Illuminate\Foundation\Configuration\Middleware;

return Application::configure(basePath: dirname(__DIR__))
    ->withRouting(
        web: __DIR__.'/../routes/web.php',
        api: __DIR__.'/../routes/api.php',
    )
    ->withMiddleware(function (Middleware $middleware): void {
        // php-session-csrf: the CSRF configuration the generator reads: a path it lets through, and requests
        // from the same site (Sec-Fetch-Site: same-site) let through too.
        $middleware->preventRequestForgery(except: ['hooks/*'], allowSameSite: true);
    })
    ->withExceptions(function (Exceptions $exceptions): void {
        //
    })
    ->create();
