<?php

namespace App\Models\Concerns;

/** An app trait whose boot method adds a global scope keeping the rows whose `live` is 1. */
trait LiveOnly
{
    public static function bootLiveOnly(): void
    {
        static::addGlobalScope('live', fn ($query) => $query->where('live', 1));
    }
}
