<?php

use App\Http\Controllers\KeyedController;
use App\Models\Stamp;
use Illuminate\Routing\Middleware\SubstituteBindings;
use Illuminate\Support\Facades\Route;

Route::bind('token', fn (string $value): string => strtoupper($value));
Route::model('stamp', Stamp::class);

Route::get('/posts/{post:slug}', [KeyedController::class, 'post']);
Route::get('/drafts/{post:slug?}', [KeyedController::class, 'draft']);
Route::get('/posts-by-id/{post}', [KeyedController::class, 'byId']);
Route::get('/badges/{badge}', [KeyedController::class, 'badge']);
Route::get('/crests/{crest}', [KeyedController::class, 'crest']);
Route::get('/ribbons/{ribbon}', [KeyedController::class, 'ribbon']);
Route::get('/banners/{banner}', [KeyedController::class, 'banner']);
Route::get('/seals/{seal}', [KeyedController::class, 'seal']);
Route::get('/stamps/{stamp}', [KeyedController::class, 'stamp']);
Route::get('/tokens/{token}', [KeyedController::class, 'token']);
Route::get('/authors/{author}/posts/{post:slug}', [KeyedController::class, 'authorPost']);
Route::get('/authors/{author}/entries/{post}', [KeyedController::class, 'authorPost'])->scopeBindings();
Route::get('/archived/{post}', [KeyedController::class, 'archived'])->withTrashed();
Route::get('/raw/{post}', [KeyedController::class, 'raw'])->withoutMiddleware(SubstituteBindings::class);
// A constrained slug route before a route on the same prefix: `notes/hello` binds a post, `notes/42`
// fails the constraint and reaches the next route.
Route::get('/notes/{post:slug}', [KeyedController::class, 'post'])->where('post', '[a-z-]+');
Route::get('/notes/{note}', [KeyedController::class, 'note']);
