<?php

use App\Exceptions\NoteException;
use Illuminate\Foundation\Application;
use Illuminate\Foundation\Configuration\Exceptions;
use Illuminate\Http\Request;
use Illuminate\Validation\ValidationException;
use Symfony\Component\HttpKernel\Exception\HttpExceptionInterface;

return Application::configure(basePath: dirname(__DIR__))
    ->withRouting(api: __DIR__.'/../routes/api.php')
    ->withExceptions(function (Exceptions $exceptions): void {
        $exceptions->render(function (Throwable $e, Request $request) {
            if (! $request->is('api/*')) {
                return null;
            }

            $kind = fn (int $status): string => match ($status) {
                401 => 'auth',
                404 => 'missing',
                default => 'failed',
            };

            [$status, $reason, $details] = match (true) {
                $e instanceof NoteException => [$e->status(), $e->reason(), []],
                $e instanceof ValidationException => [422, 'invalid', ['fields' => $e->errors()]],
                $e instanceof HttpExceptionInterface => [$e->getStatusCode(), $kind($e->getStatusCode()), []],
                default => [500, 'crashed', []],
            };

            $text = $e->getMessage() ?: 'Something went wrong.';

            return response()->json(['problem' => ['reason' => $reason, 'text' => config('app.debug') ? $text : "{$reason}: {$status}", ...$details]], $status);
        });
    })->withMiddleware()->create();
