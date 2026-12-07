<?php

use App\Exceptions\DeskException;
use App\Http\Middleware\LocaleFromQuery;
use Illuminate\Foundation\Application;
use Illuminate\Foundation\Configuration\Exceptions;
use Illuminate\Foundation\Configuration\Middleware;
use Illuminate\Http\Request;
use Illuminate\Validation\ValidationException;
use Symfony\Component\HttpKernel\Exception\HttpExceptionInterface;

return Application::configure(basePath: dirname(__DIR__))
    ->withRouting(api: __DIR__.'/../routes/api.php')
    ->withMiddleware(function (Middleware $middleware): void {
        $middleware->append(LocaleFromQuery::class);
    })
    ->withExceptions(function (Exceptions $exceptions): void {
        $exceptions->render(function (Throwable $e, Request $request) {
            if (! $request->is('api/*')) {
                return null;
            }

            [$status, $reason] = match (true) {
                $e instanceof DeskException => [$e->status(), $e->reason()],
                $e instanceof ValidationException => [422, 'invalid'],
                $e instanceof HttpExceptionInterface => [$e->getStatusCode(), 'http'],
                default => [500, 'crashed'],
            };

            return response()->json(['fault' => ['reason' => $reason, 'text' => $e->getMessage()]], $status);
        });
    })->create();
