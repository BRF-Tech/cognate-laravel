<?php

use App\Http\Controllers\BirthController;
use App\Http\Controllers\PartController;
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
Route::get('births/{birth}', [BirthController::class, 'show']);
Route::put('births/{birth}', [BirthController::class, 'update']);
Route::get('some/sounding/part', [PartController::class, 'soundingPart']);
Route::get('some/sounding/each', [PartController::class, 'soundingEach']);
Route::get('some/sounding/one', [PartController::class, 'soundingOne']);
Route::get('some/sounding/first', [PartController::class, 'soundingFirst']);
Route::get('some/price/part', [PartController::class, 'pricePart']);
Route::get('some/price/each', [PartController::class, 'priceEach']);
Route::get('some/price/one', [PartController::class, 'priceOne']);
Route::get('some/price/first', [PartController::class, 'priceFirst']);
Route::get('some/birth/part', [PartController::class, 'birthPart']);
Route::get('some/birth/each', [PartController::class, 'birthEach']);
Route::get('some/birth/one', [PartController::class, 'birthOne']);
Route::get('some/birth/first', [PartController::class, 'birthFirst']);
