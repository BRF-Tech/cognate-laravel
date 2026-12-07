<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A raised bed of the garden. */
class Bed extends Model
{
    protected $fillable = ['label', 'sown_on', 'ripe_on', 'overdue'];

    protected function casts(): array
    {
        return ['overdue' => 'boolean'];
    }
}
