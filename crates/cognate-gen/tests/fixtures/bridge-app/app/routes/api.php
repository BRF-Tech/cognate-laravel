<?php

use App\Http\Controllers\OrderController;
use Illuminate\Support\Facades\Route;

Route::post('/orders/{order}/label', [OrderController::class, 'label']);
Route::post('/orders/{order}/conceal', [OrderController::class, 'conceal']);
