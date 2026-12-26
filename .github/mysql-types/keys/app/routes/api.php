<?php

use App\Http\Controllers\ShopController;
use App\Http\Controllers\MooringController;
use Illuminate\Support\Facades\Route;

Route::get('shops/full', [ShopController::class, 'full']);
Route::get('shops/counted', [ShopController::class, 'counted']);
Route::get('owned', [ShopController::class, 'owned']);
Route::get('wrong', [ShopController::class, 'wrong']);
Route::post('made', [ShopController::class, 'make']);
Route::get('loaded/{shop}', [ShopController::class, 'loaded']);
Route::get('owner/{item}', [ShopController::class, 'owner']);
Route::delete('shops/{shop}', [ShopController::class, 'destroy']);
Route::get('shops', [ShopController::class, 'index']);
Route::post('shops', [ShopController::class, 'store']);
Route::get('shops/{shop}', [ShopController::class, 'show']);
Route::put('shops/{shop}', [ShopController::class, 'update']);
Route::get('moorings', [MooringController::class, 'index']);
Route::post('moorings', [MooringController::class, 'store']);
Route::get('moorings/{mooring}', [MooringController::class, 'show']);
Route::put('moorings/{mooring}', [MooringController::class, 'update']);
