<?php

use App\Http\Middleware\SetTurkish;
use App\Models\Note;
use Illuminate\Support\Facades\Route;

Route::get('/', function () {
    return 'Errors app';
});

Route::get('/missing', function () {
    abort(404);
});

Route::get('/forbidden', function () {
    abort(403, 'No entry here');
});

Route::get('/forbidden-plain', function () {
    abort(403);
});

Route::get('/unauthorized', function () {
    abort(401);
});

Route::get('/payment', function () {
    abort(402);
});

Route::get('/too-many', function () {
    abort(429);
});

Route::get('/teapot', function () {
    abort(418);
});

Route::get('/boom', function () {
    abort(500);
});

Route::get('/unavailable', function () {
    abort(503);
});

Route::get('/notes/{note}', function (Note $note) {
    return $note->title;
});

Route::post('/notes', function () {
    return 'stored';
});

Route::middleware(SetTurkish::class)->group(function () {
    Route::get('/tr/missing', function () {
        abort(404);
    });

    Route::get('/tr/forbidden', function () {
        abort(403, 'No entry here');
    });

    Route::get('/tr/boom', function () {
        abort(500);
    });
});
Route::get('/lockers/{locker}/read-label', [\App\Http\Controllers\LockerController::class, 'readLabel']);
Route::get('/lockers/find/{id}/label', [\App\Http\Controllers\LockerController::class, 'findLabel']);
Route::get('/lockers/pluck/label', [\App\Http\Controllers\LockerController::class, 'pluckLabel']);
Route::post('/lockers/create/label', [\App\Http\Controllers\LockerController::class, 'createLabel']);
Route::post('/lockers/{locker}/save-label', [\App\Http\Controllers\LockerController::class, 'saveLabel']);
Route::post('/lockers/{locker}/update-label', [\App\Http\Controllers\LockerController::class, 'updateLabel']);
Route::post('/lockers/upsert/label', [\App\Http\Controllers\LockerController::class, 'upsertLabel']);
Route::post('/lockers/{id}/query-update-label', [\App\Http\Controllers\LockerController::class, 'queryUpdateLabel']);
Route::get('/lockers/{locker}/read-secret', [\App\Http\Controllers\LockerController::class, 'readSecret']);
Route::get('/lockers/find/{id}/secret', [\App\Http\Controllers\LockerController::class, 'findSecret']);
Route::get('/lockers/pluck/secret', [\App\Http\Controllers\LockerController::class, 'pluckSecret']);
Route::post('/lockers/create/secret', [\App\Http\Controllers\LockerController::class, 'createSecret']);
Route::post('/lockers/{locker}/save-secret', [\App\Http\Controllers\LockerController::class, 'saveSecret']);
Route::post('/lockers/{locker}/update-secret', [\App\Http\Controllers\LockerController::class, 'updateSecret']);
Route::post('/lockers/upsert/secret', [\App\Http\Controllers\LockerController::class, 'upsertSecret']);
Route::post('/lockers/{id}/query-update-secret', [\App\Http\Controllers\LockerController::class, 'queryUpdateSecret']);
Route::get('/lockers/{locker}/read-tags', [\App\Http\Controllers\LockerController::class, 'readTags']);
Route::get('/lockers/find/{id}/tags', [\App\Http\Controllers\LockerController::class, 'findTags']);
Route::get('/lockers/pluck/tags', [\App\Http\Controllers\LockerController::class, 'pluckTags']);
Route::post('/lockers/create/tags', [\App\Http\Controllers\LockerController::class, 'createTags']);
Route::post('/lockers/{locker}/save-tags', [\App\Http\Controllers\LockerController::class, 'saveTags']);
Route::post('/lockers/{locker}/update-tags', [\App\Http\Controllers\LockerController::class, 'updateTags']);
Route::post('/lockers/upsert/tags', [\App\Http\Controllers\LockerController::class, 'upsertTags']);
Route::post('/lockers/{id}/query-update-tags', [\App\Http\Controllers\LockerController::class, 'queryUpdateTags']);
Route::get('/lockers/{locker}/read-jnote', [\App\Http\Controllers\LockerController::class, 'readJnote']);
Route::get('/lockers/find/{id}/jnote', [\App\Http\Controllers\LockerController::class, 'findJnote']);
Route::get('/lockers/pluck/jnote', [\App\Http\Controllers\LockerController::class, 'pluckJnote']);
Route::post('/lockers/create/jnote', [\App\Http\Controllers\LockerController::class, 'createJnote']);
Route::post('/lockers/{locker}/save-jnote', [\App\Http\Controllers\LockerController::class, 'saveJnote']);
Route::post('/lockers/{locker}/update-jnote', [\App\Http\Controllers\LockerController::class, 'updateJnote']);
Route::post('/lockers/upsert/jnote', [\App\Http\Controllers\LockerController::class, 'upsertJnote']);
Route::post('/lockers/{id}/query-update-jnote', [\App\Http\Controllers\LockerController::class, 'queryUpdateJnote']);
Route::get('/lockers/{locker}/read-items', [\App\Http\Controllers\LockerController::class, 'readItems']);
Route::get('/lockers/find/{id}/items', [\App\Http\Controllers\LockerController::class, 'findItems']);
Route::get('/lockers/pluck/items', [\App\Http\Controllers\LockerController::class, 'pluckItems']);
Route::post('/lockers/create/items', [\App\Http\Controllers\LockerController::class, 'createItems']);
Route::post('/lockers/{locker}/save-items', [\App\Http\Controllers\LockerController::class, 'saveItems']);
Route::post('/lockers/{locker}/update-items', [\App\Http\Controllers\LockerController::class, 'updateItems']);
Route::post('/lockers/upsert/items', [\App\Http\Controllers\LockerController::class, 'upsertItems']);
Route::post('/lockers/{id}/query-update-items', [\App\Http\Controllers\LockerController::class, 'queryUpdateItems']);
Route::get('/lockers/{locker}/read-shape', [\App\Http\Controllers\LockerController::class, 'readShape']);
Route::get('/lockers/find/{id}/shape', [\App\Http\Controllers\LockerController::class, 'findShape']);
Route::get('/lockers/pluck/shape', [\App\Http\Controllers\LockerController::class, 'pluckShape']);
Route::post('/lockers/create/shape', [\App\Http\Controllers\LockerController::class, 'createShape']);
Route::post('/lockers/{locker}/save-shape', [\App\Http\Controllers\LockerController::class, 'saveShape']);
Route::post('/lockers/{locker}/update-shape', [\App\Http\Controllers\LockerController::class, 'updateShape']);
Route::post('/lockers/upsert/shape', [\App\Http\Controllers\LockerController::class, 'upsertShape']);
Route::post('/lockers/{id}/query-update-shape', [\App\Http\Controllers\LockerController::class, 'queryUpdateShape']);
Route::get('/lockers/{locker}/read-vault', [\App\Http\Controllers\LockerController::class, 'readVault']);
Route::get('/lockers/find/{id}/vault', [\App\Http\Controllers\LockerController::class, 'findVault']);
Route::get('/lockers/pluck/vault', [\App\Http\Controllers\LockerController::class, 'pluckVault']);
Route::post('/lockers/create/vault', [\App\Http\Controllers\LockerController::class, 'createVault']);
Route::post('/lockers/{locker}/save-vault', [\App\Http\Controllers\LockerController::class, 'saveVault']);
Route::post('/lockers/{locker}/update-vault', [\App\Http\Controllers\LockerController::class, 'updateVault']);
Route::post('/lockers/upsert/vault', [\App\Http\Controllers\LockerController::class, 'upsertVault']);
Route::post('/lockers/{id}/query-update-vault', [\App\Http\Controllers\LockerController::class, 'queryUpdateVault']);
Route::get('/lockers/{locker}/read-bag', [\App\Http\Controllers\LockerController::class, 'readBag']);
Route::get('/lockers/find/{id}/bag', [\App\Http\Controllers\LockerController::class, 'findBag']);
Route::get('/lockers/pluck/bag', [\App\Http\Controllers\LockerController::class, 'pluckBag']);
Route::post('/lockers/create/bag', [\App\Http\Controllers\LockerController::class, 'createBag']);
Route::post('/lockers/{locker}/save-bag', [\App\Http\Controllers\LockerController::class, 'saveBag']);
Route::post('/lockers/{locker}/update-bag', [\App\Http\Controllers\LockerController::class, 'updateBag']);
Route::post('/lockers/upsert/bag', [\App\Http\Controllers\LockerController::class, 'upsertBag']);
Route::post('/lockers/{id}/query-update-bag', [\App\Http\Controllers\LockerController::class, 'queryUpdateBag']);
Route::get('/lockers/{locker}/read-pin', [\App\Http\Controllers\LockerController::class, 'readPin']);
Route::get('/lockers/find/{id}/pin', [\App\Http\Controllers\LockerController::class, 'findPin']);
Route::get('/lockers/pluck/pin', [\App\Http\Controllers\LockerController::class, 'pluckPin']);
Route::post('/lockers/create/pin', [\App\Http\Controllers\LockerController::class, 'createPin']);
Route::post('/lockers/{locker}/save-pin', [\App\Http\Controllers\LockerController::class, 'savePin']);
Route::post('/lockers/{locker}/update-pin', [\App\Http\Controllers\LockerController::class, 'updatePin']);
Route::post('/lockers/upsert/pin', [\App\Http\Controllers\LockerController::class, 'upsertPin']);
Route::post('/lockers/{id}/query-update-pin', [\App\Http\Controllers\LockerController::class, 'queryUpdatePin']);
Route::post('/lockers/create/tags-text', [\App\Http\Controllers\LockerController::class, 'createTagsText']);
Route::post('/lockers/create/jnote-text', [\App\Http\Controllers\LockerController::class, 'createJnoteText']);
Route::post('/lockers/create/items-text', [\App\Http\Controllers\LockerController::class, 'createItemsText']);
Route::post('/lockers/create/shape-text', [\App\Http\Controllers\LockerController::class, 'createShapeText']);
Route::post('/lockers/create/vault-text', [\App\Http\Controllers\LockerController::class, 'createVaultText']);
Route::post('/lockers/create/bag-text', [\App\Http\Controllers\LockerController::class, 'createBagText']);
Route::get('/lockers/{locker}', [\App\Http\Controllers\LockerController::class, 'show']);
Route::get('/lockers/{locker}/array', [\App\Http\Controllers\LockerController::class, 'showArray']);
Route::get('/cards/{card}', [\App\Http\Controllers\LockerController::class, 'showCard']);
