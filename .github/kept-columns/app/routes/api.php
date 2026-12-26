<?php

use App\Http\Controllers\KeeperController;
use App\Http\Controllers\LanternController;
use App\Http\Controllers\TagController;
use Illuminate\Support\Facades\Route;

Route::put('keepers/{keeper}', [KeeperController::class, 'update']);
Route::post('keepers/{keeper}/name', [KeeperController::class, 'name']);
Route::get('lanterns', [LanternController::class, 'index']);
Route::post('lanterns/named', [LanternController::class, 'named']);
Route::post('lanterns/lit', [LanternController::class, 'lit']);
Route::put('lanterns/{lantern}/name', [LanternController::class, 'name']);
Route::put('lanterns/{lantern}/spare', [LanternController::class, 'spare']);
Route::post('lanterns/{lantern}/active', [LanternController::class, 'active']);
Route::put('lanterns/{lantern}', [LanternController::class, 'update']);
Route::put('lanterns/{lantern}/whole', [LanternController::class, 'whole']);
Route::post('lanterns/{lantern}/set', [LanternController::class, 'set']);
Route::get('tags/lantern', [TagController::class, 'withLantern']);
Route::get('tags/{tag}/lantern/loaded', [TagController::class, 'loadLantern']);
Route::get('tags/{tag}/lantern', [TagController::class, 'lantern']);
Route::get('tags/keeper', [TagController::class, 'withKeeper']);
Route::get('tags/{tag}/keeper/loaded', [TagController::class, 'loadKeeper']);
Route::get('tags/{tag}/keeper', [TagController::class, 'keeper']);
Route::get('tags/crate', [TagController::class, 'withCrate']);
Route::get('tags/{tag}/crate/loaded', [TagController::class, 'loadCrate']);
Route::get('tags/{tag}/crate', [TagController::class, 'crate']);
Route::get('tags/match', [TagController::class, 'withMatch']);
Route::get('tags/{tag}/match/loaded', [TagController::class, 'loadMatch']);
Route::get('tags/{tag}/match', [TagController::class, 'match']);
Route::get('tags/parent', [TagController::class, 'withParent']);
Route::get('tags/{tag}/parent/loaded', [TagController::class, 'loadParent']);
Route::get('tags/{tag}/parent', [TagController::class, 'parent']);
Route::get('tags/holder', [TagController::class, 'withHolder']);
Route::get('tags/{tag}/holder/loaded', [TagController::class, 'loadHolder']);
Route::get('tags/{tag}/holder', [TagController::class, 'holder']);
Route::get('tags/shelf', [TagController::class, 'withShelf']);
Route::get('tags/{tag}/shelf/loaded', [TagController::class, 'loadShelf']);
Route::get('tags/{tag}/shelf', [TagController::class, 'shelf']);
