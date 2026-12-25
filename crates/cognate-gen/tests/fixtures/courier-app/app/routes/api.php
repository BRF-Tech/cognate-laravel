<?php

use App\Http\Controllers\ParcelController;
use Illuminate\Support\Facades\Route;

Route::post('parcels/{parcel}/send', [ParcelController::class, 'send']);
Route::post('parcels/{parcel}/route', [ParcelController::class, 'route']);
Route::post('parcels/{parcel}/sort', [ParcelController::class, 'sort']);
Route::post('parcels/{parcel}/drop', [ParcelController::class, 'drop']);
Route::post('parcels/{parcel}/later', [ParcelController::class, 'later']);
Route::post('parcels/{parcel}/nested', [ParcelController::class, 'nested']);
Route::post('parcels/{parcel}/undo', [ParcelController::class, 'undo']);
Route::post('parcels/{parcel}/stop', [ParcelController::class, 'stop']);
Route::post('parcels/{parcel}/weigh/{grams}', [ParcelController::class, 'weigh']);
Route::post('parcels/{parcel}/lost', [ParcelController::class, 'lost']);
Route::post('parcels/{parcel}/reject/{kind}', [ParcelController::class, 'reject']);
Route::post('parcels/{parcel}/relay', [ParcelController::class, 'relay']);
Route::post('parcels/{parcel}/notify/{partner}', [ParcelController::class, 'notify']);
Route::post('parcels/{parcel}/ask/{partner}', [ParcelController::class, 'ask']);
Route::post('parcels/{parcel}/call/{partner}', [ParcelController::class, 'call']);
Route::post('parcels/{parcel}/poll/{partner}', [ParcelController::class, 'poll']);
Route::post('parcels/{parcel}/seal', [ParcelController::class, 'seal']);
