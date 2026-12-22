<?php

namespace App\Models\Concerns;

trait Stamps
{
    public static function bootStamps(): void
    {
        static::creating(fn ($model) => $model->stamp = 'set');
    }
}
