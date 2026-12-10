<?php

namespace App\Models\Concerns;

/** An accessor on a model's `handle` column, declared by a trait: PHP reads it upper-cased. */
trait ShoutsHandle
{
    public function getHandleAttribute(?string $value): ?string
    {
        return $value === null ? null : strtoupper($value);
    }
}
