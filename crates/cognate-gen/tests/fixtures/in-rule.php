<?php

declare(strict_types=1);

/*
 * Writes in-rule.json: what Laravel answers the routes-app fixture's `SkiffController::store`, whose
 * input has an `in:` and a `not_in:` rule. Run it from a Laravel app's directory (one with vendor/),
 * with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/in-rule.php > crates/cognate-gen/tests/fixtures/in-rule.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests).
 */

$root = getcwd();
require $root.'/vendor/autoload.php';
require __DIR__.'/routes-app/app/app/Http/Controllers/SkiffController.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
$app->make('router')->post('route-methods/skiffs', [App\Http\Controllers\SkiffController::class, 'store']);
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$cases = [];
foreach ([
    '{"name":"j"}',
    '{"name":"j","rig":"sloop","hull":"oak"}',
    '{"name":"j","rig":"ketch","hull":null}',
    '{"name":"j","rig":null}',
    '{"name":"j","rig":""}',
    '{"name":"j","rig":"brig"}',
    '{"name":"j","rig":"Sloop"}',
    '{"name":"j","rig":"sloop,ketch"}',
    '{"name":"j","hull":"steel"}',
    '{"name":"j","hull":"iron","rig":"brig"}',
    '{"name":"j","hull":"Iron"}',
] as $body) {
    $request = Illuminate\Http\Request::create('/route-methods/skiffs', 'POST', server: [
        'CONTENT_TYPE' => 'application/json',
        'HTTP_ACCEPT' => 'application/json',
    ], content: $body);
    $response = $kernel->handle($request);
    $cases[] = ['sent' => $body, 'status' => $response->getStatusCode(), 'body' => $response->getContent()];
    $kernel->terminate($request, $response);
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
