<?php

namespace App\Support;

use App\Models\TrailEntry;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Facades\Auth;

/** The library's trail: what a logged-in staff member did; guests and API clients leave none. */
final class Trail
{
    public static function note(string $verb, ?Model $target = null, ?array $diff = null): void
    {
        $member = Auth::guard('staff')->user();
        if ($member === null) {
            return;
        }

        TrailEntry::create([
            'action' => $verb,
            'actor' => $member::class.':'.$member->getKey(),
            'actor_name' => $member->getAttribute('name'),
            'subject' => $target !== null ? $target::class : null,
            'label' => self::describe($target),
            'changes' => $diff,
        ]);
    }

    private static function describe(?Model $target): ?string
    {
        if ($target === null) {
            return null;
        }
        foreach (['code', 'title', 'name'] as $field) {
            $text = $target->getAttribute($field);
            if (! empty($text)) {
                return (string) $text;
            }
        }

        return (string) $target->getKey();
    }
}
