<?php

use App\Http\Controllers\AnchorController;
use App\Http\Controllers\DefaultsController;
use App\Http\Controllers\HookController;
use App\Http\Controllers\KiteController;
use App\Http\Controllers\LedgerController;
use App\Http\Controllers\MapController;
use App\Http\Controllers\NoteController;
use App\Http\Controllers\ParamsController;
use App\Http\Controllers\PinController;
use App\Http\Controllers\PlyController;
use App\Http\Controllers\QuillController;
use App\Http\Controllers\RaftController;
use App\Http\Controllers\ReelController;
use App\Http\Controllers\SkiffController;
use App\Http\Controllers\SpoolController;
use App\Http\Controllers\StrictController;
use App\Http\Controllers\TagController;
use App\Http\Controllers\TallyController;
use Illuminate\Support\Facades\Route;

// The routes of php/tests/fixtures/route-methods.json, in its order, outside the middleware groups.
Route::post('route-methods/quills/new', [QuillController::class, 'store']);
Route::get('route-methods/quills/{quill}', [QuillController::class, 'show']);
Route::resource('route-methods/kites', KiteController::class);
Route::post('route-methods/spools/new', [SpoolController::class, 'store']);
Route::get('route-methods/spools/{spool}', [SpoolController::class, 'show'])->where('spool', '[0-9]+');
Route::get('route-methods/reels/{reel}/wind', [ReelController::class, 'wind'])->where('reel', '[0-9]+');
Route::get('route-methods/reels/{reel}/{step}', [ReelController::class, 'step']);
Route::get('route-methods/hooks/{hook}/tie', [HookController::class, 'tie'])->where('hook', '[0-9]+');
Route::get('route-methods/hooks/{hook}/{knot}', [HookController::class, 'knot'])->where('knot', '[0-9]+');
Route::post('route-methods/maps/new', [MapController::class, 'store']);
Route::get('route-methods/maps/{map?}', [MapController::class, 'show']);
Route::get('route-methods/tags/{tag}', [TagController::class, 'show'])->where('tag', '\d+');
Route::get('route-methods/notes/{note}', [NoteController::class, 'show'])->where('note', '.*');
Route::pattern('pin', '[0-9]+');
Route::get('route-methods/pins/{pin}', [PinController::class, 'show']);
Route::get('route-methods/anchors/{anchor}', [AnchorController::class, 'show'])->where('anchor', '^\d+$|^new$');
Route::get('route-methods/anchors/{word}', [AnchorController::class, 'word']);
Route::get('route-methods/plies/{ply}-{fold}', [PlyController::class, 'show'])->where('ply', '[a-z]+$');
Route::get('route-methods/kinds/{kind?}', [DefaultsController::class, 'kind']);
Route::get('route-methods/pages/{page?}', [DefaultsController::class, 'page']);
Route::get('route-methods/shelves/{shelf?}', [DefaultsController::class, 'shelf'])->defaults('shelf', 'top');
Route::get('route-methods/trails/{from?}/{to?}', [DefaultsController::class, 'trail']);
Route::get('route-methods/docks/{dock}/{berth?}', [DefaultsController::class, 'dock']);
Route::get('route-methods/lanes/{lane?}', [DefaultsController::class, 'lane'])->where('lane', '[0-9]+');
Route::get('route-methods/badges/{badge?}', [DefaultsController::class, 'badge']);
Route::get('route-methods/charts/{map?}', [DefaultsController::class, 'chart']);
Route::get('route-methods/seas/{map?}', [DefaultsController::class, 'chart'])->defaults('map', 'sea');
Route::post('route-methods/tallies/new', [TallyController::class, 'store']);
Route::get('route-methods/tallies/{tally}', [DefaultsController::class, 'tally']);
Route::get('route-methods/buoys/{buoy?}', [DefaultsController::class, 'buoy']);
Route::get('route-methods/sums/{sum}', fn (int $sum) => 'route GET|HEAD route-methods/sums/{sum} sum='.$sum);
Route::get('route-methods/stricts/{strict}', [StrictController::class, 'show']);
Route::get('route-methods/rafts/{raft}', [RaftController::class, 'show']);
Route::post('route-methods/skiffs', [SkiffController::class, 'store']);
Route::put('route-methods/skiffs', [SkiffController::class, 'store']);
Route::post('route-methods/skiffs/docs', [SkiffController::class, 'attach']);

// Outside the table: handlers whose parameters PHP passes by position, not by name.
Route::get('params/swap/{a}/{b}', [ParamsController::class, 'swap']);
Route::domain('{account}.params.test')->get('params/host/{id}', [ParamsController::class, 'host']);

