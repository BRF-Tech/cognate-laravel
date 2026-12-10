<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Hidden;
use Illuminate\Foundation\Auth\User as Authenticatable;

/** In the tenant's schema (model:show reported no attributes): Laravel 13's `#[Hidden]` hides `password` and `remember_token`, as a literal `$hidden` does. */
#[Hidden(['password', 'remember_token'])]
class Gambeson extends Authenticatable
{
    public $timestamps = false;

    protected function casts(): array
    {
        return ['password' => 'hashed'];
    }
}
