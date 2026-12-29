<?php

use App\Http\Controllers\BindingController;
use App\Http\Controllers\PostController;
use App\Models\Sigil;
use App\Models\Totem;
use Illuminate\Support\Facades\Route;

Route::get('/', fn () => ['ok' => true])->name('home')->block(10, 5);
Route::get('/posts', [PostController::class, 'index'])->name('posts.index');
Route::get('/posts/{post}', [PostController::class, 'show'])->name('posts.show');
Route::post('/posts', [PostController::class, 'store'])->middleware('auth')->name('posts.store');
Route::get('/legacy/posts/{id}', [PostController::class, 'legacy'])->whereNumber('id')->defaults('source', 'legacy')->defaults('id', '0');

Route::bind('totem', fn (string $value) => Totem::query()->where('label', $value)->firstOrFail());
Route::model('sigil', Sigil::class);
Route::get('/bound/posts/{post:slug}', [BindingController::class, 'bySlug']);
Route::get('/bound/drafts/{post:slug?}', [BindingController::class, 'draft']);
Route::get('/bound/lanterns/{lantern}', [BindingController::class, 'lantern']);
Route::get('/bound/runes/{rune}', [BindingController::class, 'rune']);
Route::get('/bound/users/{user}/posts/{post:slug}', [BindingController::class, 'authorPost']);
Route::get('/bound/scoped/{user}/posts/{post}', [BindingController::class, 'authorPost'])->scopeBindings();
Route::get('/bound/totems/{totem}', [BindingController::class, 'totem']);
Route::get('/bound/sigils/{sigil}', [BindingController::class, 'sigil']);
