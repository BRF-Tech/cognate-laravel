<?php

use App\Http\Controllers\ShopController;
use App\Http\Controllers\MooringController;
use App\Http\Controllers\PartController;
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
Route::get('some/shop/part', [PartController::class, 'shopPart']);
Route::get('some/shop/each', [PartController::class, 'shopEach']);
Route::get('some/shop/one', [PartController::class, 'shopOne']);
Route::get('some/shop/first', [PartController::class, 'shopFirst']);
Route::get('some/mooring/part', [PartController::class, 'mooringPart']);
Route::get('some/mooring/each', [PartController::class, 'mooringEach']);
Route::get('some/mooring/one', [PartController::class, 'mooringOne']);
Route::get('some/mooring/first', [PartController::class, 'mooringFirst']);
Route::get('some/item/part', [PartController::class, 'itemPart']);
Route::get('some/item/each', [PartController::class, 'itemEach']);
Route::get('some/item/one', [PartController::class, 'itemOne']);
Route::get('some/item/first', [PartController::class, 'itemFirst']);
