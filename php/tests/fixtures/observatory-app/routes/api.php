<?php

use App\Models\Observation;
use Illuminate\Support\Facades\Route;

// No session and no CSRF check in the `api` group: no cookies on these responses.
Route::get('observations', fn () => response()->json(['count' => Observation::query()->count()]));
