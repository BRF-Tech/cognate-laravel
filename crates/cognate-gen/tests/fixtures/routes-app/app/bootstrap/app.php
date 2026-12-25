<?php

use Illuminate\Foundation\Application;
use Illuminate\Foundation\Configuration\Exceptions;
use Illuminate\Foundation\Configuration\Middleware;
use Illuminate\Support\Facades\Route;

return Application::configure(basePath: dirname(__DIR__))
    ->withRouting(using: function (): void {
        Route::group([], __DIR__.'/../routes/plain.php');
    })
    ->withMiddleware(function (Middleware $middleware): void {
        $middleware->trustProxies(at: ['10.0.0.0/8', '192.0.2.7']);
    })
    ->withExceptions(function (Exceptions $exceptions): void {
        $exceptions->dontFlash(['pin', 'card.cvc']);
    })->create();
