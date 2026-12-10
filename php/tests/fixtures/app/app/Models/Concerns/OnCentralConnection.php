<?php

namespace App\Models\Concerns;

/**
 * What stancl/tenancy's CentralConnection trait does: the model always uses the central
 * connection the tenancy config names.
 */
trait OnCentralConnection
{
    public function getConnectionName()
    {
        return config('tenancy.database.central_connection');
    }
}
