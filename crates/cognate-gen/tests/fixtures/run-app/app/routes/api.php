<?php

use App\Http\Controllers\BoardController;
use App\Http\Controllers\ExportController;
use Illuminate\Support\Facades\Route;

Route::get('workspaces/{workspace}/boards', [BoardController::class, 'index']);
Route::post('labels', [BoardController::class, 'store']);
Route::get('exports/driver', [ExportController::class, 'driver']);
Route::get('exports/{name}', [ExportController::class, 'render']);
Route::get('flags', [BoardController::class, 'flags']);
