<?php

use App\Http\Controllers\NoteController;
use App\Http\Middleware\StampNoteTitles;
use App\Http\Middleware\TenantFromAccessKey;
use App\Http\Middleware\TenantFromSignedToken;
use Illuminate\Support\Facades\Route;

Route::middleware(TenantFromAccessKey::class)->get('v1/notes', [NoteController::class, 'index']);
Route::middleware(TenantFromSignedToken::class)->post('v1/notes/{id}/archive', [NoteController::class, 'archive']);
Route::middleware(TenantFromAccessKey::class)->post('v1/notes/{id}/seen', [NoteController::class, 'seen']);
Route::post('v1/central/notes/{id}/seen', [NoteController::class, 'seenCentral']);
Route::middleware(StampNoteTitles::class)->get('v1/boards/{tenant}', [NoteController::class, 'board']);
