<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Client extends Model
{
    protected function casts(): array
    {
        return ['scopes' => 'array'];
    }
}
