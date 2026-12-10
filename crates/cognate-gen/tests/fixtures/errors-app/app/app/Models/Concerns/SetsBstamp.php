<?php

namespace App\Models\Concerns;

/**
 * A set mutator a model takes from a trait: Eloquent calls it for every write of `bstamp`, and
 * the model's own source doesn't declare it, so the model keeps the column with its cast status
 * unknown. A mutator the model itself declares leaves the column out before its cast is looked at.
 */
trait SetsBstamp
{
    public function setBstampAttribute($value): void
    {
        $this->attributes['bstamp'] = $value;
    }
}
