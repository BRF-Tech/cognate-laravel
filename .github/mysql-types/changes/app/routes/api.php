<?php

use App\Http\Controllers\LanternController;
use Illuminate\Support\Facades\Route;

Route::get('lanterns', [LanternController::class, 'index']);
Route::post('lanterns/named', [LanternController::class, 'named']);
Route::put('lanterns/{lantern}', [LanternController::class, 'update']);
Route::put('lanterns/{lantern}/whole', [LanternController::class, 'whole']);
Route::post('lanterns/{lantern}/set', [LanternController::class, 'set']);
