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
Route::post('/chronlets/{chronlet}/save-jstamp', [\App\Http\Controllers\ChronletController::class, 'saveJstamp']);
Route::post('/chronlets/{chronlet}/update-jstamp', [\App\Http\Controllers\ChronletController::class, 'updateJstamp']);
Route::post('/chronlets/upsert/jstamp', [\App\Http\Controllers\ChronletController::class, 'upsertJstamp']);
Route::post('/chronlets/{chronlet}/save-kstamp', [\App\Http\Controllers\ChronletController::class, 'saveKstamp']);
Route::post('/chronlets/{chronlet}/update-kstamp', [\App\Http\Controllers\ChronletController::class, 'updateKstamp']);
Route::post('/chronlets/upsert/kstamp', [\App\Http\Controllers\ChronletController::class, 'upsertKstamp']);
Route::post('/chronlets/{chronlet}/save-wstamp', [\App\Http\Controllers\ChronletController::class, 'saveWstamp']);
Route::post('/chronlets/{chronlet}/update-wstamp', [\App\Http\Controllers\ChronletController::class, 'updateWstamp']);
Route::post('/chronlets/upsert/wstamp', [\App\Http\Controllers\ChronletController::class, 'upsertWstamp']);
Route::post('/chronlets/{chronlet}/save-pstamp', [\App\Http\Controllers\ChronletController::class, 'savePstamp']);
Route::post('/chronlets/{chronlet}/update-pstamp', [\App\Http\Controllers\ChronletController::class, 'updatePstamp']);
Route::post('/chronlets/upsert/pstamp', [\App\Http\Controllers\ChronletController::class, 'upsertPstamp']);
Route::post('/chronlets/{chronlet}/save-fstamp', [\App\Http\Controllers\ChronletController::class, 'saveFstamp']);
Route::post('/chronlets/{chronlet}/update-fstamp', [\App\Http\Controllers\ChronletController::class, 'updateFstamp']);
Route::post('/chronlets/upsert/fstamp', [\App\Http\Controllers\ChronletController::class, 'upsertFstamp']);
Route::post('/chronlets/{chronlet}/save-tstamp', [\App\Http\Controllers\ChronletController::class, 'saveTstamp']);
Route::post('/chronlets/{chronlet}/update-tstamp', [\App\Http\Controllers\ChronletController::class, 'updateTstamp']);
Route::post('/chronlets/upsert/tstamp', [\App\Http\Controllers\ChronletController::class, 'upsertTstamp']);
Route::post('/chronlets/{chronlet}/save-vstamp', [\App\Http\Controllers\ChronletController::class, 'saveVstamp']);
Route::post('/chronlets/{chronlet}/update-vstamp', [\App\Http\Controllers\ChronletController::class, 'updateVstamp']);
Route::post('/chronlets/upsert/vstamp', [\App\Http\Controllers\ChronletController::class, 'upsertVstamp']);
Route::post('/chronlets/{chronlet}/save-qday', [\App\Http\Controllers\ChronletController::class, 'saveQday']);
Route::post('/chronlets/{chronlet}/update-qday', [\App\Http\Controllers\ChronletController::class, 'updateQday']);
Route::post('/chronlets/upsert/qday', [\App\Http\Controllers\ChronletController::class, 'upsertQday']);
Route::post('/chronlets/{chronlet}/save-qrate', [\App\Http\Controllers\ChronletController::class, 'saveQrate']);
Route::post('/chronlets/{chronlet}/update-qrate', [\App\Http\Controllers\ChronletController::class, 'updateQrate']);
Route::post('/chronlets/upsert/qrate', [\App\Http\Controllers\ChronletController::class, 'upsertQrate']);
Route::post('/chronlets/{chronlet}/save-created_at', [\App\Http\Controllers\ChronletController::class, 'saveCreatedAt']);
Route::post('/chronlets/{chronlet}/update-created_at', [\App\Http\Controllers\ChronletController::class, 'updateCreatedAt']);
Route::post('/chronlets/upsert/created_at', [\App\Http\Controllers\ChronletController::class, 'upsertCreatedAt']);
Route::post('/chronlets/{chronlet}/update-jstamp-null', [\App\Http\Controllers\ChronletController::class, 'updateJstampNull']);
Route::post('/chronlets/{chronlet}/update-jstamp-text', [\App\Http\Controllers\ChronletController::class, 'updateJstampText']);
Route::post('/chronlets/{chronlet}/save-jstamp-text', [\App\Http\Controllers\ChronletController::class, 'saveJstampText']);
Route::post('/chronlets/{chronlet}/update-label-jstamp', [\App\Http\Controllers\ChronletController::class, 'updateLabelJstamp']);
Route::post('/chronlets/{chronlet}/update-label-qrate', [\App\Http\Controllers\ChronletController::class, 'updateLabelQrate']);
Route::post('/chronsets/{chronset}/save-xstamp', [\App\Http\Controllers\ChronletController::class, 'saveXstamp']);
Route::post('/chronsets/{chronset}/update-xstamp', [\App\Http\Controllers\ChronletController::class, 'updateXstamp']);
Route::post('/chronsets/upsert/xstamp', [\App\Http\Controllers\ChronletController::class, 'upsertXstamp']);
Route::post('/chronsets/{chronset}/save-ystamp', [\App\Http\Controllers\ChronletController::class, 'saveYstamp']);
Route::post('/chronsets/{chronset}/update-ystamp', [\App\Http\Controllers\ChronletController::class, 'updateYstamp']);
Route::post('/chronsets/upsert/ystamp', [\App\Http\Controllers\ChronletController::class, 'upsertYstamp']);
Route::post('/chronsets/{chronset}/save-zstamp', [\App\Http\Controllers\ChronletController::class, 'saveZstamp']);
Route::post('/chronsets/{chronset}/update-zstamp', [\App\Http\Controllers\ChronletController::class, 'updateZstamp']);
Route::post('/chronsets/upsert/zstamp', [\App\Http\Controllers\ChronletController::class, 'upsertZstamp']);
Route::post('/chronsets/{chronset}/save-created-at', [\App\Http\Controllers\ChronletController::class, 'saveChronsetCreatedAt']);
Route::post('/chronsets/{chronset}/update-created-at', [\App\Http\Controllers\ChronletController::class, 'updateChronsetCreatedAt']);
Route::post('/chronsets/upsert/created-at', [\App\Http\Controllers\ChronletController::class, 'upsertChronsetCreatedAt']);
Route::post('/timelets/text', [\App\Http\Controllers\TimeletController::class, 'storeText']);
Route::post('/timelets/literal', [\App\Http\Controllers\TimeletController::class, 'storeLiteral']);
Route::post('/timelets/now', [\App\Http\Controllers\TimeletController::class, 'storeNow']);
Route::post('/timelets/rstamp', [\App\Http\Controllers\TimeletController::class, 'storeRstamp']);
Route::post('/timelets/mstamp', [\App\Http\Controllers\TimeletController::class, 'storeMstamp']);
Route::post('/timelets/shown', [\App\Http\Controllers\TimeletController::class, 'storeShown']);
Route::get('/timelets/{timelet}', [\App\Http\Controllers\TimeletController::class, 'show']);
Route::get('/timelets/{timelet}/label', [\App\Http\Controllers\TimeletController::class, 'label']);
Route::get('/timelets/{timelet}/stamp', [\App\Http\Controllers\TimeletController::class, 'stamp']);
Route::get('/timelets/{timelet}/stamp-set', [\App\Http\Controllers\TimeletController::class, 'stampSet']);
Route::get('/timelet-stamps', [\App\Http\Controllers\TimeletController::class, 'pluck']);
Route::get('/timelet-columns', [\App\Http\Controllers\TimeletController::class, 'columns']);
Route::get('/timelet-since', [\App\Http\Controllers\TimeletController::class, 'since']);
Route::get('/timelet-since/{at}', [\App\Http\Controllers\TimeletController::class, 'sinceGiven']);
Route::get('/hidelets/{hidelet}', [\App\Http\Controllers\TimeletController::class, 'hidden']);
Route::get('/chronlets/{chronlet}/tstamp', [\App\Http\Controllers\TimeletController::class, 'chronletTstamp']);
Route::get('/stampsets/{stampset}/a', [\App\Http\Controllers\StampsetController::class, 'aRead']);
Route::post('/stampsets/a', [\App\Http\Controllers\StampsetController::class, 'aWrite']);
Route::post('/stampsets/b', [\App\Http\Controllers\StampsetController::class, 'bWrite']);
Route::get('/formatsets/{formatset}', [\App\Http\Controllers\StampsetController::class, 'formatRead']);
Route::get('/traitsets/{traitset}', [\App\Http\Controllers\StampsetController::class, 'traitRead']);
Route::get('/mergesets/{mergeset}', [\App\Http\Controllers\StampsetController::class, 'mergeRead']);
Route::get('/logicsets/{logicset}', [\App\Http\Controllers\StampsetController::class, 'logicRead']);
Route::post('/timelets/day', [\App\Http\Controllers\TimeletController::class, 'storeDay']);
Route::get('/timelets/{timelet}/day', [\App\Http\Controllers\TimeletController::class, 'day']);
Route::get('/timelet-day-since', [\App\Http\Controllers\TimeletController::class, 'daySince']);
Route::get('/chronlets/{chronlet}/wstamp', [\App\Http\Controllers\ChronletReadController::class, 'wstamp']);
Route::get('/chronlets/{chronlet}', [\App\Http\Controllers\ChronletReadController::class, 'show']);
Route::post('/heirlets/keep/note', [\App\Http\Controllers\HeirletController::class, 'keepNote']);
Route::post('/heirlets/keep/pin', [\App\Http\Controllers\HeirletController::class, 'keepPin']);
Route::post('/heirlets/keep/list', [\App\Http\Controllers\HeirletController::class, 'keepList']);
Route::post('/heirlets/keep/at', [\App\Http\Controllers\HeirletController::class, 'keepAt']);
Route::post('/heirlets/create/note', [\App\Http\Controllers\HeirletController::class, 'createNote']);
Route::post('/heirlets/create/at', [\App\Http\Controllers\HeirletController::class, 'createAt']);
Route::post('/heirlets/create/list', [\App\Http\Controllers\HeirletController::class, 'createList']);
Route::post('/heirlets/{heirlet}/save-note', [\App\Http\Controllers\HeirletController::class, 'saveNote']);
Route::post('/heirlets/{heirlet}/save-pin', [\App\Http\Controllers\HeirletController::class, 'savePin']);
Route::post('/heirlets/{heirlet}/save-pin-same', [\App\Http\Controllers\HeirletController::class, 'savePinSame']);
Route::post('/heirlets/query/{id}/note', [\App\Http\Controllers\HeirletController::class, 'queryNote']);
Route::post('/heirlets/query/{id}/at', [\App\Http\Controllers\HeirletController::class, 'queryAt']);
Route::post('/heirlets/fresh/note', [\App\Http\Controllers\HeirletController::class, 'freshNote']);
Route::post('/heirlets/fresh/pin', [\App\Http\Controllers\HeirletController::class, 'freshPin']);
Route::post('/heirlets/fresh/list', [\App\Http\Controllers\HeirletController::class, 'freshList']);
Route::post('/heirlets/{heirlet}/save-pin-same-plain', [\App\Http\Controllers\HeirletController::class, 'savePinSamePlain']);
Route::post('/heirlets/{heirlet}/save-note-same', [\App\Http\Controllers\HeirletController::class, 'saveNoteSame']);
