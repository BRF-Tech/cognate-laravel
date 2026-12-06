<?php

use App\Http\Controllers\TryController;
use Illuminate\Support\Facades\Route;

Route::get('try/exact/{id}', [TryController::class, 'exact']);
Route::get('try/parent/{id}', [TryController::class, 'parent']);
Route::get('try/order/{id}', [TryController::class, 'order']);
Route::get('try/multi/{id}', [TryController::class, 'multi']);
Route::get('try/uncaught/{id}', [TryController::class, 'uncaught']);
Route::get('try/rethrow/{id}', [TryController::class, 'rethrow']);
Route::get('try/replace/{id}', [TryController::class, 'replace']);
Route::get('try/aborted/{id}', [TryController::class, 'aborted']);
Route::get('try/database', [TryController::class, 'database']);
Route::get('try/anything/{id}', [TryController::class, 'anything']);
