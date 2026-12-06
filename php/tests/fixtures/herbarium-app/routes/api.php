<?php

use App\Http\Controllers\HerbariumController;
use App\Http\Controllers\TaxonController;
use App\Http\Middleware\StampHerbarium;
use Illuminate\Support\Facades\Route;

// A nullable value object one of the controller's methods returns: held, tested, read, passed on.
Route::get('taxa/{code}', [TaxonController::class, 'show']);
Route::get('taxa/{code}/peek', [TaxonController::class, 'peek']);
Route::get('taxa/{code}/loan/{sheets}', [TaxonController::class, 'loan']);
Route::get('taxa/{code}/badge', [TaxonController::class, 'badge']);

// A tenant one of the controller's methods starts: the middleware reads it after $next, and the
// caller of the second route writes in it after the call.
Route::middleware(StampHerbarium::class)->get('herbaria/{herbarium}/shelf', [HerbariumController::class, 'shelf']);
Route::post('herbaria/{herbarium}/shelf', [HerbariumController::class, 'shelfLogged']);
