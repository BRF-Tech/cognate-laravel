<?php

declare(strict_types=1);

namespace App\Http\Middleware;

use App\Models\AccessKey;
use App\Models\KeyIndex;
use App\Models\Tenant;
use Closure;
use Illuminate\Http\Request;

class TenantFromAccessKey
{
    public function handle(Request $request, Closure $next): mixed
    {
        $given = $request->header('X-Access-Key') ?: $request->bearerToken();
        if (! $given) {
            abort(401, 'Send an access key.');
        }

        $digest = hash('sha256', $given);
        $entry = KeyIndex::on('pgsql')->where('digest', $digest)->first();
        if (! $entry) {
            abort(401, 'Unknown access key.');
        }

        $tenant = Tenant::on('pgsql')->find($entry->tenant_id);
        if (! $tenant) {
            abort(404);
        }

        tenancy()->initialize($tenant);

        $key = AccessKey::query()->where('digest', $digest)->orderBy('digest')->first();
        if (! $key || $key->revoked_at !== null) {
            abort(403, 'This access key was revoked.');
        }

        $key->forceFill(['last_used_at' => now()])->saveQuietly();
        $request->attributes->set('accessKey', $key);

        return $next($request);
    }
}
