<?php

use App\Http\Controllers\OrderController;
use Illuminate\Support\Facades\Route;

Route::post('orders/{number}/{total}', [OrderController::class, 'store']);
Route::post('orders/{order}/confirm', [OrderController::class, 'confirm']);
Route::post('orders/{order}/bill', [OrderController::class, 'bill']);
Route::post('orders/{order}/ship', [OrderController::class, 'ship']);
Route::post('orders/{order}/revise', [OrderController::class, 'revise']);
Route::post('orders/{number}/reopen', [OrderController::class, 'reopen']);
Route::get('orders/queue', [OrderController::class, 'queue']);
Route::get('orders/lookup', [OrderController::class, 'lookup']);
Route::get('orders/token', [OrderController::class, 'token']);
Route::get('orders/{order}/parent', [OrderController::class, 'parent']);
Route::get('orders/{order}/reload', [OrderController::class, 'reload']);
