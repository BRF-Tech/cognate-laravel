<?php

use App\Http\Middleware\SetTurkish;
use App\Models\Note;
use Illuminate\Support\Facades\Route;

Route::get('/', function () {
    return 'Errors app';
});

Route::get('/missing', function () {
    abort(404);
});

Route::get('/forbidden', function () {
    abort(403, 'No entry here');
});

Route::get('/forbidden-plain', function () {
    abort(403);
});

Route::get('/unauthorized', function () {
    abort(401);
});

Route::get('/payment', function () {
    abort(402);
});

Route::get('/too-many', function () {
    abort(429);
});

Route::get('/teapot', function () {
    abort(418);
});

Route::get('/boom', function () {
    abort(500);
});

Route::get('/unavailable', function () {
    abort(503);
});

Route::get('/notes/{note}', function (Note $note) {
    return $note->title;
});

Route::post('/notes', function () {
    return 'stored';
});

Route::middleware(SetTurkish::class)->group(function () {
    Route::get('/tr/missing', function () {
        abort(404);
    });

    Route::get('/tr/forbidden', function () {
        abort(403, 'No entry here');
    });

    Route::get('/tr/boom', function () {
        abort(500);
    });
});
