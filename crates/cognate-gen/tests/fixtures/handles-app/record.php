<?php

declare(strict_types=1);

/*
 * What PHP answers on every route of this app, for tests/generate.rs (`objects_..` tests). Run
 * on a copy of app/ that has a vendor/ with laravel/framework and the writable directories
 * bootstrap/cache and storage/framework/{cache,views,sessions}:
 *
 *   php8.3 record.php <copy, Laravel 12> > answers-laravel-12.json
 *   php8.4 record.php <copy, Laravel 13> > answers-laravel-13.json
 *
 * Each route is asked of an application of its own, so no answer depends on another.
 */

$base = realpath($argv[1]);
foreach (['APP_ENV=production', 'APP_DEBUG=false', 'CACHE_STORE=array', 'SESSION_DRIVER=array', 'LOG_CHANNEL=null'] as $pair) {
    putenv($pair);
    [$name, $value] = explode('=', $pair);
    $_ENV[$name] = $_SERVER[$name] = $value;
}
require $base.'/vendor/autoload.php';
spl_autoload_register(function (string $class) use ($base): void {
    if (str_starts_with($class, 'App\\')) {
        require $base.'/app/'.str_replace('\\', '/', substr($class, 4)).'.php';
    }
});

$answers = [];
foreach (json_decode(file_get_contents(__DIR__.'/cases.json'), true) as $case) {
    $app = require $base.'/bootstrap/app.php';
    $request = Illuminate\Http\Request::create("/api/{$case['group']}/OSM/{$case['case']}", server: ['HTTP_ACCEPT' => 'application/json']);
    $response = $app->make(Illuminate\Contracts\Http\Kernel::class)->handle($request);
    $answers["{$case['group']}/{$case['case']}"] = ['status' => $response->getStatusCode(), 'body' => $response->getContent()];
    $app->flush();
}
echo json_encode([
    'laravel' => Illuminate\Foundation\Application::VERSION,
    'php' => PHP_VERSION,
    'answers' => $answers,
], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES), "\n";
