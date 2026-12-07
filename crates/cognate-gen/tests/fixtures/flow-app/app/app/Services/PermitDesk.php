<?php

namespace App\Services;

use App\Exceptions\DeskException;
use App\Models\Permit;
use App\Models\Holder;
use App\Models\Visit;

/** Admits a permit for a holder: checks it, binds it to the holder, records the visit. */
final class PermitDesk
{
    public function admit(string $holder, string $code, ?string $note = null): Visit
    {
        $permit = Permit::query()->where('code', $code)->first();
        if ($permit === null) {
            throw DeskException::unknownPermit();
        }
        if (in_array($permit->state, ['revoked', 'used'], true)) {
            throw DeskException::permitClosed();
        }
        if ($permit->expires_at !== null && $permit->expires_at->isPast()) {
            throw DeskException::permitExpired();
        }
        if ($permit->uses >= $permit->max_uses) {
            throw DeskException::permitClosed();
        }

        $owner = Holder::query()->firstOrCreate(['external_ref' => $holder], ['label' => $holder]);

        if ($permit->holder_id === null) {
            $permit->update(['holder_id' => $owner->id, 'state' => 'held', 'held_at' => now()]);
        } elseif ($permit->holder_id !== $owner->id) {
            throw new DeskException('The permit belongs to someone else.', 'other_holder', 409);
        }

        $permit->increment('uses');
        $stamp = bin2hex(random_bytes(16));

        return Visit::create([
            'permit_id' => $permit->id,
            'holder_id' => $owner->id,
            'status' => 'open',
            'stamp' => $stamp,
            'stamp_hash' => hash('sha256', $stamp),
            'note' => $note ?: 'none',
            'meta' => ['channel' => 'api'],
        ]);
    }
}
