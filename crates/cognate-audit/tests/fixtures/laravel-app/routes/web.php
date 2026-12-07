<?php

use App\Http\Controllers\PostController;
use App\Http\Controllers\ReportController;
use Illuminate\Support\Facades\Route;

Route::get('/', fn () => view('welcome'));
Route::get('/posts', [PostController::class, 'index']);
Route::middleware('auth')->group(function () {
    Route::put('/posts/{post}', [PostController::class, 'update']);
    Route::get('/reports/{id}', [ReportController::class, 'show']);
});
