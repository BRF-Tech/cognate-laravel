<?php

namespace App\Http\Controllers;

use App\Models\Crate;

/** `SoftDeletes` on a custom `DELETED_AT` column of a type its cast isn't modelled on: the model as JSON and a read of the column. */
class CrateController
{
    public function show(int $id)
    {
        return Crate::findOrFail($id);
    }

    public function archivedAt(int $id)
    {
        return ['v' => Crate::findOrFail($id)->archived_at];
    }
}
