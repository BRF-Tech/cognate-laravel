<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

// An environment variable that is not set.
class Slip extends Model
{
    protected $table = 'lanterns';

    public function getConnectionName(): ?string
    {
        return config('probe.missing');
    }
}
