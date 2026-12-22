<?php

namespace App\Support;

use App\Models\Elsewhere;

class Listeners
{
    public static function register(): void
    {
        Elsewhere::creating(fn ($model) => $model->stamp = 'set');
    }
}
