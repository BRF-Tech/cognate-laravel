<?php

declare(strict_types=1);

/*
 * Writes coupon-rolls.json: what Laravel answers the routes-app fixture's `CouponController`, whose
 * service prints coupons in loops, and the rows each request leaves: the log an observer writes of
 * the attributes (a date as the text it stores), codes that run out in a transaction and outside
 * one, and a coupon used under a row lock. The random part of a code and the times of the run are
 * masked (`<10>`, `<name>`, `<time>`). Run it from a Laravel app's directory (one with vendor/),
 * with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/coupon-rolls.php > crates/cognate-gen/tests/fixtures/coupon-rolls.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests), over the rows
 * of coupon-rolls-rows.json before each case.
 */

use Illuminate\Support\Facades\DB;

$root = getcwd();
require $root.'/vendor/autoload.php';
$fixture = __DIR__.'/routes-app/app/';
foreach ([
    'Models/Logline', 'Models/Gift', 'Models/Pool', 'Models/Coupon', 'Observers/RollObserver', 'Models/Roll', 'Models/Fair',
    'Printing/CouponPrinter', 'Http/Controllers/CouponController',
] as $class) {
    require $fixture.'app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'coupons', 'database.connections.coupons' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
$setup = json_decode(file_get_contents(__DIR__.'/coupon-rolls-rows.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ($setup['create'] as $sql) {
    DB::statement($sql);
}

// The fixture's own route lines.
$routes = file_get_contents($fixture.'routes/plain.php');
eval(substr($routes, strpos($routes, 'Route::middleware(\'api\')->controller(\App\Http\Controllers\CouponController::class)')));
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

const FORM = 'application/x-www-form-urlencoded';
const JSON = 'application/json';
$cases = [];
$ask = function (string $path, string $type, string $sent) use (&$cases, $kernel, $setup): void {
    foreach ($setup['reset'] as $sql) {
        DB::statement($sql);
    }
    $fields = [];
    if ($type === FORM) {
        parse_str($sent, $fields);
    }
    $request = Illuminate\Http\Request::create($path, 'POST', $fields, server: ['HTTP_ACCEPT' => JSON, 'CONTENT_TYPE' => $type], content: $sent);
    $response = $kernel->handle($request);
    $kernel->terminate($request, $response);
    $body = preg_replace('/[0-9A-F]{10}"/', '<10>"', $response->getContent());
    $cases[] = ['method' => 'POST', 'path' => $path, 'type' => $type, 'sent' => $sent, 'status' => $response->getStatusCode(), 'body' => $body, 'rows' => DB::scalar($setup['rows'])];
};

foreach ([
    '{"fair_id":1}', '{"fair_id":1,"count":3,"stem":"st"}', '{"fair_id":1,"count":2,"uses":2,"gift_id":1,"mode":"post","closes_at":"2030-01-02"}',
    '{"fair_id":2,"count":1,"stem":"0"}', '{"fair_id":2,"stem":"","mode":null,"closes_at":""}', '{"fair_id":1,"gift_id":2}', '{"fair_id":2,"gift_id":1}',
    '{"fair_id":2,"gift_id":0}', '{"fair_id":9}', '{"count":1}', '{"fair_id":1,"count":0}', '{"fair_id":1,"count":21,"stem":"a b","uses":10,"mode":"x"}',
    '{"fair_id":"1","count":"2"}', '{"fair_id":1,"count":"3","uses":"2"}', '{"fair_id":" 1 ","count":""}', '{"fair_id":"9"}', '{"fair_id":"1","gift_id":"1"}',
    '{"fair_id":"+1"}', '{"fair_id":"01"}', '{"fair_id":"1.0"}', '{"fair_id":"1e3"}', '{"fair_id":"99999999999999999999"}', '{"fair_id":""}',
    '{"fair_id":1,"count":"+2"}', '{"fair_id":1,"count":"02"}', '{"fair_id":1,"count":"2.0"}',
] as $sent) {
    $ask('/api/coupons/issue', JSON, $sent);
}
foreach ([
    '2030-01-02 03:04:05', '2030-01-02 03:04', '2030-01-02T03:04:05', '2030-01-02T03:04:05Z', '2030-01-02T03:04:05.678Z', '2030-01-02T03:04:05+02:00',
    '12/31/2030', '31 December 2030', '2030-02-31', 'tomorrow', '+1 day', 'never',
] as $date) {
    $ask('/api/coupons/issue', JSON, json_encode(['fair_id' => 1, 'closes_at' => $date], JSON_UNESCAPED_SLASHES));
}
foreach (['fair_id=1', 'fair_id=1&stem=st&mode=post&closes_at=2030-01-02', 'fair_id=1&count=2', 'fair_id=1&uses=3', 'fair_id=1&gift_id=1', 'count=2'] as $sent) {
    $ask('/api/coupons/issue', FORM, $sent);
}
foreach (['{"count":0}', '{"count":1}', '{"count":3,"stem":"st"}', '{"count":2,"stem":"old","closes_at":"2030-01-02 03:04:05"}', '{"count":4,"stem":"st"}', '{"count":6,"stem":"st"}', '{"count":10}', '{"count":"2","stem":"st"}'] as $sent) {
    $ask('/api/coupons/number', JSON, $sent);
}
foreach (['{"count":0,"stem":"st"}', '{"count":2,"stem":"old"}', '{"count":4,"stem":"st"}', '{"count":6,"stem":"st"}'] as $sent) {
    $ask('/api/coupons/inside', JSON, $sent);
}
foreach (['free', 'last', 'used', 'closed', 'many', 'none', ''] as $code) {
    $ask('/api/coupons/punch', JSON, "{\"code\":\"$code\"}");
}
// What an update changes: a number that is there already isn't, sent as text or not.
foreach ([
    '{"quantity":2,"gift_id":1}', '{"quantity":3,"gift_id":2}', '{"quantity":"2","gift_id":"1"}', '{"quantity":"3","gift_id":1}', '{"quantity":2,"gift_id":"2"}',
    '{"quantity":"+2","gift_id":1}', '{"quantity":2,"gift_id":"+1"}', '{"quantity":" 3 ","gift_id":1}', '{"quantity":"03","gift_id":1}', '{"quantity":"","gift_id":1}',
] as $sent) {
    $ask('/api/coupons/rolls/90', JSON, $sent);
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
