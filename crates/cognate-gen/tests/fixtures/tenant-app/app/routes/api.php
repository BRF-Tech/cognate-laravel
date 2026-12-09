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
Route::get('v1/safes/{id}/read-label', [\App\Http\Controllers\SafeController::class, 'readLabel']);
Route::post('v1/safes/create/label', [\App\Http\Controllers\SafeController::class, 'createLabel']);
Route::get('v1/safes/{id}/read-secret', [\App\Http\Controllers\SafeController::class, 'readSecret']);
Route::post('v1/safes/create/secret', [\App\Http\Controllers\SafeController::class, 'createSecret']);
Route::get('v1/safes/{id}/read-vault', [\App\Http\Controllers\SafeController::class, 'readVault']);
Route::post('v1/safes/create/vault', [\App\Http\Controllers\SafeController::class, 'createVault']);
Route::get('v1/safes/{id}/read-bag', [\App\Http\Controllers\SafeController::class, 'readBag']);
Route::post('v1/safes/create/bag', [\App\Http\Controllers\SafeController::class, 'createBag']);
Route::get('v1/safes/{id}/read-doc', [\App\Http\Controllers\SafeController::class, 'readDoc']);
Route::post('v1/safes/create/doc', [\App\Http\Controllers\SafeController::class, 'createDoc']);
Route::get('v1/safes/{id}/read-token', [\App\Http\Controllers\SafeController::class, 'readToken']);
Route::post('v1/safes/create/token', [\App\Http\Controllers\SafeController::class, 'createToken']);
Route::get('v1/safes/{id}/read-stash', [\App\Http\Controllers\SafeController::class, 'readStash']);
Route::post('v1/safes/create/stash', [\App\Http\Controllers\SafeController::class, 'createStash']);
Route::get('v1/safes/{id}', [\App\Http\Controllers\SafeController::class, 'show']);
Route::middleware(TenantFromAccessKey::class)->get('v1/sketches/{id}/layers', [\App\Http\Controllers\SketchController::class, 'layers']);
Route::middleware(TenantFromAccessKey::class)->get('v1/sketches/{id}', [\App\Http\Controllers\SketchController::class, 'show']);
Route::middleware(TenantFromAccessKey::class)->post('v1/sketches', [\App\Http\Controllers\SketchController::class, 'store']);
Route::middleware(TenantFromAccessKey::class)->get('v1/murals/{id}/layers', [\App\Http\Controllers\MuralController::class, 'layers']);
Route::middleware(TenantFromAccessKey::class)->get('v1/murals/{id}', [\App\Http\Controllers\MuralController::class, 'show']);
Route::middleware(TenantFromAccessKey::class)->post('v1/murals', [\App\Http\Controllers\MuralController::class, 'store']);
Route::get('v1/tidemarks/{id}', [\App\Http\Controllers\TideController::class, 'markShow']);
Route::get('v1/tidemarks/{id}/noted', [\App\Http\Controllers\TideController::class, 'markNoted']);
Route::post('v1/tidemarks', [\App\Http\Controllers\TideController::class, 'markCreate']);
Route::get('v1/kelpbeds/{id}', [\App\Http\Controllers\TideController::class, 'kelpShow']);
Route::get('v1/driftlogs/{id}', [\App\Http\Controllers\TideController::class, 'driftShow']);
