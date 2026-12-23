<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Casts\AsArrayObject;
use Illuminate\Database\Eloquent\Casts\AsCollection;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsToMany;

class Rack extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return ['tags' => AsArrayObject::class];
    }
}
