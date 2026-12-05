<?php

use App\Http\Controllers\DeskController;
use Illuminate\Support\Facades\Route;

Route::get('/desk/cover/{agent}', [DeskController::class, 'cover']);
Route::get('/desk/hand-back', [DeskController::class, 'handBack']);
Route::get('/desk/pin', [DeskController::class, 'pin']);
