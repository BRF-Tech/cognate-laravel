<?php

use App\Http\Controllers\GlazeController;
use Illuminate\Support\Facades\Route;

// php-bound-values: each value bound as PHP binds it, in whereIn() / whereNotIn(), where() and writes.
Route::get('glazes/mixed', [GlazeController::class, 'mixed']);
Route::get('glazes/codes/{case}', [GlazeController::class, 'codes']);
Route::get('glazes/batches/{case}', [GlazeController::class, 'batches']);
Route::get('glazes/cones/{case}', [GlazeController::class, 'cones']);
Route::get('glazes/by-batch/{case}', [GlazeController::class, 'byBatch']);
Route::get('glazes/by-cone/{case}', [GlazeController::class, 'byCone']);
Route::post('glazes/{code}/refire', [GlazeController::class, 'refire']);
Route::post('glazes/{code}/rebatch', [GlazeController::class, 'rebatch']);
Route::post('glazes/retire/{case}', [GlazeController::class, 'retire']);