// Outside the table: handlers that take a bound model and validate the request.
Route::middleware('api')->group(function () {
    Route::patch('api/barges/{barge}', [\App\Http\Controllers\BargeController::class, 'rename']);
    Route::patch('api/barges/{barge}/chests/{chest}', [\App\Http\Controllers\BargeController::class, 'move']);
    Route::patch('api/barges/{barge}/tons/{tons}', [\App\Http\Controllers\BargeController::class, 'weigh']);
    Route::patch('api/barges/{barge}/seal', [\App\Http\Controllers\BargeController::class, 'seal']);
    Route::patch('api/barges/{barge}/rig/{rig}', [\App\Http\Controllers\BargeController::class, 'rig']);
    Route::patch('api/barges/{barge}/load', [\App\Http\Controllers\BargeController::class, 'load']);
    // Rules that ask the database for a row.
    Route::post('api/chests', [\App\Http\Controllers\ChestController::class, 'store']);
    Route::put('api/chests/{chest}', [\App\Http\Controllers\ChestController::class, 'update']);
    Route::put('api/chests/{chest}/move', [\App\Http\Controllers\ChestController::class, 'move']);
});

// Pages: anonymous components, slots, `compact()`, `route()` with parameters, `@error`.
Route::middleware('web')->group(function () {
    Route::get('ledger/{page}', [LedgerController::class, 'show'])->name('ledger.show');
    Route::get('ledger-barges/{barge}', [LedgerController::class, 'barge'])->name('ledger.barge');
    Route::get('ledger-form', [LedgerController::class, 'form'])->name('ledger.form');
    Route::post('ledger', [LedgerController::class, 'store'])->name('ledger.store');
    Route::get('ledger-fleet', [LedgerController::class, 'fleet'])->name('ledger.fleet');
    Route::get('ledger-anchors', [LedgerController::class, 'anchors'])->name('ledger.anchors');
    Route::get('ledger-barges/{barge}/anchors', [LedgerController::class, 'moored'])->name('ledger.barge.anchors');
    Route::get('ledger-assets', [LedgerController::class, 'assets'])->name('ledger.assets');
    Route::get('ledger-barges/{barge}/loaded', [LedgerController::class, 'loaded'])->name('ledger.barge.loaded');
    Route::get('ledger-barges/{barge}/json', [LedgerController::class, 'json'])->name('ledger.barge.json');
    Route::get('ledger-barges/{barge}/when', [LedgerController::class, 'when'])->name('ledger.barge.when');
    Route::get('ledger-crews', [LedgerController::class, 'crews'])->name('ledger.crews');
    Route::get('ledger-crews/short', [LedgerController::class, 'short'])->name('ledger.crews.short');
    Route::get('ledger-barges/{barge}/crews', [LedgerController::class, 'aboard'])->name('ledger.barge.crews');
    Route::get('ledger-badges', [LedgerController::class, 'badges'])->name('ledger.badges');
    Route::get('ledger-givers', [LedgerController::class, 'givers'])->name('ledger.givers');
    Route::get('ledger-counted', [LedgerController::class, 'counted'])->name('ledger.counted');
});

// Handlers that return API resources.
Route::middleware('api')->controller(\App\Http\Controllers\ShelfController::class)->group(function (): void {
    Route::get('api/shelves', 'index');
    Route::post('api/shelves', 'store');
    Route::get('api/books', 'books');
    Route::get('api/shelves/{shelf}', 'show');
    Route::patch('api/shelves/{shelf}', 'rename');
    Route::get('api/shelves/{shelf}/full', 'full');
    Route::get('api/shelves/{shelf}/loaded', 'loaded');
    Route::get('api/shelves/{shelf}/inside', 'inside');
    Route::get('api/shelves/{shelf}/more', 'more');
    Route::get('api/shelves/{shelf}/accepted', 'accepted');
    Route::get('api/rooms/{room}', 'room');
});

// Handlers that answer with a page of models.
Route::middleware('api')->controller(\App\Http\Controllers\BookPageController::class)->group(function (): void {
    Route::get('api/pages/books', 'books');
    Route::get('api/pages/own', 'own');
    Route::get('api/pages/shelves/{shelf}', 'json');
    Route::get('api/pages/kept', 'kept');
    Route::get('api/pages/simple', 'simple');
    Route::get('api/pages/rest', 'rest');
});

// Redirects that read and write the session.
Route::middleware('web')->controller(\App\Http\Controllers\FlashController::class)->group(function (): void {
    Route::get('flash/done', 'done')->name('flash.done');
    Route::get('flash/named/{who}', 'named');
    Route::get('flash/helper', 'helper');
    Route::get('flash/facade', 'facade');
    Route::get('flash/back', 'back');
    Route::get('flash/plain-back', 'plainBack');
    Route::get('flash/input', 'input');
    Route::get('flash/refuse', 'refuse');
    Route::get('flash/message', 'message');
    Route::get('flash/store', 'store');
    Route::get('flash/intended', 'intended');
});

// Models a request creates without every column, and updates with the keys it may leave out.
Route::middleware('api')->controller(\App\Http\Controllers\BookIntakeController::class)->group(function (): void {
    Route::post('api/books', 'store');
    Route::post('api/books/plain', 'plain');
    Route::post('api/books/branch', 'branch');
    Route::post('api/books/bound', 'bound');
    Route::post('api/books/given', 'given');
    Route::post('api/books/page', 'page');
    Route::patch('api/books/{book}', 'change');
});
