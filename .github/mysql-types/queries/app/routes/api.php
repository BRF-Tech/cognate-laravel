<?php

use App\Http\Controllers\ReadController;
use App\Http\Controllers\WriteController;
use Illuminate\Support\Facades\Route;

Route::get('bykey', [ReadController::class, 'byKey']);
Route::get('byname', [ReadController::class, 'byName']);
Route::get('last', [ReadController::class, 'last']);
Route::get('number', [ReadController::class, 'number']);
Route::get('above', [ReadController::class, 'above']);
Route::get('active', [ReadController::class, 'active']);
Route::get('text', [ReadController::class, 'text']);
Route::get('group', [ReadController::class, 'group']);
Route::get('either', [ReadController::class, 'either']);
Route::get('among', [ReadController::class, 'among']);
Route::get('amongnames', [ReadController::class, 'amongNames']);
Route::get('outside', [ReadController::class, 'outside']);
Route::get('empty', [ReadController::class, 'empty']);
Route::get('held', [ReadController::class, 'held']);
Route::get('pattern', [ReadController::class, 'pattern']);
Route::get('sailed', [ReadController::class, 'sailed']);
Route::get('names', [ReadController::class, 'names']);
Route::get('totals', [ReadController::class, 'totals']);
Route::get('paged', [ReadController::class, 'paged']);
Route::get('crewed', [ReadController::class, 'crewed']);
Route::get('counted', [ReadController::class, 'counted']);
Route::get('part', [ReadController::class, 'part']);
Route::get('find/{id}', [ReadController::class, 'find']);
Route::get('boats/{boat}', [ReadController::class, 'show']);
Route::get('called/{boat:name}', [ReadController::class, 'show']);
Route::get('hands/{boat}', [ReadController::class, 'hands']);
Route::post('called', [ReadController::class, 'called']);
Route::post('sent', [ReadController::class, 'sent']);
Route::post('berthed', [ReadController::class, 'berthed']);
Route::post('checked', [ReadController::class, 'checked']);
Route::post('helped', [ReadController::class, 'helped']);

Route::post('boats', [WriteController::class, 'store']);
Route::put('boats/{boat}', [WriteController::class, 'update']);
Route::delete('boats/{boat}', [WriteController::class, 'destroy']);
Route::post('firsthand/{boat}', [WriteController::class, 'firstHand']);
Route::post('sethand/{boat}', [WriteController::class, 'setHand']);
Route::post('grade/{boat}', [WriteController::class, 'grade']);
Route::post('dismiss', [WriteController::class, 'dismiss']);
Route::post('raise/{boat}', [WriteController::class, 'raise']);
Route::post('swap/{boat}', [WriteController::class, 'swap']);
Route::post('visit/{boat}', [WriteController::class, 'visit']);
Route::post('skip/{boat}', [WriteController::class, 'skip']);
Route::post('newname', [WriteController::class, 'newName']);
Route::post('newberth', [WriteController::class, 'newBerth']);
Route::post('rename/{boat}', [WriteController::class, 'rename']);
Route::post('allnamed', [WriteController::class, 'allNamed']);
Route::post('gradelater', [WriteController::class, 'gradeLater']);
Route::get('numbered', [ReadController::class, 'numbered']);
Route::post('late/{boat}', [WriteController::class, 'late']);
Route::post('latesent/{boat}', [WriteController::class, 'lateSent']);
Route::post('listed', [ReadController::class, 'listed']);
Route::post('since', [ReadController::class, 'since']);
Route::post('priced', [ReadController::class, 'priced']);
Route::get('fares', [ReadController::class, 'fares']);

// What the generated applications answer 501 to.
Route::get('refused/part', [ReadController::class, 'loosePart']);
