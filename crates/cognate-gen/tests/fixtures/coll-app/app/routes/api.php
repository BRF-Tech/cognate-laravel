<?php

use App\Http\Controllers\CardController;
use App\Http\Controllers\GenreController;
use App\Http\Controllers\LockerController;
use App\Http\Controllers\ShelfController;
use Illuminate\Support\Facades\Route;

Route::get('shelves', [ShelfController::class, 'index']);
Route::post('shelves', [ShelfController::class, 'store']);
Route::get('books/{code}/summary', [ShelfController::class, 'summary']);
Route::get('genres/featured', [GenreController::class, 'featured']);
Route::get('books/{code}/copies', [GenreController::class, 'copies']);
Route::post('shelves/{name}/stock', [GenreController::class, 'stock']);
Route::get('pages/{kind}', [GenreController::class, 'page']);
Route::get('cards/{code}/front', [CardController::class, 'front']);
Route::get('cards/{code}/back', [CardController::class, 'back']);
Route::get('cards/{code}/stamped', [CardController::class, 'stamped']);
Route::get('books/{code}/card', [ShelfController::class, 'card']);
Route::post('books/{code}/note', [ShelfController::class, 'note']);
Route::post('shelves/{name}/relabel', [ShelfController::class, 'relabel']);
Route::get('badges/{code}/perks', [LockerController::class, 'perks']);
Route::get('badges/{code}', [LockerController::class, 'badge']);
Route::post('lockers/{code}', [LockerController::class, 'store']);
