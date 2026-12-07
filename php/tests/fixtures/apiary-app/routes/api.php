<?php

use App\Http\Controllers\ApiaryController;
use Illuminate\Support\Facades\Route;

// app-fn-tenant: a method of the controller starts the tenant; what the caller does after the call runs in it.
Route::get('apiaries/{apiary}/hives', [ApiaryController::class, 'hives']);
Route::post('apiaries/{apiary}/inspections', [ApiaryController::class, 'inspect']);
Route::post('apiaries/{apiary}/notes', [ApiaryController::class, 'note']);
Route::post('apiaries/{apiary}/rounds', [ApiaryController::class, 'round']);

// Calls the generated code can't follow with the tenant: not_yet gaps (no test requests them).
Route::post('apiaries/{apiary}/batch', [ApiaryController::class, 'batch']);
Route::post('apiaries/{apiary}/guarded', [ApiaryController::class, 'guarded']);
Route::post('apiaries/{apiary}/maybe', [ApiaryController::class, 'maybe']);
Route::post('apiaries/{apiary}/central', [ApiaryController::class, 'central']);

// Tenants the generated code can't carry: not_yet gaps too; PHP's answers are in the tests.
Route::post('apiaries/{apiary}/ledger', [ApiaryController::class, 'ledger']);
Route::post('apiaries/{apiary}/visit', [ApiaryController::class, 'visit']);
Route::get('apiaries/{apiary}/twice', [ApiaryController::class, 'twice']);
