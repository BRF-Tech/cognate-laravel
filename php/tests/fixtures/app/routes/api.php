<?php

use App\Models\Post;
use Illuminate\Support\Facades\Route;

Route::get('/stats', fn () => ['posts' => Post::query()->count()])->name('api.stats');
