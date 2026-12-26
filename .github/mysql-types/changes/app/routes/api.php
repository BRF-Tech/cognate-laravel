<?php

use App\Http\Controllers\LanternController;
use App\Http\Controllers\LooseController;
use App\Http\Controllers\PlainListController;
use App\Http\Controllers\SortedController;
use App\Http\Controllers\StrictController;
use App\Http\Controllers\WrittenListController;
use App\Http\Middleware\LastLanternLast;
use App\Http\Middleware\ListedCode;
use App\Http\Middleware\WrittenCode;
use Illuminate\Support\Facades\Route;

Route::get('lanterns', [LanternController::class, 'index']);
Route::post('lanterns/named', [LanternController::class, 'named']);
Route::put('lanterns/{lantern}', [LanternController::class, 'update']);
Route::put('lanterns/{lantern}/whole', [LanternController::class, 'whole']);
Route::post('lanterns/{lantern}/set', [LanternController::class, 'set']);
Route::post('loose', [LooseController::class, 'given']);
Route::post('loose/returned', [LooseController::class, 'returned']);
Route::post('loose/returnedOrNull', [LooseController::class, 'returnedOrNull']);
Route::post('strict', [StrictController::class, 'given']);
Route::post('strict/returned', [StrictController::class, 'returned']);
Route::post('strict/returnedOrNull', [StrictController::class, 'returnedOrNull']);

Route::get('sorted/asked', [SortedController::class, 'asked']);
Route::get('sorted/falling', [SortedController::class, 'falling']);
Route::get('sorted/capitals', [SortedController::class, 'capitals']);
Route::get('sorted/rising', [SortedController::class, 'rising']);
Route::get('sorted/down', [SortedController::class, 'down']);
Route::get('sorted/missing', [SortedController::class, 'missing']);
Route::get('sorted/guarded', [SortedController::class, 'passed'])->middleware(LastLanternLast::class);
Route::get('listed/asked', [SortedController::class, 'listed']);
Route::get('listed/one', [SortedController::class, 'listedOne']);
Route::get('listed/strict', [SortedController::class, 'listedStrict']);
Route::get('listed/loose', [SortedController::class, 'listedLoose']);
Route::get('listed/mixed', [SortedController::class, 'listedMixed']);
Route::get('listed/once', [SortedController::class, 'listedOnce']);
Route::get('listed/guarded', [SortedController::class, 'passed'])->middleware(ListedCode::class);

Route::get('written/exponent', [WrittenListController::class, 'exponent']);
Route::get('written/capital', [WrittenListController::class, 'capital']);
Route::get('written/withWord', [WrittenListController::class, 'withWord']);
Route::get('written/withDigit', [WrittenListController::class, 'withDigit']);
Route::get('written/half', [WrittenListController::class, 'half']);
Route::get('written/whole', [WrittenListController::class, 'whole']);
Route::get('written/point', [WrittenListController::class, 'point']);
Route::get('written/spaceBefore', [WrittenListController::class, 'spaceBefore']);
Route::get('written/spaceAfter', [WrittenListController::class, 'spaceAfter']);
Route::get('written/zero', [WrittenListController::class, 'zero']);
Route::get('written/past', [WrittenListController::class, 'past']);
Route::get('written/held', [WrittenListController::class, 'held']);
Route::get('written/constant', [WrittenListController::class, 'constant']);
Route::get('written/made', [WrittenListController::class, 'made']);
Route::get('written/searched', [WrittenListController::class, 'searched']);
Route::get('written/service', [WrittenListController::class, 'service']);
Route::get('written/serviceSearched', [WrittenListController::class, 'serviceSearched']);
Route::get('written/serviceGiven', [WrittenListController::class, 'serviceGiven']);
Route::get('written/serviceWords', [WrittenListController::class, 'serviceWords']);
Route::get('written/guarded', [WrittenListController::class, 'passed'])->middleware(WrittenCode::class);
Route::get('plain/held', [PlainListController::class, 'held']);
Route::get('plain/constant', [PlainListController::class, 'constant']);
Route::get('plain/words', [PlainListController::class, 'words']);
Route::get('plain/sent', [PlainListController::class, 'sent']);

$status = 308;
Route::redirect('moved/computed', '/elsewhere', $status);
Route::redirect('moved/written', '/elsewhere', 307);
Route::redirect('moved/plain', '/elsewhere');
