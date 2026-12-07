<?php

use App\Http\Controllers\BedController;
use Illuminate\Support\Facades\Route;

Route::get('beds/summary', [BedController::class, 'summary']);
