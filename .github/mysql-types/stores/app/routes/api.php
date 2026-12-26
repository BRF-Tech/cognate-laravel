<?php

use App\Http\Controllers\TideController;
use Illuminate\Support\Facades\Route;

Route::get('tides/{tide}', [TideController::class, 'show']);

// The cache in the database.
Route::get('cached/peers/{tide}', [TideController::class, 'peers']);
Route::get('cached/card/{tide}', [TideController::class, 'card']);
Route::post('cached/twice/{tide}', [TideController::class, 'twice']);
Route::post('cached/forget/{tide}', [TideController::class, 'forget']);

// The queue in the database.
Route::post('level', [TideController::class, 'level']);
Route::post('add', [TideController::class, 'add']);
Route::post('commit/{tide}', [TideController::class, 'commit']);
Route::post('undo/{tide}', [TideController::class, 'undo']);
