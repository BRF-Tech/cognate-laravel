<?php

use App\Http\Controllers\PartController;
use App\Http\Controllers\StampController;
use Illuminate\Support\Facades\Route;

Route::get('stamps', [StampController::class, 'index']);
Route::post('stamps', [StampController::class, 'store']);
Route::get('stamps/{stamp}', [StampController::class, 'show']);
Route::put('stamps/{stamp}', [StampController::class, 'update']);
Route::post('stamps/{stamp}/now', [StampController::class, 'now']);
Route::get('raws', [StampController::class, 'raws']);
Route::get('raws/{raw}', [StampController::class, 'raw']);
Route::get('quiets', [StampController::class, 'quiets']);
Route::put('quiets/{quiet}', [StampController::class, 'rename']);
Route::get('some/stamp/part', [PartController::class, 'stampPart']);
Route::get('some/stamp/each', [PartController::class, 'stampEach']);
Route::get('some/stamp/bound', [PartController::class, 'stampBound']);
Route::get('some/stamp/list', [PartController::class, 'stampList']);
Route::get('some/stamp/one', [PartController::class, 'stampOne']);
Route::get('some/stamp/first', [PartController::class, 'stampFirst']);
