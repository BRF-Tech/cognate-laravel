<?php

declare(strict_types=1);

/*
 * What Laravel answers for each case of redirect-cases.json (tests/redirect.rs reads it with
 * COGNATE_REDIRECT_PHP): run it from a Laravel app's directory (one with vendor/), for example the
 * differential-test fixture app after `composer install`:
 *
 *   php crates/cognate-gen/tests/fixtures/redirect-cases.php crates/cognate-gen/tests/fixtures/redirect-cases.json > php-redirects.jsonl
 *
 * Each case registers `Route::redirect($source, $destination, $status)` and sends its request
 * through the app's HTTP kernel. One JSON line per case: status, Location, Content-Type,
 * Cache-Control (null when absent), the body of a redirect, and the exception class of a 500.
 */

$root = getcwd();
require $root.'/vendor/autoload.php';

$cases = json_decode((string) file_get_contents($argv[1] ?? ''), true, 512, JSON_THROW_ON_ERROR);

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
$router = $app->make('router');
foreach ($cases as $case) {
    $router->redirect($case['source'], $case['destination'], $case['status']);
}
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

foreach ($cases as $case) {
    $request = Illuminate\Http\Request::create($case['request'], 'GET');
    $response = $kernel->handle($request);
    $status = $response->getStatusCode();
    $exception = property_exists($response, 'exception') && $response->exception instanceof Throwable ? $response->exception::class : null;
    echo json_encode([
        'case' => $case['case'],
        'status' => $status,
        'location' => $response->headers->get('Location'),
        'content_type' => $response->headers->get('Content-Type'),
        'cache_control' => $response->headers->has('Cache-Control') ? $response->headers->get('Cache-Control') : null,
        'body' => $status < 400 ? $response->getContent() : null,
        'exception' => $exception,
    ], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n";
    $kernel->terminate($request, $response);
}
