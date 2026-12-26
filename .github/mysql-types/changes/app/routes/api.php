<?php

use App\Http\Controllers\LanternController;
use App\Http\Controllers\SortedController;
use App\Http\Middleware\LastLanternLast;
use App\Http\Middleware\ListedCode;
use Illuminate\Support\Facades\Route;

Route::get('lanterns', [LanternController::class, 'index']);
Route::post('lanterns/named', [LanternController::class, 'named']);
Route::put('lanterns/{lantern}', [LanternController::class, 'update']);
Route::put('lanterns/{lantern}/whole', [LanternController::class, 'whole']);
Route::post('lanterns/{lantern}/set', [LanternController::class, 'set']);

Route::get('sorted/asked', [SortedController::class, 'asked']);
Route::get('sorted/falling', [SortedController::class, 'falling']);
Route::get('sorted/capitals', [SortedController::class, 'capitals']);
Route::get('sorted/rising', [SortedController::class, 'rising']);
Route::get('sorted/down', [SortedController::class, 'down']);
Route::get('sorted/missing', [SortedController::class, 'missing']);
Route::get('sorted/guarded', [SortedController::class, 'passed'])->middleware(LastLanternLast::class);
Route::get('listed/asked', [SortedController::class, 'listed']);
Route::get('listed/one', [SortedController::class, 'listedOne']);
Route::get('listed/strict', [SortedController::class, 'listedStrict']);
Route::get('listed/loose', [SortedController::class, 'listedLoose']);
Route::get('listed/mixed', [SortedController::class, 'listedMixed']);
Route::get('listed/once', [SortedController::class, 'listedOnce']);
Route::get('listed/guarded', [SortedController::class, 'passed'])->middleware(ListedCode::class);

$status = 308;
Route::redirect('moved/computed', '/elsewhere', $status);
Route::redirect('moved/written', '/elsewhere', 307);
Route::redirect('moved/plain', '/elsewhere');
