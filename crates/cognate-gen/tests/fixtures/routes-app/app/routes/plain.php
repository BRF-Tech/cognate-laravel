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

// Rows written before the last validated value is read.
Route::middleware('api')->controller(\App\Http\Controllers\HamperController::class)->group(function (): void {
    Route::post('api/hampers', 'store');
    Route::post('api/hampers/weigh', 'weigh');
    Route::post('api/hampers/ship', 'ship');
    Route::post('api/hampers/crew', 'crew');
    Route::post('api/hampers/book', 'book');
    Route::post('api/hampers/seal', 'seal');
    Route::post('api/hampers/pack', 'pack');
    Route::post('api/hampers/recheck', 'recheck');
});

// A created or updated model as the answer, with a column and a relation its JSON leaves out.
Route::middleware('api')->controller(\App\Http\Controllers\SatchelController::class)->group(function (): void {
    Route::post('api/satchels', 'store');
    Route::post('api/satchels/open', 'open');
    Route::post('api/satchels/wear', 'wear');
    Route::put('api/satchels/{satchel}', 'change');
    Route::put('api/panniers/{pannier}', 'swap');
    Route::post('api/satchels/send', 'send');
    Route::post('api/satchels/carry', 'carry');
    Route::put('api/panniers/{pannier}/strap', 'strap');
    Route::post('api/satchels/tag', 'tag');
    Route::put('api/satchels/{satchel}/tag', 'retag');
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

// Handlers that write a many-to-many relation's join table.
Route::middleware('api')->controller(\App\Http\Controllers\BandController::class)->group(function (): void {
    Route::get('api/bands', 'index');
    Route::put('api/bands/{band}/skills', 'sync');
    Route::put('api/bands/{band}/given', 'given');
    Route::delete('api/bands/{band}/skills', 'clear');
    Route::patch('api/bands/{band}/keep', 'keep');
    Route::patch('api/bands/{band}/toggle', 'toggle');
    Route::post('api/bands/{band}/skills/{skill}', 'attach');
    Route::post('api/bands/{band}/skills', 'add');
    Route::delete('api/bands/{band}/skills/{skill}', 'detach');
    Route::patch('api/bands/{band}/leave', 'leave');
    Route::delete('api/bands/{band}/all', 'none');
    Route::put('api/bands/{band}/together', 'together');
    Route::put('api/bands/{band}/trainings', 'train');
    Route::get('api/bands/{band}/day', 'day');
});

// Clauses a query has only when the request asks for them.
Route::middleware('api')->controller(\App\Http\Controllers\BookPageController::class)->group(function (): void {
    Route::get('api/pages/found', 'found');
    Route::get('api/pages/like', 'like');
    Route::get('api/pages/counted', 'counted');
    Route::get('api/pages/busy', 'busy');
});

// Counts of a query, a relation and a collection.
Route::middleware('api')->controller(\App\Http\Controllers\ParcelCountController::class)->group(function (): void {
    Route::get('api/counts', 'all');
    Route::get('api/counts/scoped', 'scoped');
    Route::get('api/counts/listed', 'listed');
    Route::get('api/counts/chosen', 'chosen');
    Route::get('api/counts/odd', 'odd');
    Route::get('api/counts/depots/{depot}', 'depot');
    Route::get('api/counts/depots/{depot}/loaded', 'loaded');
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
    Route::post('api/shelves/{shelf}/books', 'shelve');
    Route::patch('api/books/{book}/refile', 'refile');
});

// Text compared with an integer column: the database reads it.
Route::middleware('api')->controller(\App\Http\Controllers\TextKeyController::class)->group(function (): void {
    Route::get('api/keys/same/{text}', 'same');
    Route::get('api/keys/shelf/{text}', 'shelf');
    Route::get('api/keys/other/{text}', 'other');
    Route::get('api/keys/below/{text}', 'below');
    Route::get('api/keys/either/{text}', 'either');
    Route::get('api/keys/found/{text}', 'found');
    Route::get('api/keys/sure/{text}', 'sure');
    Route::get('api/keys/asked', 'asked');
    Route::get('api/keys/asked-shelf', 'askedShelf');
    Route::get('api/keys/asked-found', 'askedFound');
    Route::get('api/keys/listed', 'listed');
    Route::get('api/keys/maybe', 'maybe');
    Route::get('api/keys/bound/{book}', 'bound');
});

// A form's text written to an integer column and to a column with an enum cast.
Route::middleware('api')->controller(\App\Http\Controllers\ParcelFormController::class)->group(function (): void {
    Route::post('api/parcels', 'store');
    Route::put('api/parcels/{parcel}', 'change');
    Route::post('api/parcels/open', 'open');
    Route::get('api/parcels/{parcel}', 'show');
});

// Pages whose views call methods of their model, and those of the app's own view namespace.
Route::middleware('web')->controller(\App\Http\Controllers\SailController::class)->group(function (): void {
    Route::get('sails/{barge}/card', 'card');
    Route::get('sails/{barge}/sides', 'sides');
    Route::get('sails/{barge}/crew', 'crew');
    Route::get('sails/{barge}/dates', 'dates');
    Route::get('sails/{barge}/branch', 'branch');
    Route::get('sails/{barge}/flag', 'flag');
    Route::get('sails/{barge}/bow', 'bow');
    Route::get('sails/{barge}/dock', 'dock');
    Route::get('sails/{barge}/moment', 'moment');
    Route::get('sails/{barge}/listed', 'listed');
    Route::get('sails/{barge}/drawn', 'drawn');
    Route::get('sails/{barge}/first', 'first');
    Route::get('sails/{barge}/whole', 'whole');
});

Route::middleware('web')->controller(\App\Http\Controllers\LanternController::class)->group(function (): void {
    Route::get('lanterns/{colour}', 'dark');
    Route::get('lanterns/{colour}/lit', 'lit');
});

// A null where a response's body goes, and a column's cast where pluck() and toArray() read it.
Route::middleware('api')->controller(\App\Http\Controllers\LocketController::class)->group(function (): void {
    Route::get('api/lockets/none', 'none');
    Route::get('api/lockets/bare', 'bare');
    Route::get('api/lockets/gone', 'gone');
    Route::get('api/lockets/emptied', 'emptied');
    Route::get('api/lockets/column', 'column');
    Route::get('api/lockets/filled', 'filled');
    Route::get('api/lockets/name', 'name');
    Route::get('api/lockets/wrapped', 'wrapped');
    Route::get('api/lockets/listed', 'listed');
    Route::get('api/lockets/nothing', 'nothing');
    Route::get('api/lockets/missing', 'missing');
    Route::get('api/lockets/held', 'held');
    Route::get('api/lockets/returned-column', 'returnedColumn');
    Route::get('api/lockets/returned-notes', 'returnedNotes');
    Route::get('api/lockets/returned-text', 'returnedText');
    Route::get('api/lockets/returned-false', 'returnedFalse');
    Route::get('api/lockets/answer-null', 'answerNull');
    Route::get('api/lockets/answer-none', 'answerNone');
    Route::get('api/lockets/answer-missing', 'answerMissing');
    Route::get('api/lockets/answer-held', 'answerHeld');
    Route::get('api/lockets/answer-column', 'answerColumn');
    Route::get('api/lockets/answer-notes', 'answerNotes');
    Route::get('api/lockets/answer-number', 'answerNumber');
    Route::get('api/lockets/answer-true', 'answerTrue');
    Route::get('api/lockets/answer-false', 'answerFalse');
    Route::get('api/lockets/answer-list', 'answerList');
    Route::get('api/lockets/pluck-notes', 'pluckNotes');
    Route::get('api/lockets/pluck-extra', 'pluckExtra');
    Route::get('api/lockets/pluck-state', 'pluckState');
    Route::get('api/lockets/pluck-was', 'pluckWas');
    Route::get('api/lockets/pluck-opened', 'pluckOpened');
    Route::get('api/lockets/pluck-closed', 'pluckClosed');
    Route::get('api/lockets/pluck-created', 'pluckCreated');
    Route::get('api/lockets/pluck-name', 'pluckName');
    Route::get('api/lockets/all', 'all');
    Route::get('api/lockets/some', 'some');
    Route::get('api/lockets/names', 'names');
    Route::get('api/lockets/one', 'one');
    Route::get('api/lockets/found', 'found');
});

// Find-or-creates of models with observers.
Route::middleware('api')->controller(\App\Http\Controllers\BuoyController::class)->group(function (): void {
    Route::post('api/buoys', 'store');
    Route::post('api/buoys/inside', 'inside');
    Route::post('api/buoys/caught', 'caught');
    Route::post('api/buoys/moor', 'moor');
    Route::post('api/buoys/sound', 'sound');
    Route::post('api/markers', 'mark');
    Route::post('api/slips', 'slip');
    Route::get('api/buoys/chart', 'chart');
});

// Counted loops, keyed collections, value objects and exceptions used as values.
Route::middleware('api')->controller(\App\Http\Controllers\SkeinController::class)->group(function (): void {
    Route::post('api/skeins', 'store');
    Route::post('api/skeins/walk', 'walk');
    Route::post('api/skeins/reach', 'reach');
    Route::post('api/skeins/tally', 'tally');
    Route::post('api/skeins/sort', 'sort');
    Route::post('api/skeins/tie', 'tie');
    Route::post('api/skeins/weave/{pattern}/{zone}', 'weave');
    Route::get('api/skeins/knot/{zone}', 'knot');
    Route::get('api/skeins/sift', 'sift');
    Route::post('api/skeins/sift', 'sift');
    Route::post('api/skeins/spread', 'spread');
    Route::post('api/skeins/load/{id}', 'load');
    Route::get('api/skeins/spell', 'spell');
    Route::post('api/skeins/spell', 'spell');
    Route::post('api/skeins/hush', 'hush');
});

// Language lines whose key the request gives, as text.
Route::middleware('api')->controller(\App\Http\Controllers\LoomController::class)->group(function (): void {
    Route::post('api/looms/text', 'text');
    Route::post('api/looms/store', 'store');
    Route::post('api/looms/late', 'late');
    Route::post('api/looms/loud', 'loud');
    Route::post('api/looms/line', 'line');
    Route::post('api/looms/page', 'page');
});

// Coupons printed in loops by a service, and used once under a row lock.
Route::middleware('api')->controller(\App\Http\Controllers\CouponController::class)->group(function (): void {
    Route::post('api/coupons/issue', 'issue');
    Route::post('api/coupons/number', 'number');
    Route::post('api/coupons/inside', 'inside');
    Route::post('api/coupons/punch', 'punch');
    Route::post('api/coupons/rolls/{id}', 'resize');
});

// Models of another connection than the current one.
Route::middleware('api')->controller(\App\Http\Controllers\LogbookController::class)->group(function (): void {
    Route::post('api/logbook/open', 'open');
    Route::post('api/logbook/reopen', 'reopen');
    Route::post('api/logbook/keep', 'keep');
    Route::post('api/logbook/renew', 'renew');
    Route::post('api/logbook/make', 'make');
    Route::post('api/logbook/show', 'show');
    Route::get('api/logbook/list', 'list');
    Route::post('api/logbook/sink', 'sink');
    Route::post('api/logbook/deepen', 'deepen');
    Route::post('api/logbook/change', 'change');
    Route::post('api/logbook/lower', 'lower');
    Route::post('api/logbook/drop', 'drop');
    Route::post('api/logbook/reread', 'reread');
    Route::post('api/logbook/each', 'each');
    Route::get('api/logbook/read/{id}', 'read');
    Route::get('api/logbook/count', 'count');
    Route::post('api/logbook/write', 'write');
    Route::post('api/logbook/add', 'add');
    Route::get('api/logbook/above/{id}', 'above');
    Route::get('api/logbook/below/{id}', 'below');
    Route::get('api/logbook/pairs', 'pairs');
    Route::post('api/logbook/erase', 'erase');
    Route::get('api/logbook/beside/{id}', 'beside');
    Route::get('api/logbook/apart/{id}', 'apart');
    Route::get('api/logbook/keyed/{id}', 'keyed');
});
