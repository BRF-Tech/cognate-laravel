<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Open extends Model
{
    protected $table = 'kegs';

    protected $guarded = ['qty'];

    protected function casts(): array
    {
        return ['ok' => 'boolean', 'due' => 'datetime'];
    }
}
