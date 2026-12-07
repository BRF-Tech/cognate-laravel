<?php

namespace App\Support;

use App\Models\LogLine;
use Illuminate\Database\Eloquent\Model;

/** The harbour's logbook: one line per write, with the attributes it names. */
final class Logbook
{
    /** The line: what happened, to which model, and the attributes it names. */
    public static function write(string $kind, Model $subject, array $noted): void
    {
        LogLine::query()->create([
            'kind' => $kind,
            'subject' => $subject::class,
            'subject_id' => $subject->getKey(),
            'changes' => $noted,
        ]);
    }
}
