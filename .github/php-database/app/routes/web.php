<?php

use App\Http\Controllers\ParcelController;
use Illuminate\Support\Facades\Route;

Route::get('parcels/{parcel}', [ParcelController::class, 'show']);
