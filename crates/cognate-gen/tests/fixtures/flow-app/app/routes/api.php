<?php

use App\Http\Controllers\AdmitController;
use App\Http\Middleware\ResolveClient;
use Illuminate\Support\Facades\Route;

Route::prefix('v1')->middleware(ResolveClient::class)->group(function () {
    Route::post('visits', [AdmitController::class, 'store']);
    Route::get('visits/{visit}', [AdmitController::class, 'show']);
});
