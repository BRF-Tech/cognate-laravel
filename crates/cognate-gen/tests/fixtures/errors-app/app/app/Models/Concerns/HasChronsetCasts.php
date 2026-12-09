<?php

namespace App\Models\Concerns;

/**
 * A cast a model takes from a trait: the trait's `casts()` stands in for the model's, and
 * Eloquent (`HasAttributes::initializeHasAttributes()`) merges it into the `$casts` the model
 * declares, while the model's own source doesn't declare it. Not an `initialize<Trait>()`:
 * that keeps every write of the model a 501 before any change check.
 */
trait HasChronsetCasts
{
    protected function casts(): array
    {
        return [
            'ystamp' => 'datetime',
        ];
    }
}
