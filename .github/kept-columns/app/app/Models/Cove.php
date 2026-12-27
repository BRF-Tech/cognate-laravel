<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

// The setting reads the variable the default connection's name comes from.
class Cove extends Model
{
    protected $table = 'lanterns';

    public function getConnectionName(): ?string
    {
        return config('tenancy.database.central_connection');
    }
}
