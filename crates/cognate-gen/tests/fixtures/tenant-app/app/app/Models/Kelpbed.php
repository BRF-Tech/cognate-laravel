<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Central: `sealed_at` (`timestamp(0) with time zone`) is hidden, and a method of the model makes it visible again. */
class Kelpbed extends Model
{
    protected $guarded = [];

    protected $hidden = ['sealed_at'];

    public function reveal(): static
    {
        return $this->makeVisible('sealed_at');
    }
}
