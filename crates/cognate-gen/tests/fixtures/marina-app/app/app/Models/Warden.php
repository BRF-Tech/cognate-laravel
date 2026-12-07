<?php

namespace App\Models;

use App\Observers\WardenObserver;
use Illuminate\Database\Eloquent\Attributes\ObservedBy;
use Illuminate\Database\Eloquent\Model;

/** A harbour warden. */
#[ObservedBy(WardenObserver::class)]
class Warden extends Model
{
    protected $fillable = ['name', 'email', 'password'];

    protected function casts(): array
    {
        return [
            'password' => 'hashed',
        ];
    }
}
