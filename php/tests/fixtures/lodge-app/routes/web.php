<?php

use App\Http\Controllers\BoardController;
use App\Http\Controllers\DoorController;
use App\Http\Controllers\LodgeController;
use Illuminate\Support\Facades\Route;

// The pages of a lodge: one for everybody, one for guests, the members' own, and one for members
// who have verified their email. Only PHP lets a member in or out.
Route::get('/', [LodgeController::class, 'hall'])->name('home');
Route::get('/back', [LodgeController::class, 'back']);
Route::get('/resume', [LodgeController::class, 'resume']);

Route::middleware('guest')->group(function () {
    Route::get('/login', [DoorController::class, 'show'])->name('login');
    Route::post('/login', [DoorController::class, 'enter']);
});

Route::middleware('auth')->group(function () {
    Route::post('/logout', [DoorController::class, 'leave'])->name('logout');
    Route::get('/desk', [LodgeController::class, 'desk'])->name('dashboard');
    Route::get('/me', [LodgeController::class, 'me']);
    Route::get('/verify', [LodgeController::class, 'verify'])->name('verification.notice');
    Route::get('/board', [BoardController::class, 'show']);
    Route::post('/board', [BoardController::class, 'pin']);
    Route::post('/board/full', [BoardController::class, 'full']);
    Route::post('/board/turn', [BoardController::class, 'turn']);
    Route::get('/keys', [LodgeController::class, 'keys'])->middleware('verified');
});
