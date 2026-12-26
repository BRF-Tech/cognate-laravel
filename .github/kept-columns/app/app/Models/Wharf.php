<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

// An environment variable that is empty when the application runs.
class Wharf extends Model
{
    protected $table = 'lanterns';

    public function getConnectionName(): ?string
    {
        return config('tenancy.database.central_connection');
    }
}
