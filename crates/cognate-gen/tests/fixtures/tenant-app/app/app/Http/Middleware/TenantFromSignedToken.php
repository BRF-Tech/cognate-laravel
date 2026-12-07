<?php

declare(strict_types=1);

namespace App\Http\Middleware;

use App\Models\Tenant;
use App\Support\SignedTokens;
use Closure;
use Illuminate\Http\Request;

class TenantFromSignedToken
{
    public function __construct(private readonly SignedTokens $tokens) {}

    public function handle(Request $request, Closure $next): mixed
    {
        $token = $request->bearerToken() ?: $request->input('token');
        if (! $token) {
            abort(401, 'Send a token.');
        }

        $claims = $this->tokens->read($token);
        if (! $claims) {
            abort(401, 'Unreadable token.');
        }

        $tenant = Tenant::on('pgsql')->find($claims['tenant'] ?? null);
        if (! $tenant) {
            abort(401, 'Unknown tenant.');
        }

        tenancy()->initialize($tenant);
        $request->attributes->set('claims', $claims);

        return $next($request);
    }
}
