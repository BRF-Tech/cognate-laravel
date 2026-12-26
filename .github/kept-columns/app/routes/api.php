<?php

use App\Http\Controllers\KeeperController;
use App\Http\Controllers\LanternController;
use App\Http\Controllers\LeaseController;
use Illuminate\Support\Facades\Route;

Route::put('keepers/{keeper}', [KeeperController::class, 'update']);
Route::post('keepers/{keeper}/name', [KeeperController::class, 'name']);
Route::get('leases', [LeaseController::class, 'index']);
Route::put('leases/{lease}', [LeaseController::class, 'update']);
Route::get('lanterns', [LanternController::class, 'index']);
Route::post('lanterns/named', [LanternController::class, 'named']);
Route::post('lanterns/lit', [LanternController::class, 'lit']);
Route::put('lanterns/{lantern}/name', [LanternController::class, 'name']);
Route::put('lanterns/{lantern}/spare', [LanternController::class, 'spare']);
Route::post('lanterns/{lantern}/active', [LanternController::class, 'active']);
Route::put('lanterns/{lantern}', [LanternController::class, 'update']);
Route::put('lanterns/{lantern}/whole', [LanternController::class, 'whole']);
Route::post('lanterns/{lantern}/set', [LanternController::class, 'set']);
