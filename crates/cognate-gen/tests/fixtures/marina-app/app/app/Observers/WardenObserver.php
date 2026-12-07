<?php

namespace App\Observers;

use App\Models\LogLine;
use App\Models\Warden;
use Illuminate\Validation\ValidationException;

/** Refuses a closed address, and notes a new warden's address in the logbook before the row is written. */
class WardenObserver
{
    public function creating(Warden $warden): void
    {
        if ($warden->email === 'closed@quay.test') {
            throw ValidationException::withMessages([
                'email' => ['That address is closed to new wardens.', 'Ask the harbour office.'],
            ]);
        }

        LogLine::query()->create([
            'kind' => 'creating',
            'subject' => Warden::class,
            'subject_id' => 0,
            'changes' => ['email' => $warden->email],
        ]);
    }
}
