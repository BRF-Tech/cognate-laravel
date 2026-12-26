<?php

use App\Http\Controllers\LetterController;
use App\Http\Controllers\LockerController;
use Illuminate\Support\Facades\Route;

Route::get('lockers', [LockerController::class, 'index']);
Route::post('lockers', [LockerController::class, 'store']);
Route::get('lockers/{locker}', [LockerController::class, 'show']);
Route::get('lockers/{locker}/open', [LockerController::class, 'open']);
Route::put('lockers/{locker}', [LockerController::class, 'update']);
Route::put('lockers/{locker}/name', [LockerController::class, 'rename']);
Route::get('letters', [LetterController::class, 'index']);
Route::post('letters', [LetterController::class, 'store']);
Route::get('letters/{letter}', [LetterController::class, 'show']);
Route::get('letters/{letter}/open', [LetterController::class, 'open']);
Route::put('letters/{letter}', [LetterController::class, 'update']);
