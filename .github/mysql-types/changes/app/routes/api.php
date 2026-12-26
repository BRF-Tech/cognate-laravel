<?php

use App\Http\Controllers\LanternController;
use App\Http\Controllers\LooseController;
use App\Http\Controllers\StrictController;
use Illuminate\Support\Facades\Route;

Route::get('lanterns', [LanternController::class, 'index']);
Route::post('lanterns/named', [LanternController::class, 'named']);
Route::put('lanterns/{lantern}', [LanternController::class, 'update']);
Route::put('lanterns/{lantern}/whole', [LanternController::class, 'whole']);
Route::post('lanterns/{lantern}/set', [LanternController::class, 'set']);
Route::post('loose', [LooseController::class, 'given']);
Route::post('loose/returned', [LooseController::class, 'returned']);
Route::post('loose/returnedOrNull', [LooseController::class, 'returnedOrNull']);
Route::post('strict', [StrictController::class, 'given']);
Route::post('strict/returned', [StrictController::class, 'returned']);
Route::post('strict/returnedOrNull', [StrictController::class, 'returnedOrNull']);
