<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

// A setting that is an empty text.
class Pier extends Model
{
    protected $table = 'lanterns';

    public function getConnectionName(): ?string
    {
        return config('probe.empty');
    }
}
