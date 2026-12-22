<?php

namespace App\Support;

use App\Models\Late;

class Later
{
    public function handle(): void
    {
        Late::creating(fn ($model) => $model->stamp = 'set');
    }
}
