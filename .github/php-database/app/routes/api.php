<?php

use App\Http\Controllers\ParcelController;
use Illuminate\Support\Facades\Route;

Route::post('parcels/{parcel}/send', [ParcelController::class, 'send']);
Route::post('parcels/{parcel}/label/{label}', [ParcelController::class, 'label']);
Route::post('parcels/{parcel}/late/{label}', [ParcelController::class, 'late']);
