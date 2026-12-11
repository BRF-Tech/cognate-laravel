<?php

use App\Http\Controllers\GlazeController;
use App\Http\Controllers\PaymentController;
use Illuminate\Support\Facades\Route;

Route::post('accounts/{account}/payments', [PaymentController::class, 'pay']);
Route::get('rates', [PaymentController::class, 'rates']);
Route::get('quillons/{id}', [GlazeController::class, 'quillon']);
Route::get('quillons/{id}/motto', [GlazeController::class, 'quillonMotto']);
Route::get('quillons/{id}/crest', [GlazeController::class, 'quillonCrest']);
Route::get('quillons/{id}/gloss', [GlazeController::class, 'quillonGloss']);
Route::get('tessels/{id}', [GlazeController::class, 'tessel']);
Route::get('ormolus/{id}', [GlazeController::class, 'ormolu']);
Route::get('corbels/{id}', [GlazeController::class, 'corbel']);
Route::get('finials/{id}', [GlazeController::class, 'finial']);
Route::get('finials/{id}/gloss', [GlazeController::class, 'finialGloss']);
Route::get('lintels/{id}', [GlazeController::class, 'lintel']);
Route::get('plinths/{id}', [GlazeController::class, 'plinth']);
Route::get('plinths/{id}/hidden', [GlazeController::class, 'plinthHidden']);
Route::get('plinths/{id}/visible', [GlazeController::class, 'plinthVisible']);
Route::get('plinths/{id}/set-hidden', [GlazeController::class, 'plinthSetHidden']);
Route::get('plinths/{id}/set-visible', [GlazeController::class, 'plinthSetVisible']);
Route::get('plinths/{id}/append', [GlazeController::class, 'plinthAppend']);
Route::get('plinths', [GlazeController::class, 'plinthsHidden']);
Route::post('refunds/{id}', [\App\Http\Controllers\RefundController::class, 'note']);
