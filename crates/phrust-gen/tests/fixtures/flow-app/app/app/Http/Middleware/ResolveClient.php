<?php

namespace App\Http\Middleware;

use App\Models\Client;
use Closure;
use Illuminate\Http\Request;

/** Finds the calling client by the hash of its key; the rest of the request knows it. */
class ResolveClient
{
    public function handle(Request $request, Closure $next): mixed
    {
        $key = $request->header('X-Client-Key');
        if (! $key) {
            abort(401, 'A client key is required.');
        }

        $client = Client::query()->where('key_hash', hash('sha256', $key))->first();
        if (! $client) {
            abort(401, 'Unknown client.');
        }

        $request->attributes->set('client', $client);

        return $next($request);
    }
}
