<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A librarian who takes visitors in. */
class Librarian extends Model
{
    protected $fillable = ['name', 'active'];

    protected function casts(): array
    {
        return ['active' => 'boolean'];
    }
}
