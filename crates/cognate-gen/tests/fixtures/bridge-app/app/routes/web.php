<?php

use App\Http\Controllers\NoteController;
use App\Http\Controllers\OrderController;
use App\Http\Middleware\EnsureRole;
use App\Http\Middleware\StampReport;
use Illuminate\Support\Facades\Route;

Route::get('/orders/{order}', [OrderController::class, 'show'])
    ->middleware([EnsureRole::class.':manager', StampReport::class]);
Route::get('/audit/orders/{order}', [OrderController::class, 'show'])
    ->middleware(EnsureRole::class.':auditor,lenient');
Route::get('/staff', [OrderController::class, 'staff']);
Route::get('/staff/leave', [OrderController::class, 'leave']);
Route::get('/notes/new', [NoteController::class, 'form']);
Route::get('/notes/list', [NoteController::class, 'list']);
Route::post('/notes', [NoteController::class, 'store']);
Route::post('/notes/stages', [NoteController::class, 'stages']);
