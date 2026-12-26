<?php

use App\Http\Controllers\PostController;
use Illuminate\Support\Facades\Route;

Route::get('/hello/{name}', fn (string $name) => 'Hello '.trim($name))->name('hello');
Route::get('/len/{word}', function (string $word) {
    abort_if(strlen($word) > 20, 422);

    return ['len' => strlen($word), 'lower' => strtolower($word), 'min' => min(strlen($word), 3)];
});
Route::get('/go', fn () => redirect('/hello/world'));
Route::get('/posts', [PostController::class, 'index']);
Route::get('/posts/stats', [PostController::class, 'stats']);
Route::get('/posts/{post}', [PostController::class, 'show']);
Route::get('/first/{id}', [PostController::class, 'first']);
Route::get('/greet/{name}', fn (string $name) => __('messages.welcome', ['name' => $name]));
Route::get('/apples/{count}', function (int $count) {
    return ['text' => trans_choice('messages.apples', $count), 'locale' => app()->getLocale()];
});
Route::get('/page', fn () => view('greeting', ['user' => 'ayşe', 'n' => 3]));
Route::get('/nested', fn () => ['nested' => __('messages.nested'), 'in_tr' => trans('messages.welcome', ['name' => 'x'], 'tr')]);
Route::get('/tr/{name}', function (string $name) {
    App::setLocale('tr');

    return __('messages.welcome', ['name' => $name]).' '.trans_choice('messages.items', 2);
});
Route::get('/hi/{who}', fn (string $who) => redirect()->route('hello', ['name' => $who.' & co/x']));
Route::post('/users/{name}', [\App\Http\Controllers\UserController::class, 'store']);
Route::post('/users/{user}/password/{password}', [\App\Http\Controllers\UserController::class, 'password']);
Route::get('/ip', fn (\Illuminate\Http\Request $request) => ['known' => $request->ip() !== null]);
Route::redirect('/old-posts', '/posts/stats', \Illuminate\Http\Response::HTTP_MOVED_PERMANENTLY);
