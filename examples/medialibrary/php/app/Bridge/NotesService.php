<?php

namespace App\Bridge;

use Illuminate\Support\Facades\DB;
use Cognate\Bridge\Expose;

/**
 * A tenant's notes, for the `tenant_context` example: the `notes` table exists only in tenant
 * databases, so these methods work only in a call that runs in a tenant (`"context":
 * {"tenant": ...}`), which stancl/tenancy switches the default connection for.
 */
#[Expose('notes')]
final class NotesService
{
    /**
     * Add a note to the current tenant.
     */
    #[Expose]
    public function add(string $body): int
    {
        return (int) DB::table('notes')->insertGetId([
            'body' => $body,
            'created_at' => now(),
            'updated_at' => now(),
        ]);
    }

    /**
     * The current tenant's notes.
     *
     * @return list<string>
     */
    #[Expose(idempotent: true)]
    public function all(): array
    {
        return DB::table('notes')->orderBy('id')->pluck('body')->all();
    }

    /**
     * The tenant the call runs in, or null outside one.
     */
    #[Expose(idempotent: true)]
    public function tenant(): ?string
    {
        $tenant = tenant();

        return $tenant === null ? null : (string) $tenant->getTenantKey();
    }
}
