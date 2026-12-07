<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A member of staff who signs in to the catalog's back office. */
class Curator extends Model
{
    protected $fillable = ['name', 'email', 'password'];

    protected $hidden = ['password'];

    protected function casts(): array
    {
        return [
            'password' => 'hashed',
        ];
    }
}
