<?php

declare(strict_types=1);

/*
 * Writes api-not-found.json: what Laravel answers a request to a path no route has, under `/api`
 * and elsewhere, by its Accept header. Run it from a Laravel app's directory (one with vendor/ and
 * an API routes file), with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/api-not-found.php > crates/cognate-gen/tests/fixtures/api-not-found.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests).
 */

$root = getcwd();
require $root.'/vendor/autoload.php';

$app = require $root.'/bootstrap/app.php';
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$accepts = [
    'browser' => 'text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8',
    'json' => 'application/json',
    'any' => '*/*',
    'none' => null,
];
$cases = [];
foreach (['/api/missing', '/api/missing/deeper', '/missing'] as $path) {
    foreach (['GET', 'POST', 'DELETE'] as $method) {
        foreach ($accepts as $name => $accept) {
            foreach ($name === 'any' ? [false, true] : [false] as $ajax) {
                $request = Illuminate\Http\Request::create($path, $method);
                $request->headers->remove('Accept');
                if ($accept !== null) {
                    $request->headers->set('Accept', $accept);
                }
                if ($ajax) {
                    $request->headers->set('X-Requested-With', 'XMLHttpRequest');
                }
                $response = $kernel->handle($request);
                $type = (string) $response->headers->get('Content-Type');
                $cases[] = [
                    'method' => $method,
                    'path' => $path,
                    'accept' => $accept,
                    'ajax' => $ajax,
                    'status' => $response->getStatusCode(),
                    'content_type' => $type,
                    'cache_control' => $response->headers->get('Cache-Control'),
                    // The HTML page isn't kept: it is the app's own, and the same on every path.
                    'json' => $type === 'application/json' ? $response->getContent() : null,
                ];
                $kernel->terminate($request, $response);
            }
        }
    }
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
