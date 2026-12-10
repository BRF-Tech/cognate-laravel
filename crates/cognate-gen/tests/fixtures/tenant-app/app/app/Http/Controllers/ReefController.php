<?php

namespace App\Http\Controllers;

use App\Models\Reef;

/**
 * Time columns of a model model:show reported no attributes for, in an app whose zone comes
 * from the environment: the column types are the migrated database's.
 */
class ReefController
{
    public function show(int $id)
    {
        return Reef::findOrFail($id);
    }

    public function logged(int $id)
    {
        return ['at' => Reef::findOrFail($id)->logged_at];
    }

    public function log()
    {
        Reef::create(['label' => 'made', 'logged_at' => now()]);

        return ['made' => true];
    }
}
