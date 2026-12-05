<?php

use Illuminate\Support\Facades\Route;
use Laravel\Socialite\Facades\Socialite;

// laravel/socialite: the OAuth redirect, a route the package's flow owns. The Rust app forwards
// /auth whole (http_forward), so the state goes into PHP's own session as usual.
Route::get('/auth/github/redirect', fn () => Socialite::driver('github')->redirect());
