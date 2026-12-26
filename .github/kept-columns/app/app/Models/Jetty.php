<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

// A setting that is null.
class Jetty extends Model
{
    protected $table = 'lanterns';

    public function getConnectionName(): ?string
    {
        return config('probe.nothing');
    }
}
