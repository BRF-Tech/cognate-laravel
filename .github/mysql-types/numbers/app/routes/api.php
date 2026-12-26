<?php

use App\Http\Controllers\BirthController;
use App\Http\Controllers\PriceController;
use App\Http\Controllers\SoundingController;
use Illuminate\Support\Facades\Route;

Route::get('prices', [PriceController::class, 'index']);
Route::post('prices', [PriceController::class, 'store']);
Route::get('prices/{price}', [PriceController::class, 'show']);
Route::put('prices/{price}', [PriceController::class, 'update']);
Route::put('prices/{price}/name', [PriceController::class, 'name']);
Route::get('days', [BirthController::class, 'days']);
Route::get('days/{day}', [BirthController::class, 'day']);
Route::post('soundings/percent', [SoundingController::class, 'percent']);
Route::post('soundings/{sounding}/set', [SoundingController::class, 'set']);
Route::get('soundings/{sounding}/twice', [SoundingController::class, 'twice']);
Route::get('soundings', [SoundingController::class, 'index']);
Route::post('soundings', [SoundingController::class, 'store']);
Route::get('soundings/{sounding}', [SoundingController::class, 'show']);
Route::put('soundings/{sounding}', [SoundingController::class, 'update']);
Route::get('births', [BirthController::class, 'index']);
Route::post('births', [BirthController::class, 'store']);
Route::post('births/quiet', [BirthController::class, 'quiet']);
Route::post('births/born', [BirthController::class, 'born']);
Route::get('births/{birth}', [BirthController::class, 'show']);
Route::put('births/{birth}', [BirthController::class, 'update']);
