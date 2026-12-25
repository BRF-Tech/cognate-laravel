<?php

declare(strict_types=1);

/*
 * Writes redirect-flash.json: where the routes-app fixture's `FlashController` redirects, and what
 * it leaves in the session. Run it from a Laravel app's directory (one with vendor/), with
 * APP_DEBUG=false, APP_KEY and SESSION_DRIVER=array set:
 *
 *   php crates/cognate-gen/tests/fixtures/redirect-flash.php > crates/cognate-gen/tests/fixtures/redirect-flash.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests).
 */

$root = getcwd();
require $root.'/vendor/autoload.php';
require __DIR__.'/routes-app/app/app/Http/Controllers/FlashController.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
$app->make('router')->middleware('web')->controller(App\Http\Controllers\FlashController::class)->group(function ($router): void {
    foreach (json_decode((string) file_get_contents(__DIR__.'/routes-app/php-facts.json'), true)['laravel']['routes'] as $route) {
        if (str_starts_with($route['uri'], 'flash/')) {
            $router->get($route['uri'], explode('@', $route['action'])[1])->name($route['name'] ?? '');
        }
    }
});
$app->make('router')->getRoutes()->refreshNameLookups();
$app->make(Illuminate\Contracts\Debug\ExceptionHandler::class)->dontFlash(['pin', 'card.cvc']);
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$cases = [];
foreach ([
    // The path, the Referer, the page visited before, and the JSON it sends.
    ['/flash/named/Ada%20%26%20co', null, null],
    ['/flash/helper', null, null],
    ['/flash/facade', null, null],
    ['/flash/back', null, null],
    ['/flash/back', 'http://localhost/form?b=2&a=1', null],
    ['/flash/back', 'http://elsewhere.test/', null],
    ['/flash/back', 'form/here', null],
    ['/flash/back', '0', null],
    ['/flash/back', null, '/flash/done'],
    ['/flash/back', null, '/flash/done?b=2&a=x+y&c'],
    ['/flash/back', 'http://localhost/form', '/flash/done'],
    ['/flash/back', null, '/flash/done?tags[]=1&a=2'],
    ['/flash/back', null, '/flash/done?tags%5B%5D=1&a=2'],
    ['/flash/back', null, '/flash/done?a[y]=2&a[x]=1&A=3'],
    ['/flash/back', null, '/flash/done?a[b][c]=1&a[b][d]=2'],
    ['/flash/back', null, '/flash/done?a[]=1&a[]=2&a[5]=x&a[]=y'],
    ['/flash/back', null, '/flash/done?a=1&a[]=2'],
    ['/flash/back', null, '/flash/done?a[]=2&a=1'],
    ['/flash/back', null, '/flash/done?a[b=1&c=2'],
    ['/flash/back', null, '/flash/done?a[x][b=1&c=2'],
    ['/flash/back', null, '/flash/done?[x]=1&c=2'],
    ['/flash/back', null, '/flash/done?a[x]y=1'],
    ['/flash/back', null, '/flash/done?a[%20]=2&a[%20x]=1'],
    ['/flash/back', null, '/flash/done?a.b[c.d]=1&a.b=2'],
    ['/flash/back', null, '/flash/done?a[b.c%20d=1'],
    ['/flash/back', null, '/flash/done?b[1]=x&b[0]=y&10=a&9=b'],
    ['/flash/back', null, '/flash/done?a[01]=1&a[1]=2&a[-1]=3&a[]=4'],
    ['/flash/back', null, '/flash/done?a[k]&a[l]='],
    ['/flash/back', null, '/flash/done?q=%C3%BC[&t[%C3%BC]=%C3%BC'],
    ['/flash/back', null, '/flash/done?a_b[c]=1&a_b=2'],
    ['/flash/back', null, '/flash/done?a[%00b]=1&c=2'],
    ['/flash/back', null, '/flash/done?a[b]]=1&a[[c]]=2'],
    ['/flash/back', null, null, '{"kept":-0}'],
    ['/flash/back', null, null, '{"kept":-0.0}'],
    ['/flash/back', null, null, '{"kept":7.0}'],
    ['/flash/back', null, null, '{"kept":0.1}'],
    ['/flash/back', null, null, '{"kept":1e25}'],
    ['/flash/plain-back', null, '/flash/done?q=%C3%BC'],
    ['/flash/input?name=Ada&password=secret&empty=&tags[]=x&tags[]=y', 'http://localhost/form', null],
    ['/flash/input', 'http://localhost/form', null],
    ['/flash/refuse?name=Ada&email=a%40b.test&password=secret', 'http://localhost/form', null],
    ['/flash/refuse?email=a%40b.test', null, null],
    ['/flash/message', null, null],
    ['/flash/intended', 'http://localhost/form', '/flash/done'],
    ['/flash/store?name=Adele', 'http://localhost/form', null],
    ['/flash/store?name=Al&email=no&password=secret&password_confirmation=x&current_password=y&page=2', 'http://localhost/form', null],
    ['/flash/store', null, '/flash/done'],
    ['/flash/store?_error_bag=login', 'http://localhost/form', null],
    // What the app never flashes, by name, by path and under a key written with the dot.
    ['/flash/store', 'http://localhost/form', null, '{"name":"Al","email":"no","pin":"1234","card":{"cvc":"9","no":"4"},"password":"x"}'],
    ['/flash/store', 'http://localhost/form', null, '{"name":"Al","card.cvc":"9","card":{"cvc":"8"}}'],
    ['/flash/input?name=Ada&pin=1234', 'http://localhost/form', null],
] as $case) {
    [$path, $referer, $before, $sent] = [...$case, null];
    $app->make('session')->forgetDrivers();
    $session = $app->make('session')->driver();
    // Each case is a process of its own, as PHP runs a request: these keep the session they first saw.
    foreach (['session.store', 'redirect', Illuminate\Contracts\Routing\ResponseFactory::class] as $kept) {
        $app->forgetInstance($kept);
    }
    Illuminate\Support\Facades\Facade::clearResolvedInstances();
    $cookies = [];
    foreach (array_filter([$before, $path]) as $uri) {
        $type = $sent === null ? [] : ['CONTENT_TYPE' => 'application/json'];
        $request = Illuminate\Http\Request::create($uri, 'GET', cookies: $cookies, server: ['HTTP_ACCEPT' => 'text/html', ...$type], content: $sent);
        if ($uri === $path && $referer !== null) {
            $request->headers->set('referer', $referer);
        }
        $response = $kernel->handle($request);
        foreach ($response->headers->getCookies() as $cookie) {
            $cookies[$cookie->getName()] = $cookie->getValue();
        }
        $kernel->terminate($request, $response);
    }
    $kept = Illuminate\Support\Arr::except($request->session()->all(), ['_token', '_previous', '_flash']);
    if (isset($kept['errors'])) {
        $kept['errors'] = array_map(fn ($bag) => $bag->messages(), $kept['errors']->getBags());
    }
    $cases[] = [
        'path' => $path,
        'referer' => $referer,
        'before' => $before,
        'sent' => $sent,
        'status' => $response->getStatusCode(),
        'location' => $response->headers->get('Location'),
        'session' => (object) $kept,
    ];
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION | JSON_THROW_ON_ERROR)."\n";
