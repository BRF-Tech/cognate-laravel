<?php

use App\Http\Controllers\SkyController;
use Illuminate\Foundation\Http\Middleware\PreventRequestForgery;
use Illuminate\Support\Facades\Route;

// php-session-csrf: the web pages of an observatory's night log. Every response of the `web` group carries
// PHP's session cookie and XSRF-TOKEN; every request that changes something is checked against
// the session's CSRF token (bootstrap/app.php: `hooks/*` let through, same-site requests too).
Route::get('/', [SkyController::class, 'index'])->name('sky');
Route::post('/observations', [SkyController::class, 'store'])->name('observations.store');
Route::get('/charts', [SkyController::class, 'chart'])->name('charts');
Route::get('/observers/leave', [SkyController::class, 'leave']);
Route::get('/observers/{observer}', [SkyController::class, 'remember'])->name('observers.remember');
Route::get('/whoami', [SkyController::class, 'whoami']);
Route::any('/beacon', [SkyController::class, 'beacon']);
Route::get('/notes/{text}', [SkyController::class, 'flash']);
Route::post('/hooks/{source}', [SkyController::class, 'hook']);
Route::post('/feeds/telescope', [SkyController::class, 'feed'])->withoutMiddleware(PreventRequestForgery::class);

// A group whose chain leaves the CSRF middleware out of every route in it.
Route::prefix('relays')->withoutMiddleware(PreventRequestForgery::class)->group(function () {
    Route::post('/north', [SkyController::class, 'relay']);
});

// A URI the code computes (config/observatory.php has none: `mirror`).
Route::post(config('observatory.mirror', 'mirror'), [SkyController::class, 'mirror'])->withoutMiddleware(PreventRequestForgery::class);
