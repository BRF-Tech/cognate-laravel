<?php

use App\Http\Controllers\ShipmentController;
use Illuminate\Support\Facades\Route;

Route::get('tariffs/{tariff}/quote', [ShipmentController::class, 'quote']);
