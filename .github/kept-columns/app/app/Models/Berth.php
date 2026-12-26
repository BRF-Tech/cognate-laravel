<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

// A setting no config file has.
class Berth extends Model
{
    protected $table = 'lanterns';

    public function getConnectionName(): ?string
    {
        return config('probe.absent');
    }
}
