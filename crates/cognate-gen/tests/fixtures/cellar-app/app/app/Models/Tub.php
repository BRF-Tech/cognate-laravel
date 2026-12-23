<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

#[\Illuminate\Database\Eloquent\Attributes\ObservedBy(\App\Observers\TubObserver::class)]
class Tub extends Model
{
    protected $table = 'kegs';

    protected function casts(): array
    {
        return ['ok' => 'boolean', 'due' => 'datetime'];
    }
}
