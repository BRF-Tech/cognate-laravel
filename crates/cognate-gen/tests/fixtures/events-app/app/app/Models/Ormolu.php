<?php

namespace App\Models;

use DateTimeInterface;
use Illuminate\Database\Eloquent\Model;

/** The model's own `serializeDate()`: its JSON writes `created_at` and `updated_at` as a day. */
class Ormolu extends Model
{
    protected $guarded = [];

    protected function serializeDate(DateTimeInterface $date): string
    {
        return $date->format('Y-m-d');
    }
}
