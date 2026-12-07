<?php

use App\Http\Controllers\PaymentController;
use Illuminate\Support\Facades\Route;

Route::post('accounts/{account}/payments', [PaymentController::class, 'pay']);
Route::get('rates', [PaymentController::class, 'rates']);
