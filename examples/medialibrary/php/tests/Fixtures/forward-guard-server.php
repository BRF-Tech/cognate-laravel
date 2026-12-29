<?php

// For `php -S` (ForwardGuardTest): what the check before the app says of a request as PHP received it.

require __DIR__.'/../../vendor/autoload.php';

$request = Illuminate\Http\Request::capture();
$forward = $request->headers->get('X-Test-Missing') === '1' ? [] : [
    'raw' => ['POST /panel/hook'],
    'uploads' => ['POST /panel/upload', 'POST app.example.com/panel/domain', 'POST /livewire-12345678/upload-file'],
];
$app = new Illuminate\Foundation\Application(dirname(__DIR__, 2));
$app->instance('cache', new class
{
    public function add(): bool
    {
        return false;
    }
});
$app->instance('log', new Psr\Log\NullLogger);
$config = new Illuminate\Config\Repository(['app' => ['key' => 'x'], 'cognate-bridge' => ['forward' => $forward]]);
$app->instance('config', $config);
$guard = new Cognate\Bridge\Http\ForwardGuard($config);
$length = (int) $request->headers->get('content-length');
$answer = $guard->check($request, $_SERVER['REQUEST_URI'], (string) $request->headers->get('X-Test-Host'), $length, null, 'https');
$names = array_map(static fn ($file) => $file->getClientOriginalName(), array_filter(Illuminate\Support\Arr::flatten($request->files->all())));
echo json_encode(['status' => $answer[0] ?? 0, 'rule' => $answer[1] ?? null, 'left' => strlen($request->getContent()), 'names' => array_values($names)]);
